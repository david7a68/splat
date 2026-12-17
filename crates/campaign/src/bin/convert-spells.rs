//! An explicit upgrade for packages outside a campaign.
use splat_campaign::former;
use splat_content::content;
use std::{env, path::Path, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [root] = args.as_slice() else {
        eprintln!("Usage: convert-spells PACKAGE_DIRECTORY");
        return ExitCode::from(2);
    };
    let root = Path::new(root);
    let folder = match content::read_folder(root) {
        Ok(folder) => folder,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    let converted = former::convert_spells(root, &folder);
    println!("Spells converted: {}", converted.changed);
    for (path, why) in &converted.kept {
        eprintln!("{path}: {why}");
    }
    for error in &folder.errors {
        eprintln!("{}: {}", error.path, error.message);
    }
    let mut failed = !converted.kept.is_empty() || !folder.errors.is_empty();
    for spell in folder.entries.iter().filter(|entry| entry.kind == "spell") {
        for flag in &spell.flags {
            if flag.kind != content::layout::FlagKind::FormerSpell {
                eprintln!("{}: {}", spell.path, flag.message);
                failed = true;
            }
        }
    }
    ExitCode::from(u8::from(failed))
}
