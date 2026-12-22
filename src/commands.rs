//! Dispatch before the instance lock, keyring, or window is opened.
use splat_campaign::folder_check;
use std::{io::Write, path::Path};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn run(args: &[String], out: &mut impl Write) -> i32 {
    execute(args, out).unwrap_or_else(|error| {
        let _ = writeln!(out, "{error}");
        2
    })
}

fn execute(args: &[String], out: &mut impl Write) -> Result<i32, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (code, answer) = match words[..] {
        ["--version" | "-V"] => (0, format!("splat {VERSION}")),
        ["check", folder] => {
            let root = Path::new(folder)
                .canonicalize()
                .map_err(|e| e.to_string())?;
            let (mut problems, count) = folder_check::check(&root)?;
            let flags = problems.len();
            problems.push(format!(
                "{count} files loaded; {flags} flags or unreadable files."
            ));
            (i32::from(flags > 0), problems.join("\n"))
        }
        _ => return Err("Usage: splat check <folder>\n       splat --version".to_owned()),
    };
    writeln!(out, "{answer}").map_err(|e| e.to_string())?;
    Ok(code)
}

#[cfg(test)]
mod tests {
    /// `--version` prints the version and exits 0; an unknown word gets the usage and exits 2.
    #[test]
    fn version_prints_and_exits() {
        let mut out = Vec::new();
        assert_eq!(super::run(&["--version".to_owned()], &mut out), 0);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            format!("splat {}\n", super::VERSION)
        );
        let mut out = Vec::new();
        assert_eq!(super::run(&["--versions".to_owned()], &mut out), 2);
        assert!(String::from_utf8(out).unwrap().contains("splat --version"));
    }
}
