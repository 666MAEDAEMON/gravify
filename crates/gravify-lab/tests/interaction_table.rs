use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf()
}

fn run_counter(args: &[&str]) -> std::process::Output {
    let root = repo_root();
    let script = root.join("tools").join("count-interaction-table.mjs");
    Command::new("node")
        .arg(&script)
        .args(args)
        .current_dir(&root)
        .output()
        .expect("node must be available to run tools/count-interaction-table.mjs")
}

#[test]
fn interaction_table_counts_and_walks_match() {
    let output = run_counter(&["--check"]);
    assert!(
        output.status.success(),
        "interaction table check failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn interaction_table_counter_catches_stale_counts_and_missing_walks() {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("gravify-table-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let stale = dir.join("stale.md");
    std::fs::write(
        &stale,
        "# Test\n\n## Count\n\n\
| Surface | Matches, walk | Matches, walk to write | Differs | Missing | Official side unconfirmed |\n\
| --- | --- | --- | --- | --- | --- |\n\
| Sample | 0 | 0 | 0 | 0 | 0 |\n\
| **All 0 rows** | 0 | 0 | 0 | 0 | 0 |\n\n\
## Sample\n\n\
| Control | Context | Input | Code | Official result | gravify result | Status |\n\
| --- | --- | --- | --- | --- | --- | --- |\n\
| S1 | any | click | `1` | Does it | Same | missing |\n",
    )
    .unwrap();
    let out = run_counter(&["--check", stale.to_str().unwrap(), "--root", root.to_str().unwrap()]);
    assert!(!out.status.success(), "expected stale count table to fail");

    let ghost = dir.join("ghost.md");
    std::fs::write(
        &ghost,
        "# Test\n\n## Count\n\n\
| Surface | Matches, walk | Matches, walk to write | Differs | Missing | Official side unconfirmed |\n\
| --- | --- | --- | --- | --- | --- |\n\
| Sample | 1 | 0 | 0 | 0 | 0 |\n\
| **All 1 rows** | 1 | 0 | 0 | 0 | 0 |\n\n\
## Sample\n\n\
| Control | Context | Input | Code | Official result | gravify result | Status |\n\
| --- | --- | --- | --- | --- | --- | --- |\n\
| S1 | any | click | `1` | Does it | Same | matches (walk: `no_such_test_name_xyz`) |\n",
    )
    .unwrap();
    let out = run_counter(&["--check", ghost.to_str().unwrap(), "--root", root.to_str().unwrap()]);
    assert!(!out.status.success(), "expected nonexistent walk name to fail");

    let _ = std::fs::remove_dir_all(&dir);
}
