//! The history as the DM looks through it: one row for each file or draft, with its versions.
use crate::{
    Splat, hermetic, lookup::ContentIndex, matching, persistence::Campaign, ui_state::Store,
};
use gpui::SharedString;
use splat_campaign::{
    file_batch::{Change, FileAct},
    history::{History, Id, Version},
};
use splat_content::{
    content::{claimed_id, is_note_file},
    file_fault::FileFault,
    recovery::key,
};
use std::{
    collections::HashMap,
    io::ErrorKind,
    ops::Range,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// More text than this stops the window while it finds the changed lines.
const SHOWN: usize = 1 << 20;

/// The line to show, and the place of the word in it.
type Found = (Option<String>, Range<usize>);

/// What a file belongs to. The id of a note is unique only there: a copied campaign has the same
/// ids.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Owner {
    Campaign(Uuid),
    Package(Uuid),
    /// The file's folder, which no campaign or package in the list has.
    Folder(PathBuf),
}

/// The folder of each campaign and package, and the open campaign's own folder for sessions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Owners(Vec<(PathBuf, Owner)>);

impl Owners {
    /// As Splat knows them. An act asks `with` for the folders on the disk.
    pub fn now(app: &Splat) -> Self {
        Self::with(app, app.lookup.index().as_deref())
    }

    pub fn with(app: &Splat, index: Option<&ContentIndex>) -> Self {
        let campaigns = app.campaigns.all().iter();
        let campaigns = campaigns.map(|own| (own.path.clone(), Owner::Campaign(own.id)));
        let packages = app.campaigns.modules().iter();
        let packages = packages.map(|own| (own.path.clone(), Owner::Package(own.id)));
        let sessions = index.and_then(|index| index.timeline_folder.clone());
        let sessions = sessions.zip(app.campaigns.active_id().map(Owner::Campaign));
        Self(campaigns.chain(packages).chain(sessions).collect())
    }

    /// The campaign or package that has the file, and its folder.
    pub fn near(&self, file: &Path) -> Option<&(PathBuf, Owner)> {
        let roots = self.0.iter().filter(|(root, _)| file.starts_with(root));
        roots.max_by_key(|(root, _)| root.components().count())
    }

    fn of(&self, file: &Path) -> Owner {
        self.near(file).map_or_else(
            || Owner::Folder(file.parent().unwrap_or(file).to_owned()),
            |(_, owner)| owner.clone(),
        )
    }

    /// Whether `version` can be an earlier version of `file` when both have one note's id. A folder
    /// that is gone is a campaign that the DM moved.
    pub fn one_note(&self, file: &Path, version: &Path) -> bool {
        let owner = self.of(version);
        owner == self.of(file) || matches!(owner, Owner::Folder(folder) if !folder.is_dir())
    }
}

/// A file, or one draft in a file of drafts.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    pub key: SharedString,
    pub path: PathBuf,
    pub draft: String,
    /// The newest one comes first. There is always one.
    pub versions: Vec<Version>,
}

/// One place for each note, file or draft, in the order of its newest version. A note has one id
/// in its campaign, through each of its file names. Its versions from before it had an id join it by
/// their path.
pub(crate) fn places(found: Vec<Version>, owners: &Owners) -> Vec<Place> {
    let mut places: Vec<Place> = Vec::new();
    let (mut by_note, mut by_path) = (HashMap::new(), HashMap::new());
    for version in found {
        let path = (version.path.clone(), version.draft.clone());
        let note = version.note.map(|note| (note, owners.of(&version.path)));
        let known = match &note {
            Some(note) => by_note.get(note),
            None => by_path.get(&path),
        };
        let at = known.copied().unwrap_or(places.len());
        by_path.entry(path).or_insert(at);
        if at == places.len() {
            places.push(Place {
                key: match &note {
                    Some(note) => format!("{note:?}").into(),
                    None => format!("{}\n{}", version.path.display(), version.draft).into(),
                },
                path: version.path.clone(),
                draft: version.draft.clone(),
                versions: Vec::new(),
            });
        }
        if let Some(note) = note {
            by_note.insert(note, at);
        }
        places[at].versions.push(version);
    }
    places
}

