use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("sat-bench-test-{}-{unique}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Solver templates are shell-word split, not passed through a shell.
fn quote(path: &Path) -> String {
    format!("'{}'", path.to_str().unwrap().replace('\'', "'\\''"))
}

#[test]
fn reference_solvers_verify_models_and_proofs_and_summarize() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let kissat = root.join("tools/bin/kissat");
    if !kissat.is_file() {
        eprintln!(
            "skipping reference solver integration test: tools/bin/kissat is missing; run scripts/fetch-tools.sh"
        );
        return;
    }
    let cadical = root.join("tools/bin/cadical");
    let drat_trim = root.join("tools/bin/drat-trim");
    assert!(cadical.is_file(), "tools/bin/cadical is missing; run scripts/fetch-tools.sh");
    assert!(drat_trim.is_file(), "tools/bin/drat-trim is missing; run scripts/fetch-tools.sh");

    let temp = TempDir::new();
    let instances = temp.0.join("instances");
    fs::create_dir(&instances).unwrap();
    fs::write(instances.join("sat.cnf"), "p cnf 2 2\n1 2 0\n-1 2 0\n").unwrap();
    fs::write(instances.join("unsat.cnf"), "p cnf 1 2\n1 0\n-1 0\n").unwrap();
    let results = temp.0.join("results.jsonl");
    let kissat_solver = format!("kissat={} --no-binary {{input}} {{proof}}", quote(&kissat));
    let cadical_solver = format!("cadical={} --no-binary {{input}} {{proof}}", quote(&cadical));

    let output = Command::new(env!("CARGO_BIN_EXE_sat-bench"))
        .args(["run", "--solver", &kissat_solver, "--solver", &cadical_solver, "--instances"])
        .arg(&instances)
        .args(["--timeout", "10", "--out"])
        .arg(&results)
        .args(["--proof-check", "--drat-trim"])
        .arg(&drat_trim)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "benchmark failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let jsonl = fs::read_to_string(&results).unwrap();
    let records: Vec<Value> = jsonl.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(records.len(), 4, "expected two solvers on two instances: {jsonl}");
    let mut seen = HashSet::new();
    for record in &records {
        let solver = record["solver"]["name"].as_str().unwrap();
        let instance = Path::new(record["instance"]["path"].as_str().unwrap()).file_name().unwrap().to_str().unwrap();
        assert!(seen.insert((solver.to_owned(), instance.to_owned())), "duplicate run: {record}");
        assert!(matches!(solver, "kissat" | "cadical"), "unexpected solver: {record}");
        match instance {
            "sat.cnf" => {
                assert_eq!(record["claimed_status"], "SAT", "{record}");
                assert_eq!(record["verdict"], "sat_verified", "{record}");
            }
            "unsat.cnf" => {
                assert_eq!(record["claimed_status"], "UNSAT", "{record}");
                assert_eq!(record["verdict"], "unsat_proof_verified", "{record}");
            }
            _ => panic!("unexpected instance: {record}"),
        }
    }

    let summary = Command::new(env!("CARGO_BIN_EXE_sat-bench")).arg("summarize").arg(&results).output().unwrap();
    assert!(
        summary.status.success(),
        "summary failed: stdout={} stderr={}",
        String::from_utf8_lossy(&summary.stdout),
        String::from_utf8_lossy(&summary.stderr)
    );
    let markdown = String::from_utf8(summary.stdout).unwrap();
    assert!(markdown.contains("kissat"), "{markdown}");
    assert!(markdown.contains("cadical"), "{markdown}");
    assert!(markdown.to_lowercase().contains("disagreements"), "{markdown}");
}

