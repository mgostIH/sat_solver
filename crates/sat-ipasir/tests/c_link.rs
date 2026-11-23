use std::process::Command;

#[test]
fn c_program_links_static_library() {
    if Command::new("cc").arg("--version").output().is_err() {
        eprintln!("skipping C integration test: cc unavailable");
        return;
    }
    let executable = std::env::current_exe().unwrap();
    let archive = executable
        .ancestors()
        .flat_map(|dir| {
            let mut paths = vec![dir.join("libsat_ipasir.a")];
            if let Ok(entries) = std::fs::read_dir(dir.join("build/sat-ipasir")) {
                paths.extend(entries.flatten().map(|entry| entry.path().join("out/libsat_ipasir.a")));
            }
            paths
        })
        .find(|path| path.is_file())
        .expect("cargo must build the IPASIR static library");
    let output = std::env::temp_dir().join(format!("sat-ipasir-c-{}", std::process::id()));
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let result = Command::new("cc")
        .arg(root.join("tests/ipasir.c"))
        .arg("-I")
        .arg(root)
        .arg(archive)
        .args(["-ldl", "-lpthread", "-lm", "-o"])
        .arg(&output)
        .status()
        .unwrap();
    assert!(result.success());
    assert!(Command::new(&output).status().unwrap().success());
    std::fs::remove_file(output).unwrap();
}