/// A plain file can have the path that a note had before. The versions of that note stay with it
/// while `holder` finds its file.
pub(crate) fn drop_moved(
    found: &mut Vec<Version>,
    file: &Path,
    holder: impl Fn(Uuid) -> Option<PathBuf>,
) {
    let text = std::fs::read_to_string(file);
    if !text.is_ok_and(|text| claimed_id(&text).is_none()) {
        return;
    }
    let mut moved = HashMap::new();
    found.retain(|version| {
        let moved = version
            .note
            .map(|note| *moved.entry(note).or_insert_with(|| holder(note).is_some()));
        moved != Some(true)
    });
}

impl Place {
    pub fn name(&self) -> String {
        self.name_at(&self.path)
    }

    pub fn name_at(&self, file: &Path) -> String {
        if self.draft.is_empty() {
            return name_of(file);
        }
        let words = key::words(&self.draft);
        let (first, rest) = words.split_at(words.ceil_char_boundary(1));
        format!("{}{rest} draft", first.to_uppercase())
    }

    /// Where its file is: the path in its campaign, the campaign of a draft, or the whole path.
    pub fn home(&self, file: &Path, campaigns: &[Campaign]) -> String {
        if !self.draft.is_empty() {
            let Some(id) = Store::draft_owner(file) else {
                return "Settings and Library".to_owned();
            };
            let campaign = campaigns.iter().find(|campaign| campaign.id == id);
            return campaign
                .map_or("A campaign that is not in the list", |campaign| {
                    &campaign.name
                })
                .to_owned();
        }
        let holds = campaigns.iter().filter(|own| file.starts_with(&own.path));
        match holds.max_by_key(|own| own.path.components().count()) {
            Some(campaign) => {
                let path = file.strip_prefix(&campaign.path).unwrap_or(file);
                format!("{}/{}", campaign.name, path.display())
            }
            None => file.display().to_string(),
        }
    }
}

/// A note has the name that the DM gave it. Another file keeps its ending.
pub(crate) fn name_of(file: &Path) -> String {
    let name = match is_note_file(file) {
        true => file.file_stem(),
        false => file.file_name(),
    };
    name.unwrap_or_default().to_string_lossy().into_owned()
}

/// What a search finds in a path and in the lines that went: each of its words, and the line with
/// the first of them.
pub(crate) fn find(terms: &[String], path: &str, lost: &str) -> Option<Found> {
    let hit = |text: &str, term: &String| {
        let hits = matching::find_ignoring_case(text, 0..text.len(), term);
        hits.into_iter().next()
    };
    let mut line = None;
    for term in terms {
        let found = lost.lines().find_map(|line| Some((line, hit(line, term)?)));
        if found.is_none() && hit(path, term).is_none() {
            return None;
        }
        line = line.or(found);
    }
    let (line, mark) = line.unzip();
    Some((line.map(str::to_owned), mark.unwrap_or_default()))
}

/// `today 14:02`, `yesterday 14:02` or `28 Dec 14:02`.
pub(crate) fn when(at: i64) -> String {
    const DAY: i64 = 86_400_000;
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let [day, time] = hermetic::local_time(at);
    let now = hermetic::now_ms();
    let is = |ago: i64| hermetic::local_time(now - ago * DAY)[0] == day;
    let day = match () {
        () if is(0) => "today".to_owned(),
        () if is(1) => "yesterday".to_owned(),
        () => {
            let mut parts = day.split('-').skip(1).map(|part| part.parse().unwrap_or(1));
            let month: usize = parts.next().unwrap_or(1);
            format!("{} {}", parts.next().unwrap_or(1), MONTHS[(month - 1) % 12])
        }
    };
    format!("{day} {time}")
}

/// What the file holds while the DM reads an earlier version of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Now {
    /// A draft has no file of its own.
    Draft,
    Gone,
    /// The note's file now, which can have another name.
    Words(PathBuf, SharedString),
    /// The reader says why it compares nothing.
    Alone(String),
}

