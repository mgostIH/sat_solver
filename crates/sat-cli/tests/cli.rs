//! End-to-end checks of the binary: exit codes, output format, and DRAT proofs
//! verified by the pinned drat-trim (skipped if `tools/bin/drat-trim` is absent).

use sat_testkit::{Rng, generate};
use sat_types::dimacs::{ParseOptions, parse_dimacs, parse_solver_output, write_dimacs};
use sat_types::{Cnf, Status, check_model};
use std::path::{Path, PathBuf};
use std::process::Command;

fn solver() -> Command {
    Command::new(env!("CARGO_BIN_EXE_sat-solver"))
}

fn drat_trim() -> Option<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/bin/drat-trim");
    path.exists().then_some(path)
}

fn write_cnf(dir: &Path, name: &str, cnf: &Cnf) -> PathBuf {
    let path = dir.join(name);
    let mut bytes = Vec::new();
    write_dimacs(&mut bytes, cnf).unwrap();
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn sat_and_unsat_with_checked_outputs() {
    let dir = tempfile::tempdir().unwrap();
    let mut rng = Rng::new(3);
    let (sat_cnf, _) = generate::planted_ksat(&mut rng, 150, 600, 3).unwrap();
    let unsat_cnf = generate::pigeonhole(8, 7);
    let sat_path = write_cnf(dir.path(), "sat.cnf", &sat_cnf);
    let unsat_path = write_cnf(dir.path(), "unsat.cnf", &unsat_cnf);

    let out = solver().arg(&sat_path).output().unwrap();
    assert_eq!(out.status.code(), Some(10));
    let parsed = parse_solver_output(&String::from_utf8(out.stdout).unwrap()).unwrap();
    assert_eq!(parsed.status, Some(Status::Sat));
    check_model(&sat_cnf, &parsed.model.unwrap()).unwrap();

    for format in ["binary", "text"] {
        let proof = dir.path().join(format!("unsat.{format}.drat"));
        let out = solver().args(["-q", "--proof-format", format]).arg(&unsat_path).arg(&proof).output().unwrap();
        assert_eq!(out.status.code(), Some(20));
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.starts_with("c work-ticks "));
        assert!(text.ends_with("s UNSATISFIABLE\n"));
        let Some(checker) = drat_trim() else {
            eprintln!("skipping proof check: tools/bin/drat-trim missing (run scripts/fetch-tools.sh)");
            continue;
        };
        let check = Command::new(checker).arg(&unsat_path).arg(&proof).output().unwrap();
        let report = String::from_utf8_lossy(&check.stdout);
        // drat-trim can print `s VERIFIED` and still exit 1 on some inputs; require both.
        let verified = report.lines().any(|l| l.trim() == "s VERIFIED");
        assert!(check.status.success() && verified, "drat-trim rejected the {format} proof:\n{report}");
    }
}

#[test]
fn limits_errors_and_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let hard = write_cnf(dir.path(), "hard.cnf", &generate::pigeonhole(11, 10));
    let out = solver().args(["--conflicts", "50", "-q"]).arg(&hard).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.starts_with("c work-ticks "));
    assert!(text.ends_with("s UNKNOWN\n"));

    let first = solver().args(["--tick-limit", "10000", "--seed", "7", "-q"]).arg(&hard).output().unwrap();
    let second = solver().args(["--tick-limit", "10000", "--seed", "7", "-q"]).arg(&hard).output().unwrap();
    assert_eq!(first.status.code(), Some(0));
    assert_eq!(first.stdout, second.stdout);

    let bad = dir.path().join("bad.cnf");
    std::fs::write(&bad, "p cnf 2 1\n1 3 0\n").unwrap();
    let out = solver().arg(&bad).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("exceeds declared"));
    let out = solver().arg("--relaxed").arg(&bad).output().unwrap();
    assert_eq!(out.status.code(), Some(10));

    // Arguments are validated before the proof file is created or input destroyed.
    let input = dir.path().join("keep.cnf");
    std::fs::write(&input, "p cnf 1 2\n1 0\n-1 0\n").unwrap();
    let alias = dir.path().join("alias.cnf");
    std::os::unix::fs::symlink(&input, &alias).unwrap();
    for args in
        [vec![alias.as_os_str()], vec!["--luby-unit".as_ref(), "0".as_ref(), "--restart".as_ref(), "luby".as_ref()]]
    {
        let out = solver().arg(&input).args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{args:?}");
    }
    let out = solver().args(["--time-limit", "NaN"]).arg(&input).arg(dir.path().join("p.drat")).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(!dir.path().join("p.drat").exists());
    // Input redirected through stdin must not be overwritten by the proof either.
    let out = solver().arg("-").arg(&input).stdin(std::fs::File::open(&input).unwrap()).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(std::fs::read_to_string(&input).unwrap(), "p cnf 1 2\n1 0\n-1 0\n");

    use std::io::Write;
    let mut child = solver().stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"p cnf 0 1\n0\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(20));

    // Empty formula over declared variables: every variable gets a value.
    let empty = dir.path().join("empty.cnf");
    std::fs::write(&empty, "p cnf 3 0\n").unwrap();
    let out = solver().arg(&empty).output().unwrap();
    assert_eq!(out.status.code(), Some(10));
    let model = parse_solver_output(&String::from_utf8(out.stdout).unwrap()).unwrap().model.unwrap();
    assert_eq!(model.dimacs_lits(3).count(), 3);
    let cnf = parse_dimacs(b"p cnf 3 0\n", ParseOptions::default()).unwrap().cnf;
    check_model(&cnf, &model).unwrap();
}

#[test]
fn exports_preprocessed_formula_without_overwriting_input() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("original.cnf");
    let reduced = dir.path().join("reduced.cnf");
    let original = "p cnf 3 4\n-1 2 3 0\n-1 2 -3 0\n1 -2 3 0\n1 -2 -3 0\n";
    std::fs::write(&input, original).unwrap();
    let out = solver().args(["--sweep", "--write-simplified"]).arg(&reduced).arg(&input).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(parse_solver_output(&String::from_utf8(out.stdout).unwrap()).unwrap().status, Some(Status::Unknown));
    let bytes = std::fs::read(&reduced).unwrap();
    let cnf = parse_dimacs(&bytes, ParseOptions::default()).unwrap().cnf;
    assert!(cnf.num_clauses() < 4);
    let out = solver().arg(&reduced).output().unwrap();
    assert_eq!(out.status.code(), Some(10));
    let out = solver().arg("--write-simplified").arg(&input).arg(&input).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(std::fs::read_to_string(&input).unwrap(), original);
}

#[test]
fn exports_after_initial_elimination() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.cnf");
    let reduced = dir.path().join("reduced.cnf");
    std::fs::write(&input, "p cnf 3 2\n1 2 0\n-2 3 0\n").unwrap();
    let out = solver()
        .args(["--eliminate", "--no-subsume", "--write-simplified"])
        .arg(&reduced)
        .arg(&input)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let cnf = parse_dimacs(&std::fs::read(&reduced).unwrap(), ParseOptions::default()).unwrap().cnf;
    assert!(cnf.num_clauses() < 2);
}
