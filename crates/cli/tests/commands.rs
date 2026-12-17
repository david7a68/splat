use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::process::{Command, Stdio};

#[test]
fn a_note_that_cannot_be_json_does_not_stop_the_next_read() -> io::Result<()> {
    let mut bridge = Command::new(env!("CARGO_BIN_EXE_format-notes"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let input = bridge.stdin.as_mut().unwrap();
    for custom in ["{[a, b]: 1}", "{1: Recovered}"] {
        let text = format!(
            "---\nsplat_schema: 2\nsplat_kind: rule\nsplat_id: 00000000-0000-0000-0000-000000000001\nsplat_name: Rule\ncustom: {custom}\n---\n\n# Rule\n"
        );
        writeln!(
            input,
            "{}",
            json!({"read": {"path": "Rule.md", "text": text}})
        )?;
    }
    let output = bridge.wait_with_output()?;
    let replies = output
        .stdout
        .lines()
        .map(|line| Ok(serde_json::from_str::<Result<String, String>>(&line?)?))
        .collect::<io::Result<Vec<_>>>()?;
    let [Err(error), Ok(text)] = replies.as_slice() else {
        panic!("Expected a refusal followed by a note, got {replies:?}");
    };
    let note: Value = serde_json::from_str(text)?;
    assert!(
        error.contains("Cannot return note fields as JSON"),
        "{error}"
    );
    assert_eq!(note["fields"]["custom"], json!({"1": "Recovered"}));
    assert!(output.status.success());
    Ok(())
}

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
