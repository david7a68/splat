#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use std::{
    fs,
    process::{Command, Output},
};
fn run(root: &std::path::Path, command: &str, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_splat"))
        .arg(command)
        .arg(root)
        .args(flags)
        .env("XDG_CONFIG_HOME", root.join(".config"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap()
}
fn failed(root: &std::path::Path) -> String {
    let check = run(root, "check", &[]);
    assert_eq!(check.status.code(), Some(1));
    String::from_utf8(check.stdout).unwrap()
}

fn note(schema: u64, name: &str) -> String {
    let id = uuid::Uuid::new_v4();
    format!(
        "---\nsplat_schema: {schema}\nsplat_id: {id}\nsplat_kind: world\nsplat_name: {name}\nsplat_type: npc\n---\n\n# {name}\n"
    )
}

#[test]
fn check_reports_each_unreadable_file_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Wren.md"), note(2, "Wren")).unwrap();
    let check = run(dir.path(), "check", &[]);
    assert!(check.status.success());
    let output = String::from_utf8(check.stdout).unwrap();
    assert!(
        output.contains("1 files loaded; 0 flags or unreadable files."),
        "{output}"
    );
    let files = [
        ("Rook.md", note(1, "Rook")),
        ("Broken.md", "---\nsplat_schema: [\n---\n".into()),
        (
            "Timeline.md",
            "---\ntimeline_version: 1\ntimeline: []\n---\n\nKeep this prose.\n".into(),
        ),
    ];
    for (name, text) in &files {
        fs::write(dir.path().join(name), text).unwrap();
    }
    // A folder that does not open stops only itself.
    #[cfg(unix)]
    let shut = |mode| {
        let shut = dir.path().join("lost+found");
        fs::create_dir_all(&shut).unwrap();
        fs::set_permissions(shut, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
    };
    #[cfg(unix)]
    shut(0o000);
    let output = failed(dir.path());
    #[cfg(unix)]
    {
        shut(0o755);
        assert!(output.contains("lost+found:"), "{output}");
    }
    for line in [
        "Rook.md:1: splat_schema must be 2, the format that Splat reads.",
        "Broken.md:",
        "Timeline.md:2: Unsupported timeline version (expected 3).",
    ] {
        assert!(output.contains(line), "{output}");
    }
    for (name, text) in files {
        assert_eq!(fs::read_to_string(dir.path().join(name)).unwrap(), text);
    }
}

#[test]
fn only_check_is_a_command() {
    let dir = tempfile::tempdir().unwrap();
    for (command, flags) in [("convert", &[][..]), ("check", &["--verify"])] {
        let result = run(dir.path(), command, flags);
        assert_eq!(result.status.code(), Some(2), "{command} {flags:?}");
        let words = String::from_utf8(result.stdout).unwrap();
        assert!(words.contains("Usage: splat check <folder>"));
    }
}

/// A saved flag names its line once, with the entry it came from.
#[test]
fn malformed_run_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("Encounter Runs");
    fs::create_dir(&runs).unwrap();
    fs::write(runs.join("Broken.json"), "{\n \"state\": [").unwrap();
    let words = "Line 19: Hit Points “about twenty” was not read. Start with a number, such as 22 (4d8 + 4).";
    let entry = serde_json::json!({
        "path": "Wolf.md", "id": "00000000-0000-0000-0000-000000000002", "key": null,
        "name": "Wolf", "kind": "world",
        "fields": {"splat_schema": 2, "splat_world": {}}, "body": "",
        "inventory": [], "inventory_containers": [],
        "flags": [{"line": 19, "message": words}],
    });
    let run = serde_json::json!({"state": {"definitions": [entry]}, "version": 1});
    fs::write(runs.join("Flagged.json"), run.to_string()).unwrap();
    let output = failed(dir.path());
    assert!(output.contains("Broken.json:2:"), "{output}");
    let mut flags = output
        .lines()
        .filter(|line| line.contains("(entry Wolf.md"));
    let flag = flags.next().expect("the flag");
    assert!(
        flag.contains(words) && flag.matches("19").count() == 1,
        "{output}"
    );
    assert!(flags.next().is_none(), "{output}");
}
