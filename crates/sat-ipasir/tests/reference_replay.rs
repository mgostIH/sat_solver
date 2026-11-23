use std::process::Command;

#[test]
fn reference_driver_dispatches_every_token() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("sat-reference-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let stub = dir.join("stub.c");
    std::fs::write(
        &stub,
        r#"
#include <stdlib.h>
static int positive, negative;
void *ipasir_init(void) { return &positive; }
void ipasir_release(void *p) { (void)p; }
void ipasir_add(void *p, int lit) { (void)p; if (lit == 1) positive = 1; if (lit == -1) negative = 1; }
void ipasir_assume(void *p, int lit) { (void)p; (void)lit; }
int ipasir_solve(void *p) { (void)p; return positive && negative ? 20 : 10; }
"#,
    )
    .unwrap();
    let executable = dir.join("replay");
    assert!(
        Command::new("cc")
            .arg(root.join("scripts/ipasir-reference.c"))
            .arg(&stub)
            .arg("-o")
            .arg(&executable)
            .status()
            .unwrap()
            .success()
    );
    for trace in ["p inccnf\n1 0 -1 0\na 0\n", "p inccnf\n1 0\n-1 0\na 0\n"] {
        let input = dir.join("input.icnf");
        std::fs::write(&input, trace).unwrap();
        let output = Command::new(&executable).arg(&input).output().unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap().split_whitespace().nth(1), Some("20"));
    }
    for trace in [
        "p inccnf\n1 0\0 -1 0\na 0\n",
        "p inccnf\n1\u{a0}0 -1 0\na 0\n",
        "p inccnf\n1\u{b}0 -1 0 a 0\n",
        "p inccnf\n1\u{c}0 -1 0 a 0\n",
    ] {
        let input = dir.join("invalid.icnf");
        std::fs::write(&input, trace).unwrap();
        for driver in [executable.as_path(), std::path::Path::new(env!("CARGO_BIN_EXE_ipasir-replay"))] {
            assert!(!Command::new(driver).arg(&input).status().unwrap().success());
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
