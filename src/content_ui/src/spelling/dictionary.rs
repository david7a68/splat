//! Select once per process. Keep tests independent of the host's language and files.
use icu_locale_core::DataLocale;
use spellbook::Dictionary;
use std::{path::PathBuf, sync::OnceLock};

pub(super) struct Selected {
    book: Dictionary,
    english: bool,
}

impl Selected {
    pub(super) fn check(&self, word: &str, lower: &str) -> bool {
        // English has always left words in other scripts unmarked.
        (self.english && !lower.is_ascii())
            || self.book.check(lower)
            || (word != lower && self.book.check(word))
    }

    pub(super) fn suggestions(&self, word: &str) -> Vec<String> {
        let mut choices = Vec::new();
        self.book.suggest(&word.replace('’', "'"), &mut choices);
        choices.truncate(5);
        choices
    }
}

pub(super) fn dictionary() -> &'static Selected {
    static DEFAULT: OnceLock<Selected> = OnceLock::new();
    DEFAULT.get_or_init(|| {
        #[cfg(any(test, feature = "test-support"))]
        {
            select(["en-US"], &[])
        }

        #[cfg(not(any(test, feature = "test-support")))]
        {
            let mut dirs = Vec::new();
            if let Some(paths) = std::env::var_os("DICPATH") {
                dirs.extend(std::env::split_paths(&paths).filter(|p| p.is_absolute()));
            }
            if let Some(base) = directories::BaseDirs::new() {
                dirs.push(base.data_dir().join("hunspell"));
                #[cfg(target_os = "macos")]
                dirs.push(base.home_dir().join("Library/Spelling"));
            }
            if let Some(paths) = std::env::var_os("XDG_DATA_DIRS") {
                dirs.extend(
                    std::env::split_paths(&paths)
                        .filter(|p| p.is_absolute())
                        .map(|p| p.join("hunspell")),
                );
            }
            dirs.extend(
                [
                    "/usr/local/share/hunspell",
                    "/usr/share/hunspell",
                    "/usr/share/myspell/dicts",
                    "/usr/share/myspell",
                    "/run/current-system/sw/share/hunspell",
                    "/Library/Spelling",
                ]
                .map(PathBuf::from),
            );
            select(sys_locale::get_locales(), &dirs)
        }
    })
}

fn select(locales: impl IntoIterator<Item = impl AsRef<str>>, dirs: &[PathBuf]) -> Selected {
    let installed = |name: &str| {
        dirs.iter().find_map(|dir| {
            let aff = std::fs::read_to_string(dir.join(format!("{name}.aff"))).ok()?;
            let dic = std::fs::read_to_string(dir.join(format!("{name}.dic"))).ok()?;
            if aff.trim().is_empty() || dic.lines().skip(1).all(|line| line.trim().is_empty()) {
                return None;
            }
            Dictionary::new(&aff, &dic).ok()
        })
    };

    // sys-locale supplies BCP 47 tags. Use only parsed subtags as file names.
    for tag in locales {
        let Ok(locale) = tag.as_ref().parse::<DataLocale>() else {
            continue;
        };
        let language = locale.language.as_str();
        let english = language == "en";
        if let Some(region) = locale.region {
            let name = format!("{language}_{region}");
            if let Some(book) = installed(&name).or_else(|| bundled(&name)) {
                return Selected { book, english };
            }
        }
        if let Some(book) = installed(language) {
            return Selected { book, english };
        }
    }
    #[allow(
        clippy::expect_used,
        reason = "the US dictionary ships with the binary"
    )]
    Selected {
        book: bundled("en_US").expect("bundled US dictionary"),
        english: true,
    }
}

fn bundled(name: &str) -> Option<Dictionary> {
    macro_rules! english {
        ($variant:literal) => {
            Dictionary::new(
                include_str!(concat!("../../../../assets/spelling/", $variant, ".aff")),
                include_str!(concat!("../../../../assets/spelling/", $variant, ".dic")),
            )
            .ok()
        };
    }
    match name {
        "en_AU" => english!("en_AU"),
        "en_CA" => english!("en_CA"),
        "en_GB" => english!("en_GB"),
        "en_US" => english!("en_US"),
        "en_ZA" => english!("en_ZA"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use splat_campaign::file_batch::{self, Written};

    #[test]
    fn regional_english_and_fallback() {
        for tag in ["en-CA", "en-Latn-gb", "en-AU", "en-ZA"] {
            let selected = select(["C", "fr-FR", tag, "en-US"], &[]);
            assert!(selected.book.check("colour"), "{tag} should accept colour");
            assert!(selected.book.check("centre"), "{tag} should accept centre");
            assert!(
                selected.book.check(if tag == "en-CA" {
                    "aluminum"
                } else {
                    "aluminium"
                }),
                "{tag}"
            );
            let choices = selected.suggestions("colur");
            assert!(choices.iter().any(|s| s == "colour"), "{tag} {choices:?}");
        }
        let fallback = select(["POSIX", "xx-YY"], &[]);
        assert!(fallback.book.check("color"));
        assert!(!fallback.book.check("colour"));
    }

    #[test]
    fn installed_pairs_follow_locale_order_and_skip_unusable_files() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = [dir.path().to_owned()];
        let put = |name: &str, text: &str| {
            assert!(matches!(
                file_batch::write(&dir.path().join(name), None, text.as_bytes()),
                Written::Done(())
            ));
        };
        put("fr_CA.aff", "SET UTF-8\n");
        put("fr.aff", "SET UTF-8\n");
        put("fr.dic", "1\nforêt\n");
        let french = || select(["fr-CA", "en-US"], &dirs);
        let generic = french();
        let mut checked = Vec::new();
        super::super::words("FORÊT forêtt fore\u{302}t", |_, word| {
            checked.push(generic.check(word, &super::super::key(word)));
        });
        assert_eq!(checked, [true, false]);
        put("fr_CA.dic", "1\nbleuet\n");
        assert!(french().book.check("bleuet"));
        put("en_CA.aff", "SET UTF-8\n");
        put("en_CA.dic", "invalid\ncolourless\n");
        assert!(select(["en-CA"], &dirs).book.check("colour"));
        put("en_GB.aff", "SET UTF-8\n");
        put("en_GB.dic", "1\nzogwort\n");
        assert!(select(["en-GB"], &dirs).book.check("zogwort"));
    }
}
