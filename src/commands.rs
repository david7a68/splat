//! Dispatch before the instance lock, keyring, or window is opened.
use splat_campaign::folder_check;
use std::{io::Write, path::Path};

/// This build's version, as `splat --version` and Settings say it.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn run(args: &[String], out: &mut impl Write) -> i32 {
    match execute(args, out) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(out, "{error}");
            2
        }
    }
}
fn execute(args: &[String], out: &mut impl Write) -> Result<i32, String> {
    if let [flag] = args
        && matches!(flag.as_str(), "--version" | "-V")
    {
        writeln!(out, "splat {VERSION}").map_err(|e| e.to_string())?;
        return Ok(0);
    }
    if args.len() != 2 || args[0] != "check" {
        return Err(usage());
    }
    let root = Path::new(&args[1])
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let (problems, count) = folder_check::check(&root)?;
    for problem in &problems {
        writeln!(out, "{problem}").map_err(|e| e.to_string())?;
    }
    writeln!(
        out,
        "{count} files loaded; {} flags or unreadable files.",
        problems.len()
    )
    .map_err(|e| e.to_string())?;
    Ok(i32::from(!problems.is_empty()))
}
fn usage() -> String {
    "Usage: splat check <folder>\n       splat --version".into()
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
