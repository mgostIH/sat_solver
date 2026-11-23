use std::process::Command;

#[test]
fn parses_tokens_and_rejects_incomplete_or_invalid_input() {
    let path = std::env::temp_dir().join(format!("ipasir-replay-{}.icnf", std::process::id()));
    let run = |input: &str| {
        std::fs::write(&path, input).unwrap();
        Command::new(env!("CARGO_BIN_EXE_ipasir-replay")).arg(&path).output().unwrap()
    };
    let output = run("p inccnf\n1 0 -1 0\na 0\n");
    assert!(output.status.success());
    assert!(String::from_utf8(output.stdout).unwrap().starts_with("1 20 "));
    let output = run("p inccnf\n1\n2 0 a -1\n0\n");
    assert!(output.status.success());
    assert!(String::from_utf8(output.stdout).unwrap().starts_with("1 10 "));
    assert!(!run("p inccnf\n1 0 2\n").status.success());
    assert!(!run("p inccnf\n1 0 bad\n").status.success());
    assert!(!run("p inccnf\na 1\n").status.success());
    std::fs::remove_file(path).unwrap();
}
