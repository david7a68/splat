//! `splat check`: every file of a campaign folder that Splat cannot read, or reads in part.
use crate::encounter_run::{check_saved_text, read_saved_bytes};
use serde_json::Value;
use splat_campaign::timeline;
use splat_content::content::{self, Entry};
use splat_content::file_fault::{cause, on_read};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The timelines and the JSON files, which `content` does not read.
fn other_files(folder: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    for child in fs::read_dir(folder).map_err(on_read(folder))? {
        let child = child.map_err(on_read(folder))?;
        let (path, name) = (child.path(), child.file_name());
        let kind = child.file_type().map_err(on_read(&path))?;
        if kind.is_symlink() || name.to_string_lossy().starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            other_files(&path, files)?;
        } else if name == timeline::FILE || path.extension().is_some_and(|end| end == "json") {
            files.push(path);
        }
    }
    Ok(())
}

/// The folders where the campaigns under `root` keep their runs.
fn run_folders(root: &Path, entries: &[Entry]) -> Vec<PathBuf> {
    let campaigns = entries.iter().filter(|entry| entry.kind == "campaign");
    let folders = campaigns.map(|entry| {
        let storage = entry.fields.get("splat_run_storage");
        let folder = storage.and_then(|storage| storage.get("directory")?.as_str());
        let manifest = root.join(&entry.path);
        manifest.with_file_name(folder.unwrap_or("Encounter Runs"))
    });
    folders.chain([root.join("Encounter Runs")]).collect()
}

/// What is wrong with the notes that a run keeps.
fn check_entries(value: &Value, problems: &mut Vec<String>) {
    let schema = value.get("fields").and_then(|v| v.get("splat_schema"));
    match value {
        _ if schema.is_some() => match serde_json::from_value::<Entry>(value.clone()) {
            Err(error) => problems.push(at_line(&error.to_string())),
            Ok(entry) => {
                let flags = entry.flags.iter();
                let words = |message| format!(" {message} (entry {})", entry.path);
                problems.extend(flags.map(|flag| words(&flag.message)));
            }
        },
        Value::Object(map) => map.values().for_each(|v| check_entries(v, problems)),
        Value::Array(values) => values.iter().for_each(|v| check_entries(v, problems)),
        _ => {}
    }
}

fn check_run(path: &Path) -> Result<Vec<String>, String> {
    let bytes = read_saved_bytes(path)?;
    let text = String::from_utf8(bytes).map_err(|_| "stream did not contain valid UTF-8")?;
    let value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let mut problems = Vec::new();
    check_entries(&value, &mut problems);
    if problems.is_empty() {
        check_saved_text(&text)?;
    }
    Ok(problems)
}

/// A JSON file outside the run folders: a run, or a file that Splat cannot read.
fn like_a_run(path: &Path) -> bool {
    let value = fs::read(path).ok();
    let value = value.and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    value.is_none_or(|value| value.get("state").is_some() && value.get("version").is_some())
}

/// What is wrong in the folder, and how many files Splat can read.
pub fn check(root: &Path) -> Result<(Vec<String>, usize), String> {
    let (entries, errors) = content::read_directory(root)?;
    let errors = errors.into_iter();
    let mut problems: Vec<_> = errors
        .map(|error| format!("{}:{}", error.path, at_line(&error.message)))
        .collect();
    for entry in &entries {
        let flags = entry.flags.iter();
        problems.extend(flags.map(|flag| format!("{}: {}", entry.path, flag.message)));
    }
    let mut count = entries.len();
    let runs = run_folders(root, &entries);
    let mut files = Vec::new();
    other_files(root, &mut files)?;
    for path in files {
        let found = if path.ends_with(timeline::FILE) {
            match fs::read_to_string(&path) {
                Err(error) => vec![format!("1: {}", cause(&error))],
                Ok(text) => match timeline::formats::read_file(&text, None) {
                    Err(error) => vec![format!("2: {error}")],
                    Ok(read) => {
                        count += 1;
                        let flags = read.flags.into_iter();
                        flags.map(|flag| format!(" {}", flag.message)).collect()
                    }
                },
            }
        } else if runs.iter().any(|folder| path.starts_with(folder)) || like_a_run(&path) {
            let found = check_run(&path).unwrap_or_else(|error| vec![at_line(&error)]);
            count += usize::from(found.is_empty());
            found
        } else {
            continue;
        };
        let name = path.strip_prefix(root).unwrap_or(&path).display();
        problems.extend(found.iter().map(|words| format!("{name}:{words}")));
    }
    problems.sort();
    Ok((problems, count))
}

/// The words of an error, after the line that they name.
fn at_line(message: &str) -> String {
    let line = message.split_once("line ").map_or("", |(_, rest)| rest);
    let digits = line.find(|c: char| !c.is_ascii_digit());
    let line = line[..digits.unwrap_or(line.len())].parse().unwrap_or(1);
    format!("{line}: {message}")
}
