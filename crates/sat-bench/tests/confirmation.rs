use std::io::Write;
use std::process::Command;

fn plan(set: &std::path::Path, control: &std::path::Path) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    write!(
        file,
        "{}",
        serde_json::json!({
            "set":set, "control":control, "timeout":100, "jobs":1, "seeds":[0],
            "incumbent":{"name":"base","command":"base","sha256":"base"},
            "candidate":{"name":"candidate","command":"candidate","sha256":"candidate"}
        })
    )
    .unwrap();
    file
}

#[test]
fn controls_cannot_promote_and_unequal_budgets_fail() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/review");
    let plan = plan(&root.join("primary.tsv"), &root.join("control.tsv"));
    for (name, valid) in [("only-controls-win.jsonl", true), ("unequal-budgets.jsonl", false)] {
        let mut input = tempfile::NamedTempFile::new().unwrap();
        let data = std::fs::read_to_string(root.join(name)).unwrap();
        for line in data.lines() {
            let mut record: serde_json::Value = serde_json::from_str(line).unwrap();
            record["jobs"] = 1.into();
            record["solver"]["command"] = record["solver"]["name"].clone();
            record["solver"]["sha256"] = record["solver"]["name"].clone();
            writeln!(input, "{record}").unwrap();
        }
        let output = Command::new(env!("CARGO_BIN_EXE_sat-bench"))
            .args(["confirm", "--incumbent", "base", "--candidate", "candidate", "--set"])
            .arg(root.join("primary.tsv"))
            .arg("--plan")
            .arg(plan.path())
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

#[test]
fn control_flips_do_not_enter_primary_family_counters() {
    let dir = tempfile::tempdir().unwrap();
    let set = dir.path().join("set");
    let control = dir.path().join("control");
    let input = dir.path().join("records");
    std::fs::write(&set, "hash\tfamily\tresult\na\tfamily-one\tsat\nb\tfamily-two\tsat\n").unwrap();
    std::fs::write(&control, "hash\tfamily\tresult\nc\tfamily-one\tsat\n").unwrap();
    let plan = plan(&set, &control);
    let mut file = std::fs::File::create(&input).unwrap();
    for hash in ["a", "b", "c"] {
        for arm in ["base", "candidate"] {
            let lost = hash == "c" && arm == "candidate";
            let record = serde_json::json!({"instance":{"path":hash,"sha256":hash},
                "solver":{"name":arm,"command":arm,"sha256":arm},"repeat":0,"jobs":1,
                "timeout_seconds":100,"wall_seconds":1,"error":null,
                "claimed_status": if lost { None } else { Some("SAT") },
                "verdict": if lost { "timeout" } else { "sat_verified" }});
            writeln!(file, "{record}").unwrap();
        }
    }
    let output = Command::new(env!("CARGO_BIN_EXE_sat-bench"))
        .args(["confirm", "--incumbent", "base", "--candidate", "candidate", "--set"])
        .arg(set)
        .arg("--plan")
        .arg(plan.path())
        .arg("--control")
        .arg(control)
        .args(["--draws", "9"])
        .arg(input)
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("| family-one | 1 | 0 | 0/0 |"), "{text}");
}