/// A version as the reader shows it.
#[derive(Debug)]
pub(crate) struct Read {
    pub version: Id,
    pub words: Words,
    pub now: Now,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Words {
    Text(SharedString),
    NoText,
    TooMany(SharedString),
    Unread(String),
}

/// `elsewhere` is the file that has the id of this note now.
pub(crate) fn read(history: &History, version: &Version, elsewhere: Option<&Path>) -> Read {
    let words = match history.bytes(version.id) {
        Err(fault) => Words::Unread(fault.message()),
        Ok(bytes) => match version.words(&bytes) {
            None => Words::NoText,
            Some(words) if words.len() > SHOWN => Words::TooMany(words.into()),
            Some(words) => Words::Text(words.into()),
        },
    };
    let now = match version.draft.is_empty() {
        false => Now::Draft,
        true => file_now(version, elsewhere),
    };
    Read {
        version: version.id,
        words,
        now,
    }
}

fn file_now(version: &Version, elsewhere: Option<&Path>) -> Now {
    let mut now = Now::Gone;
    // Another file can have the old name of a note, and the new one since Splat looked.
    let elsewhere = elsewhere.map(|path| (path, true));
    let places = [elsewhere, Some((&*version.path, false))];
    for (path, renamed) in places.into_iter().flatten() {
        now = match std::fs::read(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => Now::Alone(FileFault::read(path, &error).message()),
            Ok(bytes) => {
                let text = std::str::from_utf8(&bytes).ok();
                let note = text.and_then(claimed_id);
                if renamed && note != version.note {
                    continue;
                }
                if version.note.is_some() && note.is_some() && note != version.note {
                    now = Now::Alone("Another note has this file name now.".to_owned());
                    continue;
                }
                let words = version.words(&bytes);
                return words.map_or_else(
                    || Now::Alone("The file has no text now.".to_owned()),
                    |words| Now::Words(path.to_owned(), words.into()),
                );
            }
        };
    }
    now
}

/// The id in the words of this version. A note can have another one since then.
pub(crate) fn note_in(history: &History, version: &Version) -> Result<Option<Uuid>, String> {
    let bytes = history.bytes(version.id).map_err(|fault| fault.message())?;
    let text = is_note_file(&version.path).then(|| std::str::from_utf8(&bytes).ok());
    Ok(text.flatten().and_then(claimed_id))
}

/// A file that is gone comes back with the exact bytes of this version. It never takes the place of
/// another file.
pub(crate) fn put_back(history: &History, version: &Version) -> Result<FileAct, String> {
    let bytes = history.bytes(version.id).map_err(|fault| fault.message())?;
    FileAct::write(vec![Change {
        path: version.path.clone(),
        before: None,
        after: Some(bytes),
    }])
}

#[cfg(test)]
mod tests {
    use super::*;
    use hermetic::{FIXED_NOW, with_now};
    use splat_campaign::{file_batch::outside, history::Why};

    fn version(path: &str, draft: &str, note: Option<u128>) -> Version {
        Version {
            id: Id {
                row: 1,
                print: [0; 32],
            },
            at: 0,
            path: path.into(),
            draft: draft.into(),
            note: note.map(Uuid::from_u128),
            why: Why::Replaced,
            size: 0,
            line: String::new(),
            mark: 0..0,
        }
    }

    #[test]
    fn each_note_and_each_draft_has_one_row() {
        let owners = Owners(vec![
            ("/c".into(), Owner::Campaign(Uuid::from_u128(8))),
            ("/c/Package".into(), Owner::Package(Uuid::from_u128(9))),
            ("/copy".into(), Owner::Campaign(Uuid::from_u128(7))),
        ]);
        let found = [
            ("/c/Tavern.md", "", Some(1)),
            ("/d/drafts.json", "world-text", None),
            ("/c/Inn.md", "", Some(2)),
            // The same note as the first one, before its new name.
            ("/c/Inn.md", "", Some(1)),
            ("/d/drafts.json", "world-npc", None),
            // The newest note of that name had no id then.
            ("/c/Inn.md", "", None),
            ("/c/Map.canvas", "", None),
            // A copy of the campaign, a package and two other folders can have the same ids.
            ("/copy/Tavern.md", "", Some(1)),
            ("/c/Package/Hall.md", "", Some(1)),
            ("/e/Yard.md", "", Some(1)),
            ("/f/Yard.md", "", Some(1)),
            ("/copy/Old tavern.md", "", Some(1)),
        ];
        let found = found.map(|(path, draft, note)| version(path, draft, note));
        let places = places(found.to_vec(), &owners);
        let rows: Vec<_> = places
            .iter()
            .map(|p| (p.name(), p.versions.len()))
            .collect();
        let rows: Vec<_> = rows.iter().map(|(name, n)| (name.as_str(), *n)).collect();
        assert_eq!(
            rows,
            [
                ("Tavern", 2),
                ("World text draft", 1),
                ("Inn", 2),
                ("World NPC draft", 1),
                ("Map.canvas", 1),
                ("Tavern", 2),
                ("Hall", 1),
                ("Yard", 1),
                ("Yard", 1),
            ]
        );
        let keys: std::collections::HashSet<_> = places.iter().map(|p| &p.key).collect();
        assert_eq!(keys.len(), places.len());
    }

