//! Embedded, read-only SRD source package and completeness checks.
use super::{Diagnostic, Entry, Report, validate};
use include_dir::Dir;
use rayon::prelude::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

pub const SOURCE_URL: &str =
    "https://media.dndbeyond.com/compendium-images/srd/5.2/SRD_CC_v5.2.1.pdf";
/// The official PDF that `source.txt` was extracted from, relative to the repository root. The app
/// does not embed it: provenance that names it is checked against `PDF_HASH`.
pub const SOURCE_PDF: &str = "builtin/srd-5.2.1.pdf";
pub const PDF_HASH: &str = "8974902d109d6e63672d7c490bde9ccf052410503d9cfa768237154fbc5e3d87";
const TEXT_HASH: &str = "4456eaa81743ed341c13f19d1d7ced344a6adcbb15367941875ee45cd3f2e562";
const COUNTS: [(&str, usize); 6] = [
    ("spell", 339),
    ("magic_item", 258),
    ("creature", 336),
    ("glossary", 155),
    ("page", 364),
    ("package", 1),
];
pub const ATTRIBUTION: &str = "This work includes material from the System Reference Document 5.2.1 (“SRD 5.2.1”) by Wizards of the Coast LLC, available at https://www.dndbeyond.com/srd. The SRD 5.2.1 is licensed under the Creative Commons Attribution 4.0 International License, available at https://creativecommons.org/licenses/by/4.0/legalcode.";

#[derive(Deserialize)]
struct Inventory {
    format: u32,
    source_url: String,
    source_sha256: String,
    source_text_sha256: String,
    pages: usize,
    counts: BTreeMap<String, usize>,
    files: Vec<Record>,
}

#[derive(Deserialize)]
struct Record {
    path: String,
    sha256: String,
    category: String,
    pages: Vec<usize>,
}

pub struct Package {
    pub entries: Vec<Entry>,
    pub report: Report,
}

/// The source bytes are embedded, so loading needs no network or working directory.
pub fn source_file(path: &str) -> Option<&'static [u8]> {
    splat_assets::SRD.get_file(path).map(|file| file.contents())
}

/// A source file for a check: an embedded note or a file only the checks read
/// (`splat_assets::SRD_CHECK_FILES`). Only checks call this, so the app does not link those files.
pub fn check_file(path: &str) -> Option<&'static [u8]> {
    splat_assets::SRD_CHECK_FILES
        .iter()
        .find(|(name, _)| *name == path)
        .map(|(_, bytes)| *bytes)
        .or_else(|| source_file(path))
}

fn embedded_files() -> BTreeMap<String, &'static [u8]> {
    fn files<'a>(dir: &'a Dir<'a>, out: &mut BTreeMap<String, &'a [u8]>) {
        for file in dir.files() {
            out.insert(file.path().to_string_lossy().into_owned(), file.contents());
        }
        for subdir in dir.dirs() {
            files(subdir, out);
        }
    }
    let mut contents = BTreeMap::new();
    files(&splat_assets::SRD, &mut contents);
    contents
}

/// The embedded notes together with the source files only this check reads.
fn verification_files() -> BTreeMap<String, &'static [u8]> {
    let mut files = embedded_files();
    files.extend(
        splat_assets::SRD_CHECK_FILES
            .iter()
            .map(|(path, bytes)| ((*path).to_owned(), *bytes)),
    );
    files
}

pub fn load() -> Package {
    verify(&verification_files())
}

/// The SRD notes, parsed once for use in the app. `load` also audits their original sources.
pub fn entries() -> &'static [Entry] {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let files = embedded_files();
        let Ok(inventory) = read_inventory(&files) else {
            return Vec::new();
        };
        let fields = super::fields::FieldPool::default();
        inventory
            .files
            .par_iter()
            .map(|record| {
                files
                    .get(&record.path)
                    .and_then(|bytes| parse_note(record, bytes, Entry::parse_embedded).ok())
                    .map(|mut entry| {
                        entry.fields.pack(&fields, false);
                        entry
                    })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .flatten()
            .collect()
    })
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn read_inventory(files: &BTreeMap<String, &[u8]>) -> Result<Inventory, String> {
    let bytes = files
        .get("inventory.json")
        .ok_or("Missing inventory.json")?;
    serde_json::from_slice(bytes).map_err(|e| e.to_string())
}

fn parse_note<'a>(
    record: &Record,
    bytes: &'a [u8],
    parse: impl FnOnce(&str, &'a str) -> Result<Entry, String>,
) -> Result<Entry, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    parse(&record.path, text)
}

