//! Short paths for entries with the same name. Only the index sees every namesake.

/// The complete label is also the spelling in a saved arrival draft. The byte
/// positions belong to the current index and never enter the draft.
#[derive(Clone, Debug, Default, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct FileClue {
    full: String,
    #[serde(skip)]
    differences: Vec<usize>,
}

// An arrival step compares its input with the form before clearing it on
// Redo. Another namesake or a draft round trip cannot change that input.
impl PartialEq for FileClue {
    fn eq(&self, other: &Self) -> bool {
        self.full == other.full
    }
}

impl std::hash::Hash for FileClue {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.full, state);
    }
}

impl std::ops::Deref for FileClue {
    type Target = str;

    fn deref(&self) -> &str {
        &self.full
    }
}

impl std::fmt::Display for FileClue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.full)
    }
}

impl From<&str> for FileClue {
    fn from(full: &str) -> Self {
        Self {
            full: full.to_owned(),
            differences: Vec::new(),
        }
    }
}

impl FileClue {
    pub fn full(&self) -> &str {
        &self.full
    }

    pub fn differences(&self) -> &[usize] {
        &self.differences
    }

    /// Compare the very strings the DM sees. The search and display order
    /// stays the order of the input files, independent of the comparison.
    pub fn for_paths(paths: &[&str]) -> Vec<Self> {
        let mut ends = super::path_ends(paths);
        // An omitted ancestor is not the branch that tells two folders apart.
        let mut omitted = Vec::new();
        for (at, end) in ends.iter_mut().enumerate() {
            if end.starts_with("…/") {
                end.replace_range(.."…/".len(), "");
                omitted.push(at);
            }
        }
        let mut clues = Self::for_labels(ends);
        if !omitted.is_empty() {
            let prefix = Self::from("…/");
            for at in omitted {
                clues[at] = std::mem::take(&mut clues[at]).prefixed(&prefix, "");
            }
        }
        clues
    }

    pub(super) fn for_labels(labels: Vec<String>) -> Vec<Self> {
        let mut order: Vec<_> = labels.into_iter().enumerate().collect();
        order.sort_unstable_by(|a, b| a.1.cmp(&b.1));
        let marks = crate::matching::differences(&order, |(_, end)| end);
        let mut clues = vec![Self::default(); order.len()];
        for ((at, full), mut differences) in order.into_iter().zip(marks) {
            // Keep the first folder on both a parent and its longer child.
            // Without a mark the parent could not be shortened.
            if let Some(&first) = differences.first()
                && full.as_bytes()[..first].contains(&b'/')
            {
                differences.insert(0, 0);
            }
            if full.is_empty() {
                differences.clear();
            }
            // A split can lie inside a character, on a slash or just past
            // the shorter label. Keep the last real letter of a shorter part.
            for split in &mut differences {
                *split = full.floor_char_boundary(*split);
                if *split == full.len() || full.as_bytes()[*split] == b'/' {
                    let part = full[..*split].trim_end_matches('/');
                    *split = part.floor_char_boundary(part.len().saturating_sub(1));
                }
            }
            differences.dedup();
            clues[at] = Self { full, differences };
        }
        clues
    }

    /// Keep both the differences between sources and those within this source.
    pub(super) fn prefixed(self, prefix: &Self, separator: &str) -> Self {
        let offset = prefix.len() + separator.len();
        let mut differences = prefix.differences.clone();
        differences.extend(self.differences.into_iter().map(|at| offset + at));
        Self {
            full: format!("{prefix}{separator}{}", self.full),
            differences,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omitted_ancestors_do_not_hide_the_last_folder_or_reorder_the_files() {
        let clues = FileClue::for_paths(&[
            "Reach/West/New/A.md",
            "East/Old/A.md",
            "Reach/East/New/A.md",
            "West/Old/A.md",
        ]);
        let shown: Vec<_> = clues.iter().map(FileClue::full).collect();
        assert_eq!(
            shown,
            ["…/West/New/", "East/Old/", "…/East/New/", "West/Old/"]
        );
        assert_eq!(clues[0].differences(), [4, 9]);
        assert_eq!(clues[1].differences(), [0, 5]);
        assert_eq!(clues[2].differences(), [4, 9]);
        assert_eq!(clues[3].differences(), [0, 5]);
    }

    #[test]
    fn the_parent_and_its_child_keep_distinct_marks() {
        let clues = FileClue::for_paths(&[
            "Items/Treasures gathered from the shores of Westport/Glimmer.md",
            "Items/Treasures gathered from the shores of Westport/Watch/Glimmer.md",
            "Items/Mountain/Watch/Glimmer.md",
        ]);
        let parent = "Treasures gathered from the shores of Westport/";
        assert_eq!(clues[0].full(), parent);
        assert_eq!(clues[0].differences(), [0, parent.len() - 2]);
        assert_eq!(clues[1].full(), format!("…/{parent}Watch/"));
        assert_eq!(clues[1].differences(), [4, 4 + parent.len()]);
        assert_eq!(clues[2].full(), "…/Mountain/Watch/");
        assert_eq!(clues[2].differences(), [4]);

        let repeated =
            FileClue::for_paths(&["Items/West/Glimmer.md", "Items/West/West/Glimmer.md"]);
        assert_eq!(repeated[0].full(), "Items/West/");
        assert_eq!(repeated[0].differences(), [0]);
        assert_eq!(repeated[1].full(), "…/West/West/");
        assert_eq!(repeated[1].differences(), [4]);
        let exact = FileClue::for_paths(&["East/A.md", "East/East/A.md"]);
        assert_eq!(exact[0].differences(), [0, 3]);
        assert_eq!(exact[1].differences(), [0, 5]);
    }

    #[test]
    fn splits_keep_whole_characters_at_a_slash_or_the_end() {
        let clues = FileClue::for_labels(
            ["Café", "Café/", "Cafés/", "Cafê/"]
                .map(String::from)
                .into(),
        );
        assert_eq!(clues[0].differences(), [3]);
        assert_eq!(clues[1].differences(), [3]);
        assert_eq!(clues[2].differences(), [3, 5]);
        assert_eq!(clues[3].differences(), [3]);
    }

    #[test]
    fn a_package_and_its_folder_keep_their_marks_only_in_the_live_index() {
        let owners = FileClue::for_labels(
            ["Bestiary · Book Two", "Bestiary · Book One"]
                .map(String::from)
                .into(),
        );
        let mut clues = FileClue::for_paths(&["Reach/West/Old/A.md", "Reach/East/Old/A.md"]);
        let file = clues.remove(0).prefixed(&owners[0], " · ");
        assert_eq!(file.full(), "Bestiary · Book Two · …/West/Old/");
        assert_eq!(
            file.differences(),
            ["Bestiary · Book ".len(), "Bestiary · Book Two · …/".len()]
        );
        let saved = serde_yaml_ng::to_value(&file).unwrap();
        assert_eq!(saved, serde_yaml_ng::Value::String(file.full().into()));
        let restored: FileClue = serde_yaml_ng::from_value(saved).unwrap();
        assert!(restored.differences().is_empty());
        assert_eq!(file, restored);
        assert!(std::collections::HashSet::from([file]).contains(&restored));
    }
}