    #[test]
    fn a_search_finds_its_words_in_the_path_and_in_the_lines_that_went() {
        let lost = "\nThe door is red.\nAryn sleeps.\n";
        let found = |words: &str| {
            let terms: Vec<_> = words.split_whitespace().map(str::to_owned).collect();
            find(&terms, "/c/Inn.md", lost)
        };
        let line = |line: &str, mark| Some((Some(line.to_owned()), mark));
        assert_eq!(found("ARYN"), line("Aryn sleeps.", 0..4));
        assert_eq!(found("inn red"), line("The door is red.", 12..15));
        assert_eq!(found("Inn"), Some((None, 0..0)));
        assert_eq!(found("aryn blue"), None);
    }

    #[test]
    fn a_version_finds_the_file_of_its_note() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| dir.path().join(name);
        let (inn, tavern) = (file("Inn.md"), file("Tavern.md"));
        let text = |id: u128| {
            let id = Uuid::from_u128(id);
            format!("---\nsplat_id: {id}\n---\n\nWords.\n")
        };
        let of = version(inn.to_str().unwrap(), "", Some(1));
        assert_eq!(file_now(&of, None), Now::Gone);
        outside::write(&tavern, text(1)).unwrap();
        let renamed = Now::Words(tavern.clone(), text(1).into());
        assert_eq!(file_now(&of, Some(&tavern)), renamed, "another name");
        outside::write(&inn, "A new inn.\n").unwrap();
        assert_eq!(file_now(&of, Some(&tavern)), renamed, "a plain note there");
        outside::write(&inn, text(2)).unwrap();
        assert_eq!(file_now(&of, Some(&tavern)), renamed, "its name is taken");
        let taken = Now::Alone("Another note has this file name now.".to_owned());
        assert_eq!(file_now(&of, None), taken);
        outside::write(&inn, text(1)).unwrap();
        let here = Now::Words(inn.clone(), text(1).into());
        assert_eq!(file_now(&of, None), here);
    }

    /// Each pair of files that Splat can find: one where the index saw the note, one at the path of
    /// the version.
    #[test]
    fn a_version_stands_beside_its_own_note_or_says_why_not() {
        let id = Uuid::from_u128;
        let note = |id: Uuid| format!("---\nsplat_id: {id}\n---\n\nWords.\n");
        let held = [
            None,
            Some("Plain.\n".to_owned()),
            Some(note(id(1))),
            Some(note(id(2))),
        ];
        let taken = || Now::Alone("Another note has this file name now.".to_owned());
        for of in [None, Some(1)] {
            for there in &held {
                for here in &held {
                    let dir = tempfile::tempdir().unwrap();
                    let (inn, tavern) = (dir.path().join("Inn.md"), dir.path().join("Tavern.md"));
                    for (path, words) in [(&tavern, there), (&inn, here)] {
                        if let Some(words) = words {
                            outside::write(path, words).unwrap();
                        }
                    }
                    let own = |words: &&String| words.contains(&id(1).to_string());
                    let plain = |words: &&String| words.starts_with("Plain");
                    let shown = |path: &PathBuf, words: &String| {
                        Now::Words(path.clone(), words.clone().into())
                    };
                    let expected = match (of, there, here) {
                        (Some(_), Some(words), _) if own(&words) => shown(&tavern, words),
                        (Some(_), _, Some(words)) if !own(&words) && !plain(&words) => taken(),
                        (_, _, Some(words)) => shown(&inn, words),
                        (_, _, None) => Now::Gone,
                    };
                    let of = version(inn.to_str().unwrap(), "", of);
                    // Only a version with an id can have a file in another place.
                    let elsewhere = of.note.is_some().then_some(&*tavern);
                    assert_eq!(file_now(&of, elsewhere), expected, "{there:?} and {here:?}");
                }
            }
        }
    }

    #[test]
    fn a_time_names_its_day() {
        let at = |hours: i64| when((FIXED_NOW as i64 - hours * 3600) * 1000);
        with_now(FIXED_NOW, || {
            let words = [0, 24, 48].map(at);
            assert_eq!(words, ["today 03:00", "yesterday 03:00", "30 Dec 03:00"]);
        });
    }
}
