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

const PDF_HASH: &str = "8974902d109d6e63672d7c490bde9ccf052410503d9cfa768237154fbc5e3d87";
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

pub fn source_file(path: &str) -> Option<&'static [u8]> {
    splat_assets::SRD.get_file(path).map(|file| file.contents())
}

pub(super) fn files(dir: &'static Dir<'static>) -> BTreeMap<&'static str, &'static [u8]> {
    let mut files = BTreeMap::new();
    let mut stack = vec![dir];
    while let Some(dir) = stack.pop() {
        stack.extend(dir.dirs());
        for file in dir.files() {
            files.insert(file.path().to_str().unwrap(), file.contents());
        }
    }
    files
}
fn verification_files() -> BTreeMap<&'static str, &'static [u8]> {
    let mut all = files(&splat_assets::SRD);
    all.extend(splat_assets::SRD_CHECK_FILES.iter().copied());
    all
}
pub fn load() -> Package {
    verify(&verification_files())
}

pub fn entries() -> &'static [Entry] {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let files = files(&splat_assets::SRD);
        let Ok(inventory) = read_inventory(&files) else {
            return Vec::new();
        };
        inventory
            .files
            .par_iter()
            .filter_map(|record| {
                let bytes = files.get(record.path.as_str())?;
                parse_note(record, bytes, Entry::parse_embedded).ok()
            })
            .collect()
    })
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn read_inventory(files: &BTreeMap<&str, &[u8]>) -> Result<Inventory, String> {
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

fn verify(files: &BTreeMap<&str, &[u8]>) -> Package {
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
    let mut expected: BTreeSet<_> = [
        "source.txt",
        "LICENSE.txt",
        "inventory.json",
        "transcription_patches.json",
    ]
    .into_iter()
    .collect();
    let mut actual = BTreeMap::new();
    let mut pages = BTreeSet::new();
    for record in &inventory.files {
        let path = record.path.as_str();
        if !expected.insert(path) {
            error(path, "Duplicate inventory path");
        }
        *actual.entry(record.category.as_str()).or_insert(0) += 1;
        if record.category == "page" {
            pages.extend(record.pages.iter().copied());
        }
        if record.pages.is_empty()
            || record.pages.iter().any(|n| !(1..=364).contains(n))
            || record.pages.windows(2).any(|w| w[0] >= w[1])
            || record.category == "page" && record.pages.len() != 1
        {
            error(path, "Invalid source page range");
        }
        let Some(bytes) = files.get(path) else {
            error(path, "Missing indexed note");
            continue;
        };
        if hash(bytes) != record.sha256 {
            error(path, "Note hash mismatch");
        }
        match parse_note(record, bytes, Entry::parse) {
            Ok(entry) => {
                if entry.category() != record.category
                    || !entry
                        .key
                        .as_deref()
                        .is_some_and(|k| k.starts_with("dnd2024:"))
                    || entry.reference_metadata().and_then(|m| m.get("pages"))
                        != serde_yaml_ng::to_value(&record.pages).ok().as_ref()
                {
                    error(path, "Entry differs from inventory");
                }
                entries.push(entry);
            }
            Err(message) => error(path, &message),
        }
    }
    if expected != files.keys().copied().collect()
        || actual != COUNTS.into_iter().collect()
        || pages != (1..=364).collect()
    {
        error(
            "inventory.json",
            "Incomplete file, category or page coverage",
        );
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
        files.insert("source.txt", b"changed");
        files.insert("pages/001.md", b"changed");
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
