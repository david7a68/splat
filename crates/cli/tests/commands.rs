use serde_json::Value;
use std::io;
use std::process::Command;

#[test]
fn an_unreadable_cache_names_the_path_and_fails_the_command() -> io::Result<()> {
    let missing = std::env::current_exe()?.join("cache");
    let output = Command::new(env!("CARGO_BIN_EXE_verify-content"))
        .arg("--check-characters")
        .arg(&missing)
        .output()?;
    let fault: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(fault["file"], missing.display().to_string());
    assert!(fault["error"].as_str().is_some_and(|s| !s.is_empty()));
    Ok(())
}
