//! Validate embedded SRD or local authored notes without writing to either.
use splat_content::content::{
    Diagnostic, builtin, read_directory, validate, validate_with_builtin,
};
use std::path::Path;

fn main() {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let with_builtin = args.first().is_some_and(|arg| arg == "--with-builtin");
    if with_builtin {
        args.remove(0);
    }
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!(
            "Usage: verify-content [--check-characters CACHE_DIRECTORY | [--with-builtin] DIRECTORY ...]\nNo arguments: verify embedded SRD completeness.\n--check-characters: compare cached D&D Beyond characters with the SRD rules; fail on a difference or a choice the rules do not allow. An unset choice is reported but is not a failure.\nDirectories: check marked notes together for structure and references. --with-builtin resolves shared SRD dependencies. Read-only; no simulation."
        );
        return;
    }
    if args.first().is_some_and(|arg| arg == "--check-characters") {
        let [_, directory] = args.as_slice() else {
            eprintln!("--check-characters takes one directory");
            std::process::exit(2);
        };
        check_characters(Path::new(directory));
        return;
    }
    let report = if args.is_empty() {
        builtin::load().report
    } else {
        let mut entries = Vec::new();
        let mut errors = Vec::new();
        for path in args {
            match read_directory(Path::new(&path)) {
                Ok((mut found, mut diagnostics)) => {
                    entries.append(&mut found);
                    errors.append(&mut diagnostics);
                }
                Err(message) => errors.push(Diagnostic { path, message }),
            }
        }
        let mut report = if with_builtin {
            match validate_with_builtin(&entries) {
                Ok(report) => report,
                Err(message) => {
                    errors.push(Diagnostic {
                        path: "builtin".into(),
                        message,
                    });
                    validate(&entries)
                }
            }
        } else {
            validate(&entries)
        };
        report.errors.extend(errors);
        if report.entries == 0 {
            report.errors.push(Diagnostic {
                path: "input".into(),
                message: "No content notes found".into(),
            });
        }
        report
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("Report is serializable")
    );
    if !report.errors.is_empty() {
        std::process::exit(1);
    }
}

fn children(path: &Path) -> std::io::Result<Option<std::fs::ReadDir>> {
    path.metadata()?
        .is_dir()
        .then(|| path.read_dir())
        .transpose()
}

fn check_characters(directory: &Path) {
    use splat_character::character::{Cache, check};
    let mut failures = 0;
    let mut reviewed = 0;
    let mut report = |path: &Path, result: Result<check::Review, String>| {
        let file = path.display().to_string();
        let line = match result {
            Ok(review) => {
                reviewed += 1;
                failures += review.count(check::FindingKind::Differs)
                    + review.count(check::FindingKind::InvalidChoice);
                serde_json::json!({"file": file, "review": review})
            }
            Err(message) => {
                failures += 1;
                serde_json::json!({"file": file, "error": message})
            }
        };
        println!("{line}");
    };
    let mut stack = vec![directory.to_owned()];
    while let Some(path) = stack.pop() {
        match children(&path) {
            Ok(Some(entries)) => {
                for entry in entries {
                    match entry {
                        Ok(entry) => stack.push(entry.path()),
                        Err(error) => report(&path, Err(error.to_string())),
                    }
                }
                continue;
            }
            Err(error) => {
                report(&path, Err(error.to_string()));
                continue;
            }
            Ok(None) => {}
        }
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let result = Cache::read_file(&path).and_then(|record| {
            let entry = record.entry()?;
            check::review(&record, &entry)
        });
        report(&path, result);
    }
    if reviewed == 0 {
        eprintln!("No character records found in {}", directory.display());
        std::process::exit(1);
    }
    if failures > 0 {
        std::process::exit(1);
    }
}
