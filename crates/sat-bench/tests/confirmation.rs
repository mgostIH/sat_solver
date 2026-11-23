use std::io::Write;
use std::process::Command;

#[test]
fn controls_cannot_promote_and_unequal_budgets_fail() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/review");
    for (name, valid) in [("only-controls-win.jsonl", true), ("unequal-budgets.jsonl", false)] {
        let mut input = tempfile::NamedTempFile::new().unwrap();
        let data = std::fs::read_to_string(root.join(name)).unwrap();
        for line in data.lines() {
            let mut record: serde_json::Value = serde_json::from_str(line).unwrap();
            record["jobs"] = 1.into();
            writeln!(input, "{record}").unwrap();
        }
        let output = Command::new(env!("CARGO_BIN_EXE_sat-bench"))
            .args(["confirm", "--incumbent", "base", "--candidate", "candidate", "--set"])
            .arg(root.join("primary.tsv"))
            .arg("--control")
            .arg(root.join("control.tsv"))
            .args(["--draws", "999", "--jobs", "1"])
            .arg(input.path())
            .output()
            .unwrap();
        assert_eq!(output.status.success(), valid);
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("DO NOT PROMOTE"), "{stdout}");
        assert!(stdout.contains(if valid { "integrity: true" } else { "integrity: false" }), "{stdout}");
    }
}
