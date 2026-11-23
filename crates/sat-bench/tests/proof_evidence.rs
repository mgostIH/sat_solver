use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[test]
fn standalone_proof_reports_input_identities_and_scope() {
    let dir = tempfile::tempdir().unwrap();
    let cnf = dir.path().join("x.cnf");
    let proof = dir.path().join("x.drat");
    let checker = dir.path().join("checker");
    std::fs::write(&cnf, "p cnf 1 1\n1 0\n").unwrap();
    std::fs::write(&proof, "0\n").unwrap();
    std::fs::write(&checker, "#!/bin/sh\necho 's VERIFIED'\n").unwrap();
    std::fs::set_permissions(&checker, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_sat-bench"))
        .arg("check-proof")
        .arg(&cnf)
        .arg(&proof)
        .arg("--drat-trim")
        .arg(&checker)
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    for needle in [
        "input:",
        "proof:",
        "canonical formula sha256=",
        "relaxed parsing: false",
        "does not establish whether the solver answered UNSAT",
        "verified",
    ] {
        assert!(text.contains(needle), "{text}");
    }
}