#[test]
fn proof_check_ignores_dimacs_comment_contents() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let drat_trim = root.join("tools/bin/drat-trim");
    if !drat_trim.is_file() {
        eprintln!(
            "skipping proof-check comment regression test: tools/bin/drat-trim is missing; run scripts/fetch-tools.sh"
        );
        return;
    }

    let temp = TempDir::new();
    let instances = temp.0.join("instances");
    fs::create_dir(&instances).unwrap();
    let cnf = instances.join("comment.cnf");
    fs::write(&cnf, "c ignored cnf 1 2 1 0 -1 0\np cnf 1 1\n1 0\n").unwrap();
    let proof = temp.0.join("empty.drat");
    fs::write(&proof, "0\n").unwrap();

    let direct = Command::new(&drat_trim).arg(&cnf).arg(&proof).output().unwrap();
    let direct_stdout = String::from_utf8_lossy(&direct.stdout);
    assert!(
        direct.status.success() && direct_stdout.lines().any(|line| line.trim() == "s VERIFIED"),
        "expected drat-trim to verify the original fixture: stdout={} stderr={}",
        direct_stdout,
        String::from_utf8_lossy(&direct.stderr)
    );

    let script = temp.0.join("solver.sh");
    fs::write(&script, "printf '0\\n' > \"$2\"\nprintf 's UNSATISFIABLE\\n'\nexit 20\n").unwrap();
    let solver = format!("fake=sh {} {{input}} {{proof}}", quote(&script));
    let results = temp.0.join("results.jsonl");
    let output = Command::new(env!("CARGO_BIN_EXE_sat-bench"))
        .args(["run", "--solver", &solver, "--instances"])
        .arg(&instances)
        .args(["--timeout", "10", "--out"])
        .arg(&results)
        .args(["--proof-check", "--drat-trim"])
        .arg(&drat_trim)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "benchmark failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let jsonl = fs::read_to_string(&results).unwrap();
    let records: Vec<Value> = jsonl.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(records.len(), 1, "expected one run: {jsonl}");
    assert_eq!(records[0]["claimed_status"], "UNSAT", "{}", records[0]);
    assert_eq!(records[0]["verdict"], "unsat_proof_failed", "{}", records[0]);
}

#[test]
fn caches_do_not_add_instances_on_repeat() {
    let temp = TempDir::new();
    let instances = temp.0.join("instances");
    fs::create_dir(&instances).unwrap();
    let input = temp.0.join("input.cnf");
    fs::write(&input, "p cnf 1 2\n1 0\n-1 0\n").unwrap();
    let compressed = Command::new("xz").arg("-c").arg(&input).output().unwrap();
    assert!(compressed.status.success());
    fs::write(instances.join("input.cnf.xz"), compressed.stdout).unwrap();
    let solver = temp.0.join("solver.sh");
    fs::write(&solver, "printf '0\\n' > \"$2\"\nprintf 's UNSATISFIABLE\\n'\nexit 20\n").unwrap();
    let solver = format!("fake=/bin/sh {} {{input}} {{proof}}", quote(&solver));
    let results = temp.0.join("results.jsonl");
    let cache = instances.join("cache");
    for expected in [1, 2] {
        let run = Command::new(env!("CARGO_BIN_EXE_sat-bench"))
            .args(["run", "--solver", &solver, "--instances"])
            .arg(&instances)
            .args(["--timeout", "5", "--out"])
            .arg(&results)
            .arg("--cache-dir")
            .arg(&cache)
            .arg("--proof-check")
            .arg("--drat-trim")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/bin/drat-trim"))
            .output()
            .unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        assert_eq!(fs::read_to_string(&results).unwrap().lines().count(), expected);
    }
}

#[test]
fn empty_clause_verifies_unsat_without_checker_or_proof() {
    let temp = TempDir::new();
    let input = temp.0.join("empty.cnf");
    fs::write(&input, "p cnf 0 1\n0\n").unwrap();
    let solver = temp.0.join("solver.sh");
    fs::write(&solver, "printf 's UNSATISFIABLE\\n'\nexit 20\n").unwrap();
    let solver = format!("fake=/bin/sh {} {{input}}", quote(&solver));
    let results = temp.0.join("results.jsonl");
    let run = Command::new(env!("CARGO_BIN_EXE_sat-bench"))
        .args(["run", "--solver", &solver, "--instances"])
        .arg(input)
        .args(["--timeout", "5", "--out"])
        .arg(&results)
        .args(["--proof-check", "--drat-trim", "/nonexistent/checker"])
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let record: Value = serde_json::from_str(fs::read_to_string(results).unwrap().trim()).unwrap();
    assert_eq!(record["verdict"], "unsat_proof_verified");
    assert_eq!(
        record["proof_check"],
        serde_json::json!({"verified": true, "trivial": "input contains the empty clause"})
    );
}

