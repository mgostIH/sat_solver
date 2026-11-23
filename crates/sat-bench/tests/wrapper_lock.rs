use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[test]
fn replay_skips_lock_and_ab_releases_before_summary() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tmp = tempfile::tempdir().unwrap();
    for dir in ["scripts", "target/release", "benchmarks/gbd/dev-race", "benchmarks/gbd/dev-quick", "runs"] {
        std::fs::create_dir_all(tmp.path().join(dir)).unwrap();
    }
    let lock = tmp.path().join("machine.lock");
    for script in ["race.sh", "ab.sh"] {
        let text = std::fs::read_to_string(source.join("scripts").join(script))
            .unwrap()
            .replace("/tmp/sat-machine.lock", lock.to_str().unwrap());
        std::fs::write(tmp.path().join("scripts").join(script), text).unwrap();
    }
    let bench = tmp.path().join("target/release/sat-bench");
    std::fs::write(&bench, "#!/bin/sh\nif /usr/bin/flock -n \"$LOCK\" true; then held=no; else held=yes; fi\ncase \"$1\" in run) test \"$held\" = yes;; *) test \"$held\" = no;; esac\n").unwrap();
    std::fs::set_permissions(&bench, std::fs::Permissions::from_mode(0o755)).unwrap();
    for (script, arg) in [("race.sh", "--replay=record.jsonl"), ("ab.sh", "test=solver")] {
        let status = Command::new("bash")
            .arg(tmp.path().join("scripts").join(script))
            .arg(arg)
            .env("JOBS", "5")
            .env("LOCK", &lock)
            .status()
            .unwrap();
        assert!(status.success(), "{script}");
    }
}
