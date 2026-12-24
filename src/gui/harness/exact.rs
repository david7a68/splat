//! The bytes of the open campaign, and how they compare after an Undo.
use super::{Shell, SplatRoot};
use crate::design::ResultOrder;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Each file under a folder, by its path from there.
pub(super) type Bytes = BTreeMap<PathBuf, Vec<u8>>;

/// Splat makes this file for the first event and keeps it without events.
const STAYS: &str = "Sessions/Timeline.md";

pub(super) fn read(root: &Path) -> Bytes {
    let (mut found, mut folders) = (Bytes::new(), vec![root.to_owned()]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if let Ok(bytes) = std::fs::read(&path) {
                let name = path.strip_prefix(root).expect("a file of the folder");
                found.insert(name.to_owned(), bytes);
            }
        }
    }
    found
}

/// The first file that differs, with its first line that does.
fn difference(wanted: &Bytes, now: &Bytes) -> Option<String> {
    let names = wanted.keys().chain(now.keys());
    let name = names.min_by_key(|name| (wanted.get(*name) == now.get(*name), *name))?;
    let say = |bytes: Option<&Vec<u8>>| bytes.map(|b| String::from_utf8_lossy(b).into_owned());
    let (old, new) = (say(wanted.get(name)), say(now.get(name)));
    let (old, new) = match (old, new) {
        (old, new) if old == new => return None,
        (Some(old), Some(new)) => (old, new),
        (None, _) => return Some(format!("{} is there, and must not be", name.display())),
        (_, None) => return Some(format!("{} is gone", name.display())),
    };
    let (mut left, mut right) = (old.lines(), new.lines());
    let mut line = 0;
    loop {
        line += 1;
        match (left.next(), right.next()) {
            (None, None) => return Some(format!("{}: the line ends differ", name.display())),
            (a, b) if a == b => {}
            (a, b) => {
                let name = name.display();
                return Some(format!("{name}:{line}: wanted {a:?}, found {b:?}"));
            }
        }
    }
}

/// The test clock holds the autosaves.
pub(super) fn autosave(root: &mut SplatRoot) {
    root.app.sessions.save_pending();
    root.app.timeline.save_pending();
    root.app.world_notes.texts().save_pending();
}

/// `now` after an Undo, against the bytes from before the act. A roll and an outcome of a fight
/// stay in its file, and blank lines at the end of a note are not words.
pub(super) fn undone(before: &Bytes, now: &Bytes) -> Option<String> {
    let facts = |all: &Bytes| {
        let plain = |(name, bytes): (&PathBuf, &Vec<u8>)| {
            let mut run = name
                .starts_with("Encounter Runs")
                .then(|| serde_json::from_slice::<serde_json::Value>(bytes).ok())
                .flatten();
            if let Some(state) = run.as_mut().and_then(|run| run["state"].as_object_mut()) {
                state.retain(|key, _| !["log", "random", "past_outcomes"].contains(&key.as_str()));
            }
            let bytes = match run {
                Some(run) => serde_json::to_vec_pretty(&run).expect("a fight"),
                None => {
                    // The session that the fight goes on in stays too.
                    let text = String::from_utf8_lossy(bytes);
                    let words = text.trim_end().split_inclusive([' ', '\n']);
                    words
                        .filter(|word| !word.starts_with("continued_in="))
                        .collect::<String>()
                        .into()
                }
            };
            (name.clone(), bytes)
        };
        all.iter().map(plain).collect::<Bytes>()
    };
    let (before, mut now) = (facts(before), facts(now));
    let no_event = |text: &Vec<u8>| !text.windows(3).any(|start| start == b"\n- ");
    if !before.contains_key(Path::new(STAYS)) && now.get(Path::new(STAYS)).is_some_and(no_event) {
        now.remove(Path::new(STAYS));
    }
    difference(&before, &now)
}

impl Shell {
    /// Two seconds with no act: the typed words go to their files, and the forms to the drafts.
    fn idle(&mut self) {
        self.update(|root, _, cx| {
            autosave(root);
            root.checkpoint();
            cx.notify();
        });
    }

    /// The step that the key takes next. This draws no frame.
    pub(super) fn next_step(&mut self, redo: bool) -> Option<(ResultOrder, String)> {
        self.update_root(|root, _, _| root.next_step(redo))
    }

    /// The files of the open campaign after `idle`. None are there while no campaign is open.
    pub(super) fn campaign_bytes(&mut self) -> Bytes {
        self.idle();
        let campaign = self.read_app(|app| app.campaigns.active_campaign());
        campaign.map_or_else(Bytes::new, |campaign| read(&campaign.path))
    }
}