#[test]
fn checker_timeout_is_inconclusive_not_wrong() {
    // drat-trim reports its own time limit as `s TIMEOUT` with exit code 0. That says
    // nothing about the proof, so it must not be classified as a failed proof.
    let temp = TempDir::new();
    let input = temp.0.join("unsat.cnf");
    fs::write(&input, "p cnf 1 2\n1 0\n-1 0\n").unwrap();
    let solver = temp.0.join("solver.sh");
    fs::write(&solver, "printf '0\\n' > \"$2\"\nprintf 's UNSATISFIABLE\\n'\nexit 20\n").unwrap();
    let solver = format!("fake=/bin/sh {} {{input}} {{proof}}", quote(&solver));
    let checker = temp.0.join("checker.sh");
    fs::write(&checker, "#!/bin/sh\nprintf 's TIMEOUT\\n'\nexit 0\n").unwrap();
    Command::new("chmod").arg("+x").arg(&checker).status().unwrap();
    let results = temp.0.join("results.jsonl");
    let run = Command::new(env!("CARGO_BIN_EXE_sat-bench"))
        .args(["run", "--solver", &solver, "--instances"])
        .arg(input)
        .args(["--timeout", "5", "--out"])
        .arg(&results)
        .args(["--proof-check", "--drat-trim"])
        .arg(&checker)
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let record: Value = serde_json::from_str(fs::read_to_string(results).unwrap().trim()).unwrap();
    assert_eq!(record["verdict"], "unsat_proof_inconclusive");
}

#[test]
fn solvers_run_with_the_huge_page_tunable_unless_switched_off() {
    let temp = TempDir::new();
    let input = temp.0.join("input.cnf");
    fs::write(&input, "p cnf 1 1\n1 0\n").unwrap();
    let seen = temp.0.join("seen");
    let script = temp.0.join("solver.sh");
    fs::write(&script, format!("printf '%s' \"$GLIBC_TUNABLES\" > {}\nprintf 's UNKNOWN\\n'\n", quote(&seen))).unwrap();
    let solver = format!("fake=/bin/sh {} {{input}}", quote(&script));
    // (flags, the harness's own environment, what the solver command is started with)
    let cases: [(&[&str], Option<&str>, &str); 4] = [
        (&[], None, "glibc.malloc.hugetlb=1"),
        (&["--no-huge-pages"], None, "glibc.malloc.hugetlb=0"),
        // An assignment in the harness's environment is passed on with the other tunables,
        (
            &[],
            Some("glibc.malloc.hugetlb=0:glibc.malloc.tcache_count=7"),
            "glibc.malloc.hugetlb=0:glibc.malloc.tcache_count=7",
        ),
        // unless the flag says otherwise.
        (
            &["--no-huge-pages"],
            Some("glibc.malloc.hugetlb=1:glibc.malloc.tcache_count=7"),
            "glibc.malloc.tcache_count=7:glibc.malloc.hugetlb=0",
        ),
    ];
    for (index, (flags, inherited, expected)) in cases.into_iter().enumerate() {
        let results = temp.0.join(format!("results-{index}.jsonl"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_sat-bench"));
        command
            .args(["run", "--solver", &solver, "--instances"])
            .arg(&input)
            .args(["--timeout", "5", "--out"])
            .arg(&results);
        command.args(flags);
        match inherited {
            Some(value) => command.env("GLIBC_TUNABLES", value),
            None => command.env_remove("GLIBC_TUNABLES"),
        };
        let run = command.output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        // What the solver process saw, and what the record says it saw.
        assert_eq!(fs::read_to_string(&seen).unwrap(), expected);
        let record: Value = serde_json::from_str(fs::read_to_string(&results).unwrap().trim()).unwrap();
        assert_eq!(record["launch_glibc_tunables"], expected, "{record}");
    }

    // A value glibc ignores as a whole cannot be extended without changing what it means.
    let results = temp.0.join("results-rejected.jsonl");
    let rejected = Command::new(env!("CARGO_BIN_EXE_sat-bench"))
        .args(["run", "--solver", &solver, "--instances"])
        .arg(&input)
        .args(["--timeout", "5", "--out"])
        .arg(&results)
        .env("GLIBC_TUNABLES", "glibc.malloc.tcache_count=7:")
        .output()
        .unwrap();
    assert!(!rejected.status.success());
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("glibc ignores this GLIBC_TUNABLES"));
    assert!(!results.exists());
}