fn verify(files: &BTreeMap<String, &[u8]>) -> Package {
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    let mut error = |path: &str, message: &str| {
        errors.push(Diagnostic {
            path: path.into(),
            message: message.into(),
        })
    };
    let inventory = match read_inventory(files) {
        Ok(value) => value,
        Err(message) => {
            error("inventory.json", &message);
            return Package {
                entries,
                report: Report {
                    errors,
                    ..validate(&[])
                },
            };
        }
    };
    let counts = COUNTS[..4]
        .iter()
        .map(|(k, v)| (k.to_string(), *v))
        .collect();
    if inventory.format != 1
        || inventory.pages != 364
        || inventory.source_url != SOURCE_URL
        || inventory.source_sha256 != PDF_HASH
        || inventory.source_text_sha256 != TEXT_HASH
        || inventory.counts != counts
    {
        error(
            "inventory.json",
            "Source identity, page count, or category counts differ from pinned SRD 5.2.1",
        );
    }
    // The PDF stays in the repository (`SOURCE_PDF`), not in the app: nothing in the app reads it.
    if files
        .get("source.txt")
        .is_none_or(|bytes| hash(bytes) != TEXT_HASH)
    {
        error("source.txt", "Missing or changed pinned source");
    }
    for path in ["LICENSE.txt", "Package.md"] {
        if files
            .get(path)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .is_none_or(|text| !text.contains(ATTRIBUTION))
        {
            error(path, "Missing required SRD attribution");
        }
    }
    let mut expected_files: BTreeSet<String> = [
        "source.txt",
        "LICENSE.txt",
        "inventory.json",
        "transcription_patches.json",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let mut actual_counts = BTreeMap::<String, usize>::new();
    let mut page_numbers = BTreeSet::new();
    // Hashing and parsing each note is independent; the checks below keep inventory order.
    let mut checked = inventory
        .files
        .par_iter()
        .map(|record| {
            files
                .get(&record.path)
                .map(|bytes| (hash(bytes), parse_note(record, bytes, Entry::parse)))
        })
        .collect::<Vec<_>>()
        .into_iter();
    for record in &inventory.files {
        let checked = checked.next().flatten();
        if !expected_files.insert(record.path.clone()) {
            error(&record.path, "Duplicate inventory path");
        }
        *actual_counts.entry(record.category.clone()).or_default() += 1;
        if record.pages.is_empty()
            || record.pages.iter().any(|p| !(1..=364).contains(p))
            || record.pages.windows(2).any(|p| p[0] >= p[1])
        {
            error(&record.path, "Invalid source page range");
        }
        if record.category == "page" {
            if record.pages.len() != 1 {
                error(&record.path, "Page note must cover exactly one page");
            }
            page_numbers.extend(record.pages.iter().copied());
        }
        let Some((digest, parsed)) = checked else {
            error(&record.path, "Missing indexed note");
            continue;
        };
        if digest != record.sha256 {
            error(&record.path, "Note hash mismatch");
        }
        match parsed {
            Ok(entry) => {
                if entry.category() != record.category {
                    error(&record.path, "Category differs from inventory");
                }
                let pages = entry
                    .reference_metadata()
                    .and_then(|m| super::field(m, "pages"))
                    .and_then(|v| serde_yaml_ng::from_value::<Vec<usize>>(v.clone()).ok());
                if pages.as_ref() != Some(&record.pages) {
                    error(&record.path, "Pages differ from inventory");
                }
                if !entry
                    .key
                    .as_deref()
                    .is_some_and(|k| k.starts_with("dnd2024:"))
                {
                    error(&record.path, "Entry outside built-in namespace");
                }
                entries.push(entry);
            }
            Err(message) => error(&record.path, &message),
        }
    }
    if expected_files != files.keys().cloned().collect() {
        error("inventory.json", "File membership differs from inventory");
    }
    if actual_counts != COUNTS.iter().map(|(k, v)| (k.to_string(), *v)).collect()
        || page_numbers != (1..=364).collect()
    {
        error("inventory.json", "Incomplete entry or page coverage");
    }
    // Independently compare every page with the full extracted source and its listed corrections.
    let patches: Vec<serde_json::Value> = files
        .get("transcription_patches.json")
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(bytes).ok())
        .and_then(|data| data["patches"].as_array().cloned())
        .unwrap_or_default();
    if let Some(text) = files
        .get("source.txt")
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
    {
        let pages: Vec<_> = text.split('\u{c}').collect();
        if pages.len() != 365 || !pages[364].trim().is_empty() {
            error("source.txt", "Invalid page breaks");
        }
        for (index, page) in pages.iter().take(364).enumerate() {
            let path = format!("pages/{:03}.md", index + 1);
            let mut page = (*page).to_owned();
            for patch in patches.iter().filter(|p| p["page"] == index + 1) {
                let (find, replace) = (
                    patch["find"].as_str().unwrap_or_default(),
                    patch["replace"].as_str().unwrap_or_default(),
                );
                if find.is_empty() || !page.contains(find) {
                    error(&path, "Transcription patch does not match the source text");
                }
                page = page.replace(find, replace);
            }
            let expected = page
                .trim_end()
                .lines()
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n");
            let actual = entries
                .iter()
                .find(|e| e.path == path)
                .and_then(|e| e.body.split_once("```text\n"))
                .and_then(|(_, s)| s.split_once("\n```\n").map(|(page, _)| page));
            if actual != Some(expected.as_str()) {
                error(&path, "Page text differs from full source extraction");
            }
        }
    }
    let mut report = validate(&entries);
    report.errors.extend(errors);
    report.limitations.push("All page text is included. The original PDF is not: the repository keeps it beside the package. Named entries are source excerpts, not typed spells, items, or creatures. PDF extraction can change table layout; consult the original PDF for typography.".into());
    Package { entries, report }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "the test reads the repository's copy of the pinned source PDF"
    )]
    fn repository_keeps_the_pinned_source_pdf_outside_the_app() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let pdf = std::fs::read(root.join(SOURCE_PDF)).expect("the repository keeps the SRD PDF");
        assert_eq!(hash(&pdf), PDF_HASH);
        assert!(splat_assets::SRD.get_file("source.pdf").is_none());
    }

    #[test]
    fn the_app_embeds_only_the_files_it_reads() {
        for (dir, path) in [
            (&splat_assets::SRD, "source.txt"),
            (&splat_assets::SRD, "transcription_patches.json"),
            (&splat_assets::DEFINITIONS, "contracts.json"),
            (&splat_assets::DEFINITIONS, "coverage.json"),
            (&splat_assets::MECHANICS, "generated/coverage.json"),
        ] {
            assert!(dir.get_file(path).is_none(), "{path} is embedded");
        }
        for (dir, path) in [
            (&splat_assets::SRD, "inventory.json"),
            (&splat_assets::SRD, "Package.md"),
            (&splat_assets::DEFINITIONS, "LICENSE.txt"),
        ] {
            assert!(dir.get_file(path).is_some(), "{path} is missing");
        }
    }

    #[test]
    fn complete_embedded_source_loads_without_network() {
        let package = load();
        assert!(
            package.report.errors.is_empty(),
            "{:?}",
            package.report.errors
        );
        assert_eq!(package.report.entries, 1453);
        assert_eq!(package.report.reference_only, 1452);
        assert_eq!(package.report.executable_entries, 0);
        for (name, category, text) in [
            ("Hydra", "creature", "Reactive Heads."),
            ("Gray Ooze", "creature", "Pseudopod."),
            ("Animated Object", "creature", "Actions"),
            ("Avatar of Death", "creature", "Actions"),
            ("Acid Splash", "spell", "Cantrip Upgrade"),
            ("Zone of Truth", "spell", "deliberate lie"),
            (
                "Amulet of Proof against Detection and Location",
                "magic_item",
                "Divination",
            ),
            ("Efficient Quiver", "magic_item", "compartment"),
            ("Tome of Leadership and Influence", "magic_item", "Charisma"),
        ] {
            let entry = package
                .entries
                .iter()
                .find(|e| e.name.eq_ignore_ascii_case(name) && e.category() == category)
                .unwrap_or_else(|| panic!("Missing {name}"));
            assert!(entry.body.contains(text), "Incomplete {name}");
        }
    }

    #[test]
    fn altered_or_missing_content_fails_verification() {
        let mut files = verification_files();
        files.insert("source.txt".into(), b"changed");
        files.insert("pages/001.md".into(), b"changed");
        files.remove("spell/acid_arrow.md");
        let report = verify(&files).report;
        for path in ["source.txt", "pages/001.md", "spell/acid_arrow.md"] {
            assert!(
                report.errors.iter().any(|e| e.path == path),
                "Missing diagnostic for {path}"
            );
        }
    }
}
