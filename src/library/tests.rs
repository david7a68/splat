//! What the Library does to the files and the words of the DM.
#![allow(
    clippy::disallowed_methods,
    reason = "a test writes its fixtures and outside changes in a temporary folder"
)]
use super::facts::Fact;
use super::*;
use crate::content_workspace::{CampaignDocument, Catalogue, CopySource, note_id, patch_fields};
use splat::content::creature_filter::{Facet, Filter};
use splat_campaign::file_batch::outside;
use splat_content::recovery::Drafts;
use splat_content_ui::copy_dialog::{CopyDialog, destinations};
use splat_content_ui::persistence::Campaign;
use splat_content_ui::test_support::searches;
use splat_content_ui::world::texts::DraftUse;
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;

const NOT_TEXT: &[u8] = b"\xff\xfe\0broken";
const BROKEN: &str = "---\nsplat_id: [\n---\n";

fn broken_campaign_id(valid: &str) -> String {
    valid.replace(&note_id(valid).unwrap().to_string(), "wrong")
}

/// A package of rules and an open campaign, with the Library over them.
struct Bench {
    library: Library,
    campaigns: Campaigns,
    ctx: StateContext,
    module: Module,
    campaign: Campaign,
    dir: tempfile::TempDir,
}

impl Desk for Bench {
    fn library(&mut self) -> (&mut Library, &mut Campaigns) {
        (&mut self.library, &mut self.campaigns)
    }

    fn library_is_open(&self) -> bool {
        true
    }
}

fn rule(name: &str) -> String {
    note_text(name, "rule", None)
}

impl Bench {
    fn new(names: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let module = create_module(&dir.path().join("package"), "Test", "test").unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Marches", dir.path().join("campaign"));
        fs::create_dir(&campaign.path).unwrap();
        CampaignDocument::save_metadata(&campaign, None).unwrap();
        let mut campaigns = Campaigns::at(dir.path().join("settings.json"));
        campaigns.open_for_test(&campaign);
        campaigns.register_module(module.clone()).unwrap();
        let mut bench = Self {
            library: Library::default(),
            campaigns,
            ctx: StateContext::new(),
            module,
            campaign,
            dir,
        };
        for name in names {
            bench.write(&format!("{name}.md"), rule(name));
        }
        bench.frame();
        bench
    }

    /// Draw until nothing waits.
    fn frame(&mut self) {
        for _ in 0..4 {
            self.library.begin(&self.ctx, &mut self.campaigns, None);
            self.library.wait_for_load();
        }
        self.library.begin(&self.ctx, &mut self.campaigns, None);
    }

    /// The folder watcher saw a change in the package.
    fn watch(&mut self) {
        self.library.refresh_destination(&self.module.path);
        self.frame();
    }

    /// Hold the latest list until the DM has acted on the one on screen.
    fn during_load(&mut self, before_reply: impl FnOnce(&mut Self)) {
        let ready = self.ctx.hold_next_answer();
        self.library.begin(&self.ctx, &mut self.campaigns, None);
        assert!(self.library.loading());
        before_reply(self);
        assert!(ready());
        self.frame();
    }

    fn visible_row(&self, path: &str) -> usize {
        let at = self.at(path);
        assert!(self.library.found().unwrap().row_of(at).is_some(), "{path}");
        assert_eq!(self.library.page_locked(), None);
        at
    }

    fn file(&self, path: &str) -> PathBuf {
        self.module.path.join(path)
    }

    fn write(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let file = self.file(path);
        outside::create(file, bytes).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.file(path)).unwrap()
    }

    /// Every file of the package and of the campaign.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut folders = vec![self.dir.path().to_owned()];
        let mut files = BTreeMap::new();
        while let Some(folder) = folders.pop() {
            for item in fs::read_dir(folder).unwrap() {
                let path = item.unwrap().path();
                match path.is_dir() {
                    true => folders.push(path),
                    false => drop(files.insert(path.clone(), fs::read(path).unwrap())),
                }
            }
        }
        files.retain(|path, _| path.extension().is_some_and(|end| end == "md"));
        files
    }

    /// Sync another campaign into one target folder after the Library prepared the action.
    fn refuses_after_sync(&mut self, path: &str, act: impl FnOnce(&mut Self)) {
        let game = self.campaign.path.join(path).with_file_name("Game.md");
        fs::write(&game, note_text("Other", "campaign", Some("other"))).unwrap();
        let before = self.files();
        act(self);
        assert!(self.files() == before, "{path} must stop the whole change");
        let why = self.refusal().unwrap_or_default();
        assert!(why.contains(path), "{path} was not named in {why}");
        fs::remove_file(game).unwrap();
    }

    fn sync_campaign_into_package(&self, path: impl AsRef<Path>) -> PathBuf {
        let game = self.module.path.join(path);
        outside::create(&game, note_text("Other", "campaign", Some("other"))).unwrap();
        game
    }

    /// A saved roster arrived after the page loaded. No watcher or refresh first.
    fn roster_holds(&mut self, label: &str, creature: Uuid) {
        let path = self.campaign.path.join("Deep Ford.md");
        let roster = format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter\nsplat_name: Deep Ford\n---\n\n## Roster\n\n\
             | Side | Count | Creature | Name | Changes | Note |\n\
             | --- | --- | --- | --- | --- | --- |\n\
             | enemies | 1 | [[Wolf]] %% splat id={creature} %% | | | |\n",
            Uuid::new_v4()
        );
        outside::create(&path, roster).unwrap();
        let before = self.files();
        let modules = self.campaigns.modules().to_owned();
        let why = self.undo(label);
        assert!(
            why.as_deref()
                .is_some_and(|why| why.contains("Deep Ford.md")),
            "{label}: {why:?}"
        );
        assert_eq!(self.files(), before);
        assert_eq!(self.campaigns.modules(), modules);
        fs::remove_file(path).unwrap();
    }

    fn undo_package_after_sync(&mut self, label: &str, path: &str) {
        let game = self.sync_campaign_into_package(Path::new(path).with_file_name("Game.md"));
        let before = self.files();
        let why = self.undo(label);
        assert!(self.files() == before, "{label} changed the other campaign");
        assert!(why.is_some_and(|reason| reason.contains(path)));
        fs::remove_file(game).unwrap();
        self.campaigns.unregister_module(&self.module).unwrap();
        self.frame();
        let before = self.files();
        let why = self.undo(label);
        assert!(self.files() == before, "{label} changed a removed package");
        assert!(
            why.is_some_and(|reason| reason.contains(path)),
            "{label} must name {path}"
        );
        self.campaigns.register_module(self.module.clone()).unwrap();
        self.frame();
        assert_eq!(self.undo(label), None);
    }

    /// The words and receipts still match. Only the file's permissions have changed.
    fn refuses_protected_undo(&mut self, label: &str, path: &str) {
        self.frame();
        let file = self.file(path);
        let before = self.files();
        let choice =
            splat_campaign::changes::Receipt::watch(&self.campaign.path.join("Campaign.md"));
        let writable = fs::metadata(&file).unwrap().permissions();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
        let why = self.undo(label).expect("a protected file stops Undo");
        let name = file.file_name().unwrap().to_str().unwrap();
        assert!(why.contains(name) && why.contains("read only"), "{why}");
        assert_eq!(self.files(), before, "{label} changed a file");
        assert!(
            !choice.ended(),
            "Undo must not rewrite the choice and then roll it back"
        );
        assert!(fs::metadata(&file).unwrap().permissions().readonly());
        fs::set_permissions(file, writable).unwrap();
    }

    /// Read enough unrelated packages to drop a folder the form did not keep.
    fn read_other_packages(&self) {
        for i in 0..64 {
            let path = self.dir.path().join(format!("Other package {i}"));
            fs::create_dir_all(&path).unwrap();
            content::read_folder(&path).unwrap();
        }
    }

    fn refuses_mixed_copy(
        &mut self,
        copy: &Path,
        manifest: &str,
        action: &str,
        act: impl Fn(&mut Self) -> Option<String>,
    ) {
        let game = copy.join(manifest);
        let original = fs::read(&game).ok();
        let modules = self.campaigns.modules().to_owned();
        let mut refusals = Vec::new();
        let valid = note_text("Other", "campaign", Some("other"));
        let bad_id = broken_campaign_id(&valid);
        for text in [bad_id.as_str(), valid.as_str(), "", BROKEN] {
            fs::write(&game, text).unwrap();
            if text.is_empty() && self.library.package.copy.is_some() {
                self.read_other_packages();
            }
            let before = self.files();
            let why = act(self);
            assert!(
                self.files() == before,
                "{action} changed the copy or campaign with {manifest} holding {text:?} after {refusals:?}"
            );
            assert_eq!(self.campaigns.modules(), modules);
            refusals.push(why.expect(action));
        }
        for why in refusals {
            assert!(
                why.contains(manifest) && !why.contains("Choose the folder"),
                "{action} said {why}"
            );
        }
        match original {
            Some(text) => fs::write(game, text).unwrap(),
            None => fs::remove_file(game).unwrap(),
        }
    }

    fn at(&self, path: &str) -> usize {
        let notes = &self.library.loaded.as_ref().unwrap().notes;
        let at = notes.iter().position(|note| note.path == path);
        at.unwrap_or_else(|| panic!("{path} is not in the Library"))
    }

    fn open(&mut self, path: &str) {
        let at = self.at(path);
        self.library.press(at);
        assert_eq!(self.library.selected(), Some(at));
    }

    /// Change a name in the Markdown of an entry, and save.
    fn rename(&mut self, path: &str, old: &str, new: &str) {
        self.open(path);
        self.library.set_source(true);
        let renamed = self.library.draft_text().replace(old, new);
        self.library.edit_draft(&renamed);
        self.library.save();
    }

    /// Type words at the end of an entry.
    fn draft(&mut self, path: &str, words: &str) -> String {
        self.open(path);
        self.library.set_source(true);
        let draft = format!("{}\n{words}\n", self.library.draft_text());
        self.library.edit_draft(&draft);
        draft
    }

    fn source(&self, path: &str) -> CopySource {
        let text = self.read(path);
        CopySource {
            entry: Entry::parse(path, &text).unwrap(),
            text,
            root: Some(self.module.path.clone()),
            campaign: None,
        }
    }

    /// Copy the entry into the open campaign, as the dialog does.
    fn copy(&mut self, source: CopySource, name: &str) {
        self.copy_to(source, name, (true, self.campaign.id));
    }

    fn prepare_copy(&self, dialog: &mut CopyDialog) {
        let places = destinations(&self.campaigns);
        while dialog
            .prepare(&places, &self.campaigns, &self.ctx)
            .is_some()
        {
            std::thread::yield_now();
        }
    }

    fn copy_to(&mut self, source: CopySource, name: &str, destination: (bool, Uuid)) {
        let mut dialog = CopyDialog::new(source, &self.campaigns, &self.ctx);
        name.clone_into(&mut dialog.name);
        dialog.destination = Some(destination);
        self.prepare_copy(&mut dialog);
        let copied = dialog.create(&self.campaigns).expect("the copy");
        let root = copied.root.clone();
        let campaign = self.campaigns.active_id();
        self.library.copy_made(copied, campaign);
        self.library.refresh_destination(&root);
    }

    fn choose(&mut self) {
        let at = self.library.selected().unwrap();
        self.library.choose(at, &self.campaigns);
    }

    fn undos(&self) -> Vec<&str> {
        let acts = self.library.acts.newest_first();
        acts.filter_map(|act| act.undo.as_deref()).collect()
    }

    /// Press an Undo. The answer is why it did nothing.
    fn undo(&mut self, label: &str) -> Option<String> {
        let undos = format!("{:?}", self.undos());
        let mut acts = self.library.acts.newest_first();
        let act = acts.find(|act| act.undo.as_deref() == Some(label));
        let id = act.unwrap_or_else(|| panic!("no {label} in {undos}")).id;
        drop(acts);
        let refused = design::acts::undo(self as &mut World, |desk| &mut desk.library().0.acts, id);
        self.frame();
        refused
    }

    /// Use the same ordered step as the keyboard, including a retry after a refusal.
    fn history(&mut self, redo: bool) -> Option<String> {
        let acts = &mut self.library.acts;
        let step = acts
            .next(redo)
            .or_else(|| if redo { acts.refused_redo() } else { None });
        let Some(step) = step else {
            return Some("No history step in this direction.".into());
        };
        let id = step.id;
        let refused = design::acts::undo(self as &mut World, |desk| &mut desk.library().0.acts, id);
        self.frame();
        refused
    }

    fn press_offer(&mut self) {
        let mut acts = self.library.acts.newest_first();
        let act = acts.find(|act| !act.offers.is_empty()).unwrap();
        let press = act.offers[0].1.clone();
        drop(acts);
        press(self);
    }

    fn refusal(&self) -> Option<&str> {
        let act = self.library.acts.newest_first().next()?;
        Acts::is_refusal(act).then_some(act.words.as_str())
    }

    fn disk(&self) -> &'static str {
        match self.library.disk {
            None => "none",
            Some(DiskChange::Looking(_)) => "looking",
            Some(DiskChange::Missing) => "missing",
            Some(DiskChange::Unreadable(_)) => "unreadable",
            Some(DiskChange::Changed(_)) => "changed",
            Some(DiskChange::Moved { .. }) => "moved",
        }
    }
}

type Outside = fn(&Bench);

/// Each thing that a sync tool or an editor can do to the file under a draft.
const OUTSIDE: &[(&str, Outside, &str)] = &[
    (
        "edited",
        |b| b.write("Wolf.md", b.read("Wolf.md") + "Outside.\n"),
        "changed",
    ),
    ("emptied", |b| b.write("Wolf.md", ""), "changed"),
    ("not text", |b| b.write("Wolf.md", NOT_TEXT), "unreadable"),
    (
        "deleted",
        |b| fs::remove_file(b.file("Wolf.md")).unwrap(),
        "missing",
    ),
    (
        "moved and edited",
        |b| {
            b.write("Den/Grey.md", b.read("Wolf.md") + "Outside.\n");
            fs::remove_file(b.file("Wolf.md")).unwrap();
        },
        "moved",
    ),
];

#[test]
fn a_file_that_changed_under_a_draft_keeps_both_versions_until_the_dm_chooses() {
    for &(name, outside, disk) in OUTSIDE {
        for (by_save, keep) in [(true, true), (true, false), (false, true), (false, false)] {
            let case = format!("{name}, by save {by_save}, keep {keep}");
            let mut bench = Bench::new(&["Wolf"]);
            let draft = bench.draft("Wolf.md", "My words.");
            outside(&bench);
            let files = bench.files();
            match by_save {
                true => bench.library.save(),
                false => bench.watch(),
            }
            bench.frame();
            assert_eq!(bench.disk(), disk, "{case}");
            assert_eq!(bench.library.draft_text(), draft, "{case}");
            bench.library.save();
            assert_eq!(bench.files(), files, "{case}: Save waits for the choice");

            if keep {
                bench.library.keep_draft();
                let path = match disk {
                    "moved" => "Den/Grey.md",
                    _ => "Wolf.md",
                };
                if disk == "unreadable" {
                    assert_eq!((bench.disk(), bench.files()), (disk, files), "{case}");
                    continue;
                }
                bench.frame();
                assert_eq!(bench.read(path), draft, "{case}");
                assert_eq!(bench.file("Wolf.md").exists(), path == "Wolf.md", "{case}");
                assert_eq!(bench.disk(), "none", "{case}");
                assert!(!bench.library.dirty(), "{case}");
                continue;
            }
            bench.library.lose_draft();
            bench.frame();
            assert_eq!(bench.files(), files, "{case}");
            assert!(!bench.library.dirty(), "{case}");
            let undo = match disk {
                "missing" => "Undo close Wolf",
                _ => "Undo discard of Wolf",
            };
            assert_eq!(bench.undo(undo), None, "{case}");
            assert_eq!(bench.library.draft_text(), draft, "{case}");
            assert_eq!(bench.files(), files, "{case}: Undo writes nothing");
        }
    }
}

#[test]
fn a_draft_follows_its_file_to_one_place_only() {
    let mut bench = Bench::new(&["Wolf", "Bear"]);
    let other = create_module(&bench.dir.path().join("other"), "Other", "other").unwrap();
    bench.campaigns.register_module(other.clone()).unwrap();
    bench.frame();

    let mut draft = bench.draft("Wolf.md", "One.");
    fs::rename(bench.file("Wolf.md"), bench.file("Grey.md")).unwrap();
    bench.library.save();
    assert_eq!(bench.disk(), "looking", "not on this thread");
    bench.watch();
    assert_eq!(bench.read("Grey.md"), draft, "a new place in the folder");
    draft = bench.draft("Grey.md", "Two.");
    fs::rename(bench.file("Grey.md"), other.path.join("Wolf.md")).unwrap();
    bench.library.save();
    bench.frame();
    let moved = other.path.join("Wolf.md");
    assert_eq!(fs::read_to_string(&moved).unwrap(), draft, "another folder");
    assert!(!bench.file("Wolf.md").exists() && !bench.file("Grey.md").exists());

    // If the id belonged to only this file, a move to a package still works after a restart.
    {
        let mut bench = Bench::new(&[]);
        let old = bench.campaign.path.join("Oath.md");
        fs::write(&old, rule("Oath")).unwrap();
        bench.watch();
        let draft = bench.draft("Oath.md", "A promise.");
        let mut drafts = Drafts::new(Some(bench.campaign.id));
        let new = bench.file("Shared.md");
        restart(&mut bench, &mut drafts, |_| fs::rename(&old, &new).unwrap());
        assert_eq!(
            bench.library.open_file().as_ref(),
            Some(&new),
            "one move across sources"
        );
        assert_eq!(bench.library.draft_text(), draft);
        bench.library.save();
        assert_eq!(bench.read("Shared.md"), draft);
        assert!(!old.exists());
    }

    // Two files with the id: the search has no one answer. A file that cannot be read stops
    // only itself.
    bench.frame();
    let draft = bench.draft("Wolf.md", "Three.");
    let text = fs::read_to_string(&moved).unwrap();
    fs::remove_file(&moved).unwrap();
    bench.write("Bad.md", NOT_TEXT);
    bench.write("Twin.md", &text);
    bench.write("Copy.md", &text);
    let files = bench.files();
    bench.library.save();
    bench.frame();
    assert!(bench.refusal().unwrap().contains("Several files"));
    assert_eq!(bench.files(), files);
    assert_eq!(bench.library.draft_text(), draft);
    fs::remove_file(bench.file("Copy.md")).unwrap();
    bench.library.save();
    bench.frame();
    assert_eq!(bench.read("Twin.md"), draft);

    // The file is gone, and comes back in another folder before the DM saves the draft again.
    fs::remove_file(bench.file("Bad.md")).unwrap();
    bench.watch();
    for newer in ["", "Outside.\n"] {
        let draft = bench.draft("Twin.md", "Four.");
        let text = bench.read("Twin.md") + newer;
        fs::remove_file(bench.file("Twin.md")).unwrap();
        bench.watch();
        assert_eq!(bench.disk(), "missing");
        fs::write(&moved, &text).unwrap();
        bench.library.keep_draft();
        bench.frame();
        assert!(!bench.file("Twin.md").exists(), "one file for one entry");
        if !newer.is_empty() {
            assert_eq!(bench.disk(), "moved");
            assert_eq!(fs::read_to_string(&moved).unwrap(), text);
            bench.library.keep_draft();
            bench.frame();
        }
        assert_eq!(fs::read_to_string(&moved).unwrap(), draft);
        fs::rename(&moved, bench.file("Twin.md")).unwrap();
        bench.watch();
    }

    // Both packages have the rule. The draft can follow a rename in its own
    // package, but a deletion cannot send it to the other package's copy.
    let original = bench.read("Twin.md");
    fs::write(&moved, &original).unwrap();
    bench.watch();
    let draft = bench.draft("Twin.md", "Five.");
    fs::rename(bench.file("Twin.md"), bench.file("Grey.md")).unwrap();
    bench.library.save();
    bench.frame();
    assert_eq!(bench.library.open_file(), Some(bench.file("Grey.md")));
    assert_eq!(bench.read("Grey.md"), draft);
    assert!(!bench.file("Twin.md").exists());
    let draft = bench.draft("Grey.md", "Six.");
    fs::remove_file(bench.file("Grey.md")).unwrap();
    bench.library.save();
    bench.frame();
    assert_eq!(bench.disk(), "missing");
    bench.library.keep_draft();
    bench.frame();
    assert_eq!(bench.read("Grey.md"), draft);
    assert_eq!(fs::read_to_string(&moved).unwrap(), original);

    // The sync moved the entry and restored another campaign in its old folder.
    // Even a copy with the same ID there cannot stand in for the moved file.
    let (mut bench, path, _) = stale_campaign_entry();
    let draft = bench.draft(path, "My draft.");
    let old = bench.campaign.path.join(path);
    let moved = bench.campaign.path.join("Elsewhere/Oath.md");
    let original = fs::read_to_string(&old).unwrap();
    outside::create(&moved, &original).unwrap();
    let other = format!("{original}\nOther campaign.\n");
    fs::write(&old, &other).unwrap();
    bench.library.refresh_destination(&bench.campaign.path);
    bench.frame();
    assert_eq!(bench.library.open_file().as_ref(), Some(&moved));
    assert_eq!(bench.library.failure(), None);
    assert_eq!(bench.library.draft_text(), draft);
    assert_eq!(fs::read_to_string(&moved).unwrap(), original);
    bench.library.save();
    assert_eq!(fs::read_to_string(&moved).unwrap(), draft);
    assert_eq!(fs::read_to_string(&old).unwrap(), other);

    let renamed_at_restart = || {
        let mut bench = Bench::new(&["Bear", "Wolf"]);
        let bear = bench.draft("Bear.md", "In the den.");
        let wolf = bench.draft("Wolf.md", "In the woods.");
        let mut drafts = Drafts::new(Some(bench.campaign.id));
        restart(&mut bench, &mut drafts, |b| {
            fs::rename(b.file("Wolf.md"), b.file("Grey.md")).unwrap();
        });
        assert_eq!(bench.library.open_file(), Some(bench.file("Grey.md")));
        assert_eq!(bench.library.draft_text(), wolf);
        (bench, bear, wolf, drafts)
    };
    // Both drafts stay open in turn, so no fresh list replaces the one from the restart.
    for (from, to) in [("Grey.md", "Timber.md"), ("Timber.md", "Forest.md")] {
        let (mut bench, bear, wolf, _) = renamed_at_restart();
        if from != "Grey.md" {
            fs::rename(bench.file("Grey.md"), bench.file(from)).unwrap();
            bench.watch();
            assert_eq!(bench.library.open_file(), Some(bench.file(from)));
        }
        bench.open("Bear.md");
        bench.frame();
        assert_eq!(bench.library.draft_text(), bear);
        bench.open(from);
        bench.frame();
        assert_eq!(bench.library.draft_text(), wolf);
        fs::rename(bench.file(from), bench.file(to)).unwrap();
        let mut expected = bench.files();
        bench.library.save();
        bench.frame();
        assert_eq!(bench.read(to), wolf, "move to {to} after switching drafts");
        expected.insert(bench.file(to), wolf.into_bytes());
        assert_eq!(bench.files(), expected);
        assert_eq!(bench.library.open_file(), Some(bench.file(to)));
        assert!(!bench.library.dirty());
        bench.open("Bear.md");
        assert_eq!(bench.library.draft_text(), bear);
    }

    // Type again before Library can replace the list from the restart.
    // Only a real second file at Grey can stop the draft following Timber.
    #[derive(Debug)]
    enum Case {
        Save,
        Discard,
        Reload,
        Copy,
        CopyAtRestart,
    }
    for case in [
        Case::Save,
        Case::Discard,
        Case::Reload,
        Case::Copy,
        Case::CopyAtRestart,
    ] {
        let (mut bench, bear, wolf, mut drafts) = renamed_at_restart();
        let grey = bench.file("Grey.md");
        let timber = bench.file("Timber.md");
        let forest = bench.file("Forest.md");
        fs::rename(&grey, &timber).unwrap();
        let mut text = bench.read("Timber.md");
        if matches!(case, Case::Reload) {
            text.push_str("\nOutside.\n");
            bench.write("Timber.md", &text);
        }
        bench.watch();
        match case {
            Case::Discard => bench.library.discard(),
            Case::Reload => {
                assert_eq!(bench.disk(), "moved");
                bench.library.lose_draft();
            }
            _ => {
                bench.library.save();
                text = wolf;
            }
        }
        assert_eq!(bench.read("Timber.md"), text, "saved words after {case:?}");
        assert_eq!(bench.library.draft_text(), text);
        let copy = matches!(case, Case::Copy | Case::CopyAtRestart);
        if copy {
            fs::copy(&timber, &grey).unwrap();
        }
        let more = format!("{text}\nNear the river.\n");
        let checkpoint = matches!(case, Case::CopyAtRestart);
        bench.during_load(|b| {
            b.library.edit_draft(&more);
            if checkpoint {
                b.library.recover(&mut drafts, &b.campaigns);
            }
        });
        assert_eq!(bench.library.draft_text(), more);
        if checkpoint {
            // No typing after the scan. The next start sees Grey alone.
            let mut expected = bench.files();
            expected.remove(&timber);
            restart(&mut bench, &mut drafts, |_| {
                fs::remove_file(&timber).unwrap()
            });
            assert_eq!(bench.files(), expected, "restart writes nothing");
            assert_eq!(bench.library.draft_text(), more);
        } else if copy {
            fs::remove_file(&timber).unwrap();
        } else {
            fs::rename(&timber, &forest).unwrap();
        }
        let mut expected = bench.files();
        bench.library.save();
        bench.frame();
        if copy {
            assert_eq!(bench.disk(), "missing", "Grey really was a copy");
            assert_eq!(bench.files(), expected, "Grey must keep its own words");
        } else {
            assert_eq!(bench.disk(), "none", "Timber moved again after {case:?}");
        }
        if bench.disk() == "missing" {
            bench.library.keep_draft();
            bench.frame();
        }
        let place = if copy { timber } else { forest };
        expected.insert(place.clone(), more.into_bytes());
        assert_eq!(bench.files(), expected, "one destination after {case:?}");
        assert_eq!(bench.library.open_file(), Some(place), "{case:?}");
        assert!(!bench.library.dirty());
        bench.open("Bear.md");
        assert_eq!(bench.library.draft_text(), bear);
    }
}

#[test]
fn the_other_file_of_a_double_id_is_not_the_place_of_a_deleted_one() {
    let mut bench = Bench::new(&["Wolf"]);
    let text = bench.read("Wolf.md");
    bench.write("Wolf copy.md", &text);
    bench.watch();
    let draft = bench.draft("Wolf.md", "My words.");
    fs::remove_file(bench.file("Wolf.md")).unwrap();
    bench.library.save();
    assert_eq!(bench.disk(), "missing");
    bench.library.keep_draft();
    assert_eq!(bench.read("Wolf.md"), draft);
    assert_eq!(bench.read("Wolf copy.md"), text);

    // A scan sees Wolf alone while the DM starts typing in a list with
    // two files. The open draft still remembers the copy if it returns.
    let mut bench = Bench::new(&["Wolf"]);
    bench.library.choose_scope(Scope::Package(bench.module.id));
    let wolf = bench.file("Wolf.md");
    let copy = bench.file("Copy.md");
    let original = bench.read("Wolf.md") + "\nLeave at dawn.\n";
    bench.write("Wolf.md", &original);
    fs::copy(&wolf, &copy).unwrap();
    bench.watch();
    bench.library.edit(bench.visible_row("Wolf.md"));
    fs::remove_file(&copy).unwrap();
    bench.library.refresh_destination(&bench.module.path);
    let words = original.replace("dawn", "dusk");
    bench.during_load(|b| b.library.edit_draft(&words));
    fs::copy(&wolf, &copy).unwrap();
    fs::remove_file(&wolf).unwrap();
    let files = bench.files();
    bench.library.save();
    bench.frame();
    assert_eq!(bench.read("Copy.md"), original, "the known copy returned");
    assert_eq!(bench.disk(), "missing");
    assert_eq!(bench.library.draft_text(), words);
    assert_eq!(bench.files(), files);

    // A copy disappeared before Save. A current list has seen Wolf alone
    // either at startup or in the refresh that the next edit overtook.
    for at_start in [true, false] {
        let mut bench = Bench::new(&["Wolf"]);
        let wolf = bench.file("Wolf.md");
        let copy = bench.file("Copy.md");
        let forest = bench.file("Forest.md");
        fs::copy(&wolf, &copy).unwrap();
        bench.watch();
        let draft = bench.draft("Wolf.md", "First words.");
        if at_start {
            let mut drafts = Drafts::new(Some(bench.campaign.id));
            restart(&mut bench, &mut drafts, |_| fs::remove_file(&copy).unwrap());
        } else {
            fs::remove_file(&copy).unwrap();
            bench.watch();
        }
        bench.library.save();
        assert_eq!(bench.read("Wolf.md"), draft);
        let more = format!("{draft}\nNear the river.\n");
        if at_start {
            bench.library.edit_draft(&more);
        } else {
            bench.during_load(|b| b.library.edit_draft(&more));
        }
        assert_eq!(bench.library.draft_text(), more);
        fs::rename(&wolf, &forest).unwrap();
        let mut expected = bench.files();
        bench.library.save();
        bench.frame();
        assert_eq!(bench.disk(), "none", "copy gone at startup = {at_start}");
        if bench.disk() == "missing" {
            bench.library.keep_draft();
            bench.frame();
        }
        expected.insert(forest, more.into_bytes());
        assert_eq!(
            bench.files(),
            expected,
            "one file, copy gone at startup = {at_start}"
        );
    }

    // The copy can leave the catalogue for a while. Opening the original
    // must not give this draft permission to follow the copy when it returns.
    for same_source in [true, false] {
        let mut bench = Bench::new(&["Bear", "Wolf"]);
        let original = bench.read("Wolf.md");
        let copy = if same_source {
            bench.file("Pack.md")
        } else {
            bench.campaign.path.join("Pack.md")
        };
        fs::write(&copy, &original).unwrap();
        bench.watch();
        let draft = bench.draft("Wolf.md", "Only for Wolf.");
        bench.open("Bear.md");
        let mut drafts = Drafts::new(Some(bench.campaign.id));
        restart(&mut bench, &mut drafts, |_| fs::remove_file(&copy).unwrap());
        bench.open("Wolf.md");
        assert_eq!(bench.library.draft_text(), draft);
        fs::write(&copy, &original).unwrap();
        fs::remove_file(bench.file("Wolf.md")).unwrap();
        let files = bench.files();
        bench.library.save();
        bench.frame();
        assert_eq!(bench.files(), files, "the copy came back");
        assert_eq!(bench.disk(), "missing");
    }

    // A waiting draft can outlive a move before a second copy arrives.
    let check = |in_package: bool, from: &str, seen: bool, changed: bool| {
        let mut bench = Bench::new(&["Bear"]);
        let original = rule("Oath");
        let (folder, other) = if in_package {
            (bench.module.path.clone(), &bench.campaign.path)
        } else {
            (bench.campaign.path.clone(), &bench.module.path)
        };
        outside::create(other.join("Oath.md"), &original).unwrap();
        let start = "House/Oath.md";
        let old = folder.join(start);
        let current = folder.join(from);
        let copy = folder.join("Shrine.md");
        outside::create(&old, &original).unwrap();
        bench.watch();
        let draft = bench.draft(start, "Our promise.");
        bench.open("Bear.md");
        let left = bench.library.left_drafts().next().unwrap().0.clone();
        let mut drafts = Drafts::new(Some(bench.campaign.id));
        bench.library.recover(&mut drafts, &bench.campaigns);
        let sync = |bench: &mut Bench| {
            bench.library.refresh_destination(&folder);
            bench.frame();
            assert!(!bench.library.loading());
        };
        let entry = |bench: &Bench, path| {
            let at = bench.library.file_at(left.0, path)?;
            Some(bench.library.note(at)?.entry.as_ref()?.id)
        };
        let id = note_id(&original).unwrap();
        if from != start {
            fs::rename(&old, &current).unwrap();
            sync(&mut bench);
            assert_eq!(entry(&bench, start), None);
            assert_eq!(entry(&bench, from), Some(id));
            assert_eq!(entry(&bench, "Shrine.md"), None);
        }
        let text = original + if changed { "Outside.\n" } else { "" };
        fs::write(&copy, &text).unwrap();
        if seen {
            if changed {
                restart(&mut bench, &mut drafts, |_| {});
            } else {
                sync(&mut bench);
            }
            assert_eq!(entry(&bench, from), Some(id));
            assert_eq!(entry(&bench, "Shrine.md"), Some(id));
        }
        fs::remove_file(&current).unwrap();
        sync(&mut bench);
        assert_eq!(entry(&bench, from), None);
        assert_eq!(entry(&bench, "Shrine.md"), Some(id));
        let mut expected = bench.files();
        if changed {
            restart(&mut bench, &mut drafts, |_| {});
        }
        bench.library.open_left(&left);
        bench.frame();
        assert_eq!(bench.library.draft_text(), draft);
        assert_eq!(bench.files(), expected);
        if seen {
            assert_eq!(bench.disk(), "missing", "a copy seen beside {from}");
            assert_eq!(bench.library.open_file().as_ref(), Some(&old));
            bench.library.save();
            bench.frame();
            assert_eq!(bench.files(), expected, "Save cannot take the known copy");
            bench.library.keep_draft();
            expected.insert(old, draft.into_bytes());
        } else {
            // Copy and deletion between two reads are one ordinary move.
            if changed {
                assert_eq!(bench.disk(), "moved");
                let shown = bench.library.disk.as_ref().and_then(DiskChange::text);
                assert_eq!(shown.map(Arc::as_ref), Some(text.as_str()));
                bench.library.keep_draft();
            } else {
                assert_eq!(bench.library.open_file().as_ref(), Some(&copy));
                bench.library.save();
            }
            expected.insert(copy, draft.into_bytes());
        }
        bench.frame();
        assert_eq!(bench.files(), expected);
        assert!(!bench.library.dirty());
    };
    for in_package in [false, true] {
        for from in ["Chapel.md", "House/Oath.md"] {
            for seen in [true, false] {
                check(in_package, from, seen, false);
                check(in_package, from, seen, true);
            }
        }
    }
}

#[test]
fn a_choice_for_an_older_change_does_not_touch_the_newer_one() {
    let mut bench = Bench::new(&["Wolf"]);
    let draft = bench.draft("Wolf.md", "My words.");
    bench.write("Wolf.md", bench.read("Wolf.md") + "First.\n");
    bench.library.save();
    let newer = bench.read("Wolf.md") + "Second.\n";
    bench.write("Wolf.md", &newer);
    bench.library.keep_draft();
    assert_eq!(bench.read("Wolf.md"), newer);
    assert_eq!(bench.disk(), "changed");
    assert_eq!(bench.library.draft_text(), draft);

    // The place has another entry now: the choice says so, and saves.
    bench.write("Wolf.md", rule("Bear"));
    bench.watch();
    assert!(bench.library.disk_words().unwrap().contains("“Bear”"));
    bench.library.keep_draft();
    assert_eq!((bench.disk(), bench.read("Wolf.md")), ("none", draft));
    let draft = bench.draft("Wolf.md", "More of my words.");

    fs::remove_file(bench.file("Wolf.md")).unwrap();
    bench.watch();
    assert_eq!(bench.disk(), "missing");
    bench.write("Wolf.md", &newer);
    bench.library.keep_draft();
    bench.frame();
    assert_eq!(bench.read("Wolf.md"), newer, "the file came back");
    assert_eq!(bench.library.draft_text(), draft);

    bench.write(
        "Wolf.md",
        bench.library.open_note().unwrap().text.as_bytes(),
    );
    bench.watch();
    assert_eq!(bench.disk(), "none", "the words that Splat read are back");

    // The comparison was correct when it opened. The folder changed campaign
    // while the DM was deciding. Even an exact copy cannot count as a save.
    let check = |path: &str, choose: fn(&mut Library)| {
        let (mut bench, from, game) = stale_campaign_entry();
        fs::remove_file(game).unwrap();
        let old = bench.campaign.path.join(from);
        let original = fs::read_to_string(&old).unwrap();
        let draft = bench.draft(from, "My draft.");
        let file = bench.campaign.path.join(path);
        if path != from {
            fs::remove_file(old).unwrap();
        }
        outside::create(&file, &draft).unwrap();
        bench.library.refresh_destination(&bench.campaign.path);
        if path == from {
            assert_eq!(bench.disk(), "changed");
        } else {
            bench.frame();
            assert_eq!(bench.disk(), "moved");
        }
        let game = file.with_file_name("Campaign.md");
        fs::write(game, note_text("Other", "campaign", Some("other"))).unwrap();
        let files = bench.files();
        choose(&mut bench.library);
        assert!(bench.library.dirty(), "a refused choice lost the draft");
        assert_eq!(bench.library.draft_text(), draft);
        assert_eq!(&*bench.library.open_note().unwrap().text, original);
        assert_eq!(bench.files(), files);
        assert!(bench.library.failure().unwrap().contains(path));
        assert_eq!(bench.disk(), "none");
        let mut drafts = Drafts::new(Some(bench.campaign.id));
        bench.library.recover(&mut drafts, &bench.campaigns);
        assert!(
            !drafts.is_empty(),
            "the local copy still belongs to this campaign"
        );
    };
    for choose in [Library::keep_draft, Library::lose_draft] {
        check("House/Oath.md", choose);
        check("Elsewhere/Oath.md", choose);
    }
}

#[test]
fn a_save_that_the_system_or_the_library_refuses_keeps_the_draft() {
    let mut bench = Bench::new(&["Wolf", "Bear"]);
    let (wolf, bear) = (bench.read("Wolf.md"), bench.read("Bear.md"));
    let id = |text: &str| note_id(text).unwrap().to_string();
    let refused = [
        (wolf.replace(&id(&wolf), &id(&bear)), "unchanged"),
        (
            wolf.replace(&id(&wolf), &Uuid::new_v4().to_string()),
            "unchanged",
        ),
        (wolf.replace("kind: rule", "kind: ["), "Line"),
    ];
    bench.open("Wolf.md");
    bench.library.set_source(true);
    for (draft, words) in refused {
        bench.library.edit_draft(&draft);
        bench.library.save();
        let wrong = bench.library.save_state().wrong.unwrap();
        assert!(wrong.contains(words), "{wrong}");
        assert!(!bench.library.can_save_and_close() && !bench.library.save_for_close());
        assert_eq!(bench.library.draft_text(), draft);
        assert_eq!(bench.read("Wolf.md"), wolf);
    }

    let draft = wolf.clone() + "Good.\n";
    bench.library.edit_draft(&draft);
    let (file, folder) = (bench.file("Wolf.md"), bench.module.path.clone());
    for (path, closed, open) in [(&folder, 0o555, 0o755), (&file, 0o444, 0o644)] {
        fs::set_permissions(path, fs::Permissions::from_mode(closed)).unwrap();
        bench.library.save();
        fs::set_permissions(path, fs::Permissions::from_mode(open)).unwrap();
        assert!(bench.library.save_state().failed && bench.library.failure().is_some());
        assert_eq!(bench.library.draft_text(), draft);
        assert_eq!(bench.read("Wolf.md"), wolf);
        bench.library.edit_draft(&(draft.clone() + "More."));
        assert!(
            !bench.library.save_state().failed,
            "an edit ends the reason"
        );
        bench.library.edit_draft(&draft);
    }
    bench.library.save();
    assert_eq!(bench.read("Wolf.md"), draft);

    let path = "Den/Elk.md";
    bench.write(path, rule("Elk"));
    bench.write("Hills/Ram.md", rule("Ram"));
    bench.watch();
    let draft = bench.draft(path, "My words.");
    let game = bench.sync_campaign_into_package("Den/Game.md");
    let before = bench.files();
    let walks = content::work::folders_walked();
    bench.library.save();
    assert!(bench.files() == before, "Save crossed into a campaign");
    let reads = || content::work::entry_work_done()[content::work::EntryWork::FolderNote as usize];
    let read = reads();
    bench.library.save();
    assert_eq!(reads(), read, "a retry reread unchanged notes");
    assert_eq!(content::work::folders_walked(), walks);
    assert!(bench.library.dirty());
    assert_eq!(bench.library.draft_text(), draft);
    assert!(
        bench
            .library
            .failure()
            .is_some_and(|why| why.contains(path))
    );
    let ram = bench.draft("Hills/Ram.md", "Still mine.");
    bench.library.save();
    assert_eq!(bench.read("Hills/Ram.md"), ram);
    fs::remove_file(game).unwrap();
    bench.open(path);
    bench.library.save();
    assert_eq!(bench.read(path), draft);
    assert_eq!(bench.read("Hills/Ram.md"), ram);
}

#[test]
fn a_campaign_first_seen_on_reload_still_owns_its_package_notes() {
    let mut bench = Bench::new(&[]);
    let path = "Den/Elk.md";
    let sibling = "Hills/Ram.md";
    bench.write(path, rule("Elk"));
    bench.write(sibling, rule("Ram"));
    let game = bench.sync_campaign_into_package("Den/Game.md");
    let gone = bench.sync_campaign_into_package("Hills/Home.md");
    bench.watch();
    let draft = bench.draft(path, "My words.");
    fs::write(&game, "").unwrap();
    fs::remove_file(gone).unwrap();
    let before = bench.files();
    bench.library.save();
    assert!(
        bench.files() == before,
        "Save forgot the campaign that Library loaded"
    );
    assert!(
        bench
            .library
            .failure()
            .is_some_and(|why| why.contains(path))
    );
    assert_eq!(bench.library.draft_text(), draft);
    let ram = bench.draft(sibling, "A free folder.");
    bench.library.save();
    assert_eq!(bench.read(sibling), ram);
    fs::remove_file(game).unwrap();
    bench.open(path);
    bench.library.save();
    assert_eq!(bench.read(path), draft);
    assert_eq!(bench.read(sibling), ram);
}

#[test]
fn a_failed_folder_check_keeps_the_last_known_owner() {
    let bench = Bench::new(&[]);
    let owner = Owner::Package(bench.module.clone());
    let path = "Den/Elk.md";
    let game = bench.sync_campaign_into_package("Den/Game.md");
    let blocked = || {
        owner
            .checked_file(path)
            .is_err_and(|why| why.contains(path))
    };
    assert!(blocked());
    let offline = bench.dir.path().join("Offline");
    fs::rename(&bench.module.path, &offline).unwrap();
    assert!(owner.checked_file(path).is_err());
    fs::rename(offline, &bench.module.path).unwrap();
    fs::write(&game, "").unwrap();
    assert!(blocked(), "an offline folder released Den");
    fs::remove_file(&game).unwrap();
    owner.checked_file(path).unwrap();

    // An example below a broken note's frontmatter cannot claim the folder.
    let sibling = "Hills/Ram.md";
    bench.write("Hills/Bad.md", format!("{BROKEN}\nsplat_kind: campaign\n"));
    let damaged = broken_campaign_id(&note_text("Other", "campaign", Some("other")));
    let batch = |path| owner.check_files(&[bench.file(path)]);
    for load_first in [false, true] {
        fs::write(&game, &damaged).unwrap();
        if load_first {
            content::read_folder(&bench.module.path).unwrap();
        } else {
            assert!(blocked());
        }
        fs::write(&game, "").unwrap();
        assert!(blocked(), "a damaged campaign was forgotten between reads");
        assert!(batch(path).unwrap_err().contains("Den/Game.md"));
        owner.checked_file(sibling).unwrap();
        batch(sibling).unwrap();
        fs::remove_file(&game).unwrap();
        owner.checked_file(path).unwrap();
        assert_eq!(
            local_module(&bench.module.path).unwrap().id,
            bench.module.id
        );
    }
}

#[test]
fn a_discarded_draft_goes_back_to_its_own_entry() {
    let mut bench = Bench::new(&["Ash", "Birch"]);
    let ash = bench.draft("Ash.md", "Words of Ash.");
    bench.library.discard();
    let birch = bench.draft("Birch.md", "Words of Birch.");
    let why = bench.undo("Undo discard of Ash").unwrap();
    assert!(why.contains("Save or discard"), "{why}");
    assert_eq!(bench.library.draft_text(), birch);
    bench.library.discard();
    assert_eq!(bench.undo("Undo discard of Ash"), None);
    assert_eq!(bench.library.open_name(), Some("Ash"));
    assert_eq!(bench.library.draft_text(), ash);
    assert_eq!(bench.undos(), ["Undo discard of Birch"]);

    // A save, or a change of the file, is a later act on the same entry.
    bench.library.discard();
    bench.draft("Ash.md", "Later.");
    bench.library.save();
    assert_eq!(bench.undos(), ["Undo discard of Birch"]);
    bench.open("Birch.md");
    bench.write("Birch.md", bench.read("Birch.md") + "Outside.\n");
    bench.watch();
    assert!(bench.undos().is_empty());

    // A read saw Wolf and Copy, but the list on screen still has only Wolf.
    // The DM can type directly, press a row or return from another draft.
    #[derive(Debug)]
    enum Case {
        Direct,
        Reselect,
        SwitchBack,
        DuringBear,
        Unvisited,
        Undo,
    }
    for case in [
        Case::Direct,
        Case::Reselect,
        Case::SwitchBack,
        Case::DuringBear,
        Case::Unvisited,
        Case::Undo,
    ] {
        let mut bench = Bench::new(&["Bear", "Wolf"]);
        bench.library.choose_scope(Scope::Package(bench.module.id));
        bench.frame();
        let wolf = bench.file("Wolf.md");
        let copy = bench.file("Copy.md");
        let original = if matches!(case, Case::Unvisited) {
            let text = bench.read("Wolf.md") + "\nLeave at dawn.\n";
            bench.write("Wolf.md", &text);
            bench.watch();
            assert_eq!(bench.library.open_file(), None);
            text
        } else {
            let text = bench.draft("Wolf.md", "Leave at dawn.");
            bench.library.save();
            bench.frame();
            text
        };
        let discarded = format!("{original}\nWait here.\n");
        if matches!(case, Case::DuringBear) {
            bench.library.edit_draft(&discarded);
            bench.library.discard();
            assert_eq!(bench.library.draft_text(), original);
        }
        fs::copy(&wolf, &copy).unwrap();
        let mut expected = bench.files();
        expected.remove(&wolf);
        bench.library.refresh_destination(&bench.module.path);
        let parked = matches!(case, Case::DuringBear | Case::Unvisited);
        let bear = format!("{}\nIn the den.\n", bench.read("Bear.md"));
        if parked {
            bench.during_load(|b| {
                b.library.edit(b.visible_row("Bear.md"));
                b.library.edit_draft(&bear);
            });
            assert_eq!(bench.library.draft_text(), bear);
            bench.library.edit(bench.visible_row("Wolf.md"));
        } else {
            bench.during_load(|b| b.library.edit_draft(&discarded));
            assert_eq!(bench.library.draft_text(), discarded);
            bench.library.discard();
        }
        assert_eq!(bench.library.draft_text(), original);
        let words = if matches!(case, Case::Undo) {
            fs::remove_file(&copy).unwrap();
            bench.watch();
            assert_eq!(bench.undo("Undo discard of Wolf"), None);
            fs::copy(&wolf, &copy).unwrap();
            fs::remove_file(&wolf).unwrap();
            bench.watch();
            discarded
        } else {
            let words = original.replace("dawn", "dusk");
            bench.during_load(|b| {
                let rows: &[&str] = match case {
                    Case::Reselect => &["Wolf.md"],
                    Case::SwitchBack => &["Bear.md", "Wolf.md"],
                    _ => &[],
                };
                for path in rows {
                    assert!(b.library.press(b.visible_row(path)));
                    b.library.begin(&b.ctx, &mut b.campaigns, None);
                    assert_eq!(b.library.open_file(), Some(b.file(path)));
                }
                if !rows.is_empty() {
                    b.library.edit(b.visible_row("Wolf.md"));
                }
                assert!(b.library.source && b.library.editable());
                b.library.edit_draft(&words);
                fs::remove_file(&wolf).unwrap();
                b.library.refresh_destination(&b.module.path);
            });
            words
        };
        assert_eq!(bench.library.draft_text(), words);
        bench.library.save();
        bench.frame();
        assert_eq!(
            bench.read("Copy.md"),
            original,
            "keep the only copy of Leave at dawn. {case:?}"
        );
        assert_eq!(bench.disk(), "missing", "remember the copy after {case:?}");
        assert_eq!(bench.library.draft_text(), words);
        assert_eq!(
            bench.files(),
            expected,
            "Save writes nothing after {case:?}"
        );
        if parked {
            bench.library.keep_draft();
            bench.frame();
            expected.insert(wolf, words.into_bytes());
            assert_eq!(bench.files(), expected, "recreate Wolf after {case:?}");
            bench.open("Bear.md");
            assert_eq!(bench.library.draft_text(), bear);
        }
    }

    // A copy in the campaign permits a rename inside the package. The list
    // on screen still shows Wolf alone when the draft follows it to Grey.
    #[derive(Debug)]
    enum Rename {
        Discard,
        FromBear,
        Save,
        Reload,
        KeepMoved,
        ReloadMoved,
        Reselect,
        Restart,
    }
    for case in [
        Rename::Discard,
        Rename::FromBear,
        Rename::Save,
        Rename::Reload,
        Rename::KeepMoved,
        Rename::ReloadMoved,
        Rename::Reselect,
        Rename::Restart,
    ] {
        let mut bench = Bench::new(&["Bear", "Wolf"]);
        bench.library.choose_scope(Scope::Package(bench.module.id));
        bench.frame();
        let wolf = bench.file("Wolf.md");
        let grey = bench.file("Grey.md");
        let copy = bench.campaign.path.join("Pack.md");
        let dawn = bench.draft("Wolf.md", "Leave at dawn.");
        bench.library.save();
        bench.frame();
        let first = format!("{dawn}\nWait here.\n");
        let dusk = first.replace("dawn", "dusk");
        let outside = format!("{dawn}\nStay together.\n");
        let expected = match case {
            Rename::Discard | Rename::FromBear => &dawn,
            Rename::Reload | Rename::ReloadMoved => &outside,
            Rename::KeepMoved => &dusk,
            Rename::Save | Rename::Reselect | Rename::Restart => &first,
        };
        // Make the bytes match the eventual baseline, so a wrong destination
        // would pass the writer's check and silently replace Pack.
        fs::write(&copy, expected).unwrap();
        bench.library.refresh_destination(&bench.module.path);
        if matches!(case, Rename::FromBear) {
            bench.during_load(|b| {
                b.library.edit(b.visible_row("Bear.md"));
                b.library
                    .edit_draft(&(b.read("Bear.md") + "\nIn the den.\n"));
            });
            bench.library.edit(bench.visible_row("Wolf.md"));
        } else {
            bench.during_load(|b| b.library.edit_draft(&first));
            match case {
                Rename::Discard => bench.library.discard(),
                Rename::Reload => {
                    bench.write("Wolf.md", &outside);
                    bench.library.refresh_destination(&bench.module.path);
                    assert_eq!(bench.disk(), "changed");
                    bench.library.lose_draft();
                }
                // Save lets even the old product reach the second choice.
                _ => bench.library.save(),
            }
        }
        let mut words = bench.read("Wolf.md").replace("dawn", "dusk");
        let changed = matches!(case, Rename::KeepMoved | Rename::ReloadMoved);
        bench.during_load(|b| {
            b.library.edit_draft(&words);
            fs::rename(&wolf, &grey).unwrap();
            if changed {
                b.write("Grey.md", &outside);
            }
            b.library.refresh_destination(&b.module.path);
        });
        if changed {
            assert_eq!(bench.disk(), "moved", "{case:?}");
            if matches!(case, Rename::KeepMoved) {
                bench.library.keep_draft();
            } else {
                bench.library.lose_draft();
            }
            words = format!("{expected}\nFollow the stream.\n");
            bench.during_load(|b| {
                b.library.edit_draft(&words);
                b.library.refresh_destination(&b.campaign.path);
            });
        } else if matches!(case, Rename::Reselect) {
            bench.library.edit_draft(expected);
            bench.library.edit(bench.visible_row("Bear.md"));
            bench.library.edit(bench.visible_row("Grey.md"));
            bench.library.edit_draft(&words);
        }
        assert_eq!(bench.library.open_file().as_ref(), Some(&grey), "{case:?}");
        assert_eq!(bench.read("Grey.md"), *expected, "{case:?}");
        assert!(bench.library.dirty());
        assert_eq!(bench.library.draft_text(), words);
        if matches!(case, Rename::Restart) {
            let mut drafts = Drafts::new(Some(bench.campaign.id));
            restart(&mut bench, &mut drafts, |_| fs::remove_file(&grey).unwrap());
        } else {
            fs::remove_file(&grey).unwrap();
        }
        let files = bench.files();
        bench.library.save();
        bench.frame();
        assert_eq!(
            fs::read_to_string(&copy).unwrap(),
            *expected,
            "keep the campaign copy after rename and {case:?}"
        );
        assert_eq!(bench.disk(), "missing", "Grey is gone after {case:?}");
        assert_eq!(bench.library.draft_text(), words);
        assert_eq!(bench.files(), files, "Save after rename and {case:?}");
    }

    // Undo can follow a move, but a known copy cannot become the missing file.
    for seen in [true, false] {
        let mut bench = Bench::new(&["Ash", "Birch"]);
        let original = bench
            .read("Ash.md")
            .replace("splat_name: Ash", "splat_name: Ash  # keep this");
        bench.write("Ash.md", &original);
        bench.watch();
        let draft = bench.draft("Ash.md", "Only for Ash.");
        assert!(draft.contains("Ash  # keep this"));
        bench.library.discard();
        let birch = bench.draft("Birch.md", "Only for Birch.");
        bench.library.save();
        bench.frame();
        assert_eq!(bench.read("Birch.md"), birch);
        let id = note_id(&original).unwrap();
        bench.write("Grove.md", &original);
        if seen {
            bench.watch();
            let files = bench.library.loaded.as_ref().unwrap().files_with_id(id);
            assert!(files.contains(&bench.at("Ash.md")));
            assert!(files.contains(&bench.at("Grove.md")));
        }
        fs::remove_file(bench.file("Ash.md")).unwrap();
        bench.watch();
        let files = bench.library.loaded.as_ref().unwrap().files_with_id(id);
        assert_eq!(files, [bench.at("Grove.md")]);
        let mut expected = bench.files();
        assert_eq!(bench.undo("Undo discard of Ash"), None);
        assert_eq!(bench.library.draft_text(), draft);
        assert_eq!(bench.files(), expected, "Undo writes nothing");
        if seen {
            assert_eq!(bench.disk(), "missing", "Undo remembers the copy");
            assert_eq!(bench.library.open_file(), Some(bench.file("Ash.md")));
            bench.library.save();
            bench.frame();
            assert_eq!(bench.files(), expected, "Save must leave Grove alone");
            bench.library.keep_draft();
            expected.insert(bench.file("Ash.md"), draft.into_bytes());
        } else {
            assert_eq!(bench.library.open_file(), Some(bench.file("Grove.md")));
            bench.library.save();
            expected.insert(bench.file("Grove.md"), draft.into_bytes());
        }
        bench.frame();
        assert_eq!(bench.files(), expected);
        assert!(!bench.library.dirty());
    }

    // A scan finds the moved Birch while both Ash and its copy are present.
    // The next list that the DM sees has only Grove.
    for discard in [true, false] {
        let mut bench = Bench::new(&["Ash", "Birch"]);
        let ash = bench.file("Ash.md");
        let grove = bench.file("Grove.md");
        let original = bench.read("Ash.md") + "\nLeave at dawn.\n";
        bench.write("Ash.md", &original);
        bench.watch();
        bench.open("Ash.md");
        bench.library.set_source(true);
        let words = original.replace("Leave at dawn.", "Leave at dusk.");
        bench.library.edit_draft(&words);
        if discard {
            bench.library.discard();
        }
        let birch = bench.draft("Birch.md", "Only for Birch.");
        let mut drafts = Drafts::new(Some(bench.campaign.id));
        bench.library.recover(&mut drafts, &bench.campaigns);
        fs::copy(&ash, &grove).unwrap();
        if !discard {
            bench.write("Bad.md", NOT_TEXT);
        }
        fs::rename(bench.file("Birch.md"), bench.file("Willow.md")).unwrap();
        bench.watch();
        assert_eq!(bench.library.open_file(), Some(bench.file("Willow.md")));
        assert_eq!(bench.library.draft_text(), birch);
        assert_eq!(bench.read("Grove.md"), original);
        fs::remove_file(&ash).unwrap();
        bench.library.save();
        bench.frame();
        assert_eq!(bench.read("Willow.md"), birch);
        let mut files = bench.files();
        if discard {
            assert_eq!(bench.undo("Undo discard of Ash"), None);
        } else {
            restart(&mut bench, &mut drafts, |_| {});
            let left = bench.library.left_drafts().next().unwrap().0.clone();
            bench.library.open_left(&left);
            bench.frame();
        }
        assert_eq!(bench.library.draft_text(), words);
        assert_eq!(bench.files(), files, "opening Ash writes nothing");
        assert_eq!(
            bench.disk(),
            "missing",
            "the scan saw both files, discard = {discard}"
        );
        assert_eq!(bench.library.open_file(), Some(ash.clone()));
        bench.library.save();
        bench.frame();
        assert_eq!(
            bench.read("Grove.md").lines().last(),
            Some("Leave at dawn."),
            "Save must leave the last copy of this sentence in Grove"
        );
        assert!(!ash.exists(), "only Save my draft again may recreate Ash");
        bench.library.keep_draft();
        bench.frame();
        files.insert(ash, words.into_bytes());
        assert_eq!(bench.files(), files, "restore only Ash");
    }
}

#[test]
fn a_line_that_differs_from_its_entry_is_corrected_in_one_press() {
    let mut bench = Bench::new(&["Ash", "Birch"]);
    let guard = note_text("Guard", "creature", None)
        .replace("| Hit Points |  |", "| Hit Points | 52 |")
        .replace("| Armor Class |  |", "| Armor Class | 17 |")
        .replace("| +0 (10) |", "| +0 (10) with advantage in the forest |")
        + "\n**Hit Points** 45 (6d8)\n\nArmor Class: 17\nHP 45\n";
    bench.write("Guard.md", &guard);
    let renamed = rule("Elm").replace("# Elm", "# Ash") + "\n# Ash\n";
    bench.write("Ash.md", &renamed);
    bench.library.choose_scope(Scope::All);
    bench.watch();
    let marked = |bench: &Bench| {
        let loaded = bench.library.loaded.as_ref().unwrap();
        let row = loaded.row_line(bench.at("Ash.md"), ((Scope::All, Section::All), None), None);
        row.whole().contains("First heading differs · Rule")
    };
    let shown = |library: &Library| library.acts.shown(|owner| library.shows_act(owner)).count();
    let found = |bench: &Bench, words: &str| {
        let lines = bench.library.corrections();
        assert!(lines.len() == 1 && lines[0].0 == words);
        lines[0].clone()
    };

    // From the reader, in the file.
    bench.open("Ash.md");
    assert!(marked(&bench));
    let line = found(&bench, "The first heading says Ash, but the name is Elm.");
    bench.library.correct(&line);
    bench.frame();
    assert_eq!(bench.read("Ash.md"), renamed.replacen("# Ash", "# Elm", 1));
    assert!(bench.library.corrections().is_empty() && !marked(&bench));
    assert_eq!(shown(&bench.library), 1);
    bench.open("Birch.md");
    assert_eq!(shown(&bench.library), 0, "the result shows with its entry");
    bench.refuses_protected_undo("Undo heading change", "Ash.md");
    assert_eq!(bench.undo("Undo heading change"), None);
    assert_eq!(bench.read("Ash.md"), renamed);
    bench.open("Ash.md");
    bench.write("Ash.md", renamed.clone() + "Outside.\n");
    bench.library.correct(&line);
    assert!(bench.refusal().unwrap().contains("changed on disk"));
    assert_eq!(bench.read("Ash.md"), renamed + "Outside.\n");
    // A heading with a link or a style keeps it: it has the mark, and no correction.
    for (heading, differs, corrected) in [
        ("# [Elm](../maps/oak.md)", false, None),
        ("# [[Ash]]", true, None),
        ("# ~~Ash~~ Elm", true, None),
        ("# Ash ^ash", true, None),
        ("> # Ash\n\n# Birch", true, Some("> # Ash\n\n# Elm")),
    ] {
        let text = rule("Elm").replace("# Elm", heading);
        bench.write("Ash.md", &text);
        bench.watch();
        assert_eq!(marked(&bench), differs, "{heading}");
        let lines = bench.library.corrections();
        assert_eq!(lines.len(), usize::from(corrected.is_some()), "{heading}");
        lines.iter().for_each(|line| bench.library.correct(line));
        let now = text.replace(heading, corrected.unwrap_or(heading));
        assert_eq!(bench.read("Ash.md"), now);
    }

    // From the editor, in the draft.
    bench.open("Guard.md");
    assert!(bench.library.corrections().is_empty());
    bench.library.set_source(true);
    let vital = "Hit Points line says 45; stat block says 52. The fight uses 52.";
    bench.library.correct(&found(&bench, vital));
    let corrected = guard.replace("| Hit Points | 52 |", "| Hit Points | 45 |");
    assert_eq!(bench.library.draft_text(), corrected);
    assert!(bench.library.corrections().is_empty() && bench.read("Guard.md") == guard);
    assert_eq!(bench.undo("Undo stat change in Guard"), None);
    assert_eq!(bench.library.draft_text(), guard);
    bench.library.correct(&found(&bench, vital));
    assert_eq!(bench.library.draft_text(), corrected);
    let other = bench.draft("Birch.md", "Leave this draft open.");
    assert_eq!(bench.history(false), None, "the correction waits on Guard");
    assert_eq!(bench.library.draft_text(), other);
    assert!(!bench.library.unsaved(bench.at("Guard.md")));
    assert_eq!(bench.history(true), None);
    assert_eq!(bench.library.draft_text(), other);
    bench.open("Guard.md");
    assert_eq!(bench.library.draft_text(), corrected);
    assert_eq!(bench.read("Guard.md"), guard);
    bench.open("Birch.md");
    assert_eq!(bench.library.draft_text(), other);
}

#[test]
fn a_draft_waits_while_the_dm_opens_another_entry() {
    let mut bench = Bench::new(&["Ash", "Birch"]);
    bench.open("Ash.md");
    let place = bench.library.place().unwrap();
    let draft = bench.draft("Birch.md", "My words.");
    let (ash, birch) = (bench.at("Ash.md"), bench.at("Birch.md"));
    let id = bench.library.note_file(ash).unwrap().id;
    // A link in the entry opens beside it.
    bench.library.open_link(ash);
    assert_eq!(bench.library.selected(), Some(birch));
    assert_eq!(bench.library.peek_id(), Some(id));
    bench.library.take_peek();
    let routes: [fn(&mut Bench, usize, &Place); 3] = [
        |b, _, place| assert!(b.library.open_place(place)),
        |b, at, _| assert!(b.library.press(at)),
        |b, at, _| {
            let id = b.library.note_file(at).unwrap().id;
            b.library.edit_copy(id, Some(b.campaign.id));
            b.frame();
        },
    ];
    for route in routes {
        route(&mut bench, ash, &place);
        assert_eq!(bench.library.selected(), Some(ash));
        let library = &bench.library;
        assert!(!library.dirty() && library.unsaved(birch) && !library.unsaved(ash));
        bench.open("Birch.md");
        assert_eq!(bench.library.draft_text(), draft);
        assert!(bench.library.source, "the draft comes back in the editor");
    }
}

#[test]
fn each_draft_stays_with_its_entry() {
    let mut bench = Bench::new(&["Ash", "Birch", "Cedar"]);
    let mut drafts = Drafts::new(Some(bench.campaign.id));
    let before = bench.files();
    let ash = bench.draft("Ash.md", "Of ash.");
    let birch = bench.draft("Birch.md", "Of birch.");
    bench.open("Cedar.md");
    let unsaved = |bench: &Bench| {
        let unsaved = |path| bench.library.unsaved(bench.at(path));
        ["Ash.md", "Birch.md", "Cedar.md"].map(unsaved)
    };
    assert_eq!(unsaved(&bench), [true, true, false]);
    bench.open("Ash.md");
    assert_eq!(bench.library.draft_text(), ash);

    // After a crash, the one that was open opens again.
    restart(&mut bench, &mut drafts, |_| {});
    assert_eq!(bench.library.open_name(), Some("Ash"));
    assert_eq!(bench.library.draft_text(), ash);
    assert_eq!(unsaved(&bench), [true, true, false]);
    assert_eq!(bench.files(), before);

    bench.library.save();
    assert_eq!(bench.read("Ash.md"), ash);
    bench.frame();
    bench.library.recover(&mut drafts, &bench.campaigns);
    assert_eq!(unsaved(&bench), [false, true, false]);

    // Newer words of an entry end the Undo of its older ones.
    bench.open("Birch.md");
    assert_eq!(bench.library.draft_text(), birch);
    bench.library.discard();
    let undo = "Undo discard of Birch";
    assert!(bench.undos().contains(&undo));
    let newer = bench.draft("Birch.md", "Newer words.");
    bench.open("Cedar.md");
    assert!(!bench.undos().contains(&undo));

    // A file that changed while its draft waits asks when its entry opens, and then holds the page.
    let outside = rule("Birch") + "Outside.\n";
    bench.write("Birch.md", &outside);
    bench.watch();
    for crash in [false, true] {
        if crash {
            restart(&mut bench, &mut drafts, |_| {});
        } else {
            bench.open("Birch.md");
        }
        assert_eq!(bench.library.draft_text(), newer);
        assert!(bench.library.draft_stays());
        let view = bench.library.view.clone();
        bench.library.show_campaign_entries();
        assert_eq!(bench.refusal(), Some(CHANGED_FILE_FIRST));
        assert_eq!(bench.library.view, view);
        assert_eq!(bench.library.draft_text(), newer);
        bench.library.press(bench.at("Cedar.md"));
        assert_eq!(bench.library.open_name(), Some("Birch"));
        assert_eq!(bench.read("Birch.md"), outside);
    }
    bench.library.lose_draft();
    bench.library.recover(&mut drafts, &bench.campaigns);
    assert_eq!(unsaved(&bench), [false; 3]);
    assert!(drafts.is_empty());
}

#[test]
fn an_entry_that_the_list_did_not_open_follows_one_rule() {
    fn new_cedar(b: &mut Bench) {
        b.library.open_new_entry();
        b.library.edit_new_entry(|form| {
            form.set_kind("spell");
            form.name = "Cedar".into();
        });
    }
    // A way, its act and its result. An entry with a result opens in the editor.
    type Way = (&'static str, fn(&mut Bench), Option<&'static str>);
    let ways: [Way; 4] = [
        (
            "Create entry",
            |b| {
                new_cedar(b);
                b.library.create_entry(&b.campaigns);
            },
            Some("Created “Cedar” in Marches/Spells."),
        ),
        (
            "Copy",
            |b| b.copy(b.source("Ash.md"), "Cedar"),
            Some("Copied “Cedar” to Marches/Spells."),
        ),
        (
            "Open it",
            |b| {
                new_cedar(b);
                b.library.open_taken(&b.campaigns);
                assert!(b.library.entry_draft(), "the form waits as a draft");
            },
            None,
        ),
        (
            "A link",
            |b| {
                let at = b.at("Spells/Cedar.md");
                b.library.open_link(at);
            },
            None,
        ),
    ];
    let mut third = Filter::default();
    third.toggle(Facet::SpellLevel, "3");
    let widened = "Splat changed the list to everything on this computer, to show";
    for (way, act, result) in ways {
        for state in [
            "another kind",
            "a search",
            "a filter",
            "a filter left in its kind",
            "another source",
            "a draft",
        ] {
            let case = format!("{way}, {state}");
            let mut bench = Bench::new(&[]);
            bench.write("Ash.md", note_text("Ash", "spell", None));
            bench.watch();
            let file = bench.campaign.path.join("Spells/Cedar.md");
            if result.is_none() {
                fs::create_dir(file.parent().unwrap()).unwrap();
                fs::write(&file, note_text("Cedar", "spell", None)).unwrap();
                bench.library.reload(&bench.ctx, &bench.campaigns);
                bench.frame();
            }
            let before = bench.files();
            bench.library.choose_section(Section::Items);
            match state {
                "a search" => bench.library.set_search("ash"),
                "a filter" | "a filter left in its kind" => {
                    bench.library.choose_section(Section::Spells);
                    bench.library.set_filter(third.clone());
                    if state != "a filter" {
                        bench.library.choose_section(Section::Items);
                    }
                }
                "another source" => bench.library.choose_scope(Scope::Builtin),
                "a draft" => drop(bench.draft("Ash.md", "My words.")),
                _ => {}
            }
            bench.frame();
            let (view, draft) = (
                bench.library.view.clone(),
                bench.library.draft_text().to_owned(),
            );
            act(&mut bench);
            bench.frame();
            let newest = bench.library.acts.newest_first().next();
            let newest = newest.map(|act| {
                let offers: Vec<_> = act.offers.iter().map(|(label, _)| label.clone()).collect();
                (act.words.clone(), act.undo.is_some(), offers)
            });
            let result = result.map(|words| (words.to_owned(), true));
            let offers = match way {
                "Copy" => vec!["Show the original".to_owned()],
                _ => Vec::new(),
            };
            if (way, state) == ("A link", "a draft") {
                assert_eq!(bench.library.draft_text(), draft);
                assert!(bench.library.peek_id().is_some(), "it opens in Lookup");
                assert!(newest.is_none() && bench.files() == before);
                continue;
            }
            let edits = result.is_some();
            let shown = match (result, state == "another source") {
                (Some((words, undo)), true) => Some((format!("{words} {widened} it."), undo)),
                (None, true) => Some((format!("{widened} Cedar."), false)),
                (result, false) => result,
            };
            let shown = shown.map(|(words, undo)| (words, undo, offers));
            assert_eq!(newest, shown, "{case}: the line that the page shows");
            assert_eq!(bench.library.open_file(), Some(file), "{case}");
            assert_eq!(bench.library.source, edits, "{case}");
            assert_eq!(bench.library.focus.is_some(), edits, "{case}: the keyboard");
            let now = &bench.library.view;
            match state {
                "a search" | "a filter" => {
                    assert_eq!(*now, view, "{case}");
                    assert_eq!(bench.library.outside(), Some("Cedar"), "{case}");
                }
                _ => {
                    // A list of all kinds stays. A list of one kind goes to the kind of the entry.
                    let kind = match view.section {
                        Section::All => Section::All,
                        _ => Section::Spells,
                    };
                    assert_eq!(now.section, kind, "{case}");
                    assert!(bench.library.selected_row().is_some(), "{case}");
                }
            }
            if state == "a draft" {
                bench.open("Ash.md");
                assert_eq!(bench.library.draft_text(), draft, "{case}");
            }
        }
    }
}

#[test]
fn a_later_act_ends_the_copy_that_waits_for_its_load() {
    type Act = fn(&mut Bench);
    let acts: [(&str, Act, &str); 8] = [
        (
            "a row",
            |b| {
                b.library.press(b.at("Birch.md"));
            },
            "Birch",
        ),
        ("the original", Bench::press_offer, "Ash"),
        ("a search", |b| b.library.set_search("birch"), "Birch"),
        (
            "Open campaign entries",
            |b| b.library.show_campaign_entries(),
            "",
        ),
        ("New entry", |b| b.library.open_new_entry(), "Ash"),
        (
            "Manage packages",
            |b| b.library.toggle_package_form(),
            "Ash",
        ),
        (
            "another campaign",
            |b| {
                let path = b.dir.path().join("other");
                let other = Campaign::local(Uuid::new_v4(), "Other", path);
                fs::create_dir(&other.path).unwrap();
                CampaignDocument::save_metadata(&other, None).unwrap();
                b.campaigns.open_for_test(&other);
            },
            "",
        ),
        (
            "Undo",
            |b| assert_eq!(b.undo("Undo copy Cedar to Marches/Rules"), None),
            "Ash",
        ),
    ];
    for (act, press, open) in acts {
        let mut bench = Bench::new(&["Ash", "Birch"]);
        bench.library.choose_scope(Scope::All);
        bench.open("Ash.md");
        bench.copy(bench.source("Ash.md"), "Cedar");
        bench.library.begin(&bench.ctx, &mut bench.campaigns, None);
        assert!(bench.library.loading(), "{act}");
        press(&mut bench);
        let form = bench.library.form;
        bench.frame();
        let name = bench.library.open_name();
        assert_eq!(name.unwrap_or_default(), open, "{act}");
        assert_eq!(bench.library.form, form, "{act}");
        assert!(!bench.library.source, "{act}: it opens to read");
        assert_eq!(bench.refusal(), None, "{act}");
    }

    // After a restart the DM can make a copy before the Library was on screen.
    let mut bench = Bench::new(&["Ash"]);
    bench.library = Library::default();
    bench.copy(bench.source("Ash.md"), "Cedar");
    bench.frame();
    assert_eq!(bench.library.open_name(), Some("Cedar"));
    assert_eq!(bench.undos(), ["Undo copy Cedar to Marches/Rules"]);
}

#[test]
fn a_campaign_file_and_a_package_file_with_one_path_and_id_stay_apart() {
    let mut bench = Bench::new(&["Watch", "Ash"]);
    let package = bench.read("Watch.md");
    let own = bench.campaign.path.join("Watch.md");
    fs::write(&own, &package).unwrap();
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    let notes = &bench.library.loaded.as_ref().unwrap().notes;
    let at = |note: &Note| note.path == "Watch.md" && matches!(note.owner, Owner::Campaign(_));
    let at = notes.iter().position(at).unwrap();
    bench.library.press(at);
    let place = bench.library.place().unwrap();
    bench.open("Ash.md");
    assert!(bench.library.open_place(&place));
    assert_eq!(bench.library.open_file().as_ref(), Some(&own), "Back");
    bench.watch();
    assert_eq!(bench.library.open_file().as_ref(), Some(&own), "a reload");
    let moved = own.with_file_name("Moved.md");
    for (from, to) in [(&own, &moved), (&moved, &own)] {
        fs::rename(from, to).unwrap();
        bench.library.reload(&bench.ctx, &bench.campaigns);
        bench.frame();
        assert_eq!(bench.library.open_file().as_ref(), Some(to), "another name");
    }

    let mut drafts = Drafts::new(Some(bench.campaign.id));
    let draft = package.clone() + "My words.\n";
    bench.library.set_source(true);
    bench.library.edit_draft(&draft);
    restart(&mut bench, &mut drafts, |_| {});
    assert_eq!(bench.library.open_file().as_ref(), Some(&own), "a crash");
    assert_eq!(bench.library.draft_text(), draft);
    bench.library.save();
    assert_eq!(fs::read_to_string(&own).unwrap(), draft);
    assert_eq!(bench.read("Watch.md"), package);

    // Another entry took over the file while Splat was closed: the kept place does not open it.
    let kept = place.kept();
    bench.library.choose_scope(Scope::All);
    bench.frame();
    bench.open("Ash.md");
    assert!(bench.library.has_place(&kept));
    let old = place.id.unwrap().to_string();
    let other = draft.replace(&old, &Uuid::new_v4().to_string());
    assert_ne!(other, draft);
    fs::write(&own, other).unwrap();
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    assert!(!bench.library.has_place(&kept) && !bench.library.open_place(&kept));
    assert_eq!(bench.library.open_name(), Some("Ash"));
}

#[test]
fn a_copy_stays_out_of_another_campaign() {
    let mut bench = Bench::new(&["Ash"]);
    let mut dialog = CopyDialog::new(bench.source("Ash.md"), &bench.campaigns, &bench.ctx);
    dialog.destination = Some((true, bench.campaign.id));
    dialog.name = "Birch".into();
    dialog.folder = "Old".into();
    bench.prepare_copy(&mut dialog);
    assert_eq!(dialog.plan().unwrap().relative, "Old/Birch.md");
    let old = bench.campaign.path.join("Old");
    fs::create_dir(&old).unwrap();
    fs::write(
        old.join("Game.md"),
        note_text("Other", "campaign", Some("other")),
    )
    .unwrap();
    assert!(
        dialog.create(&bench.campaigns).is_none(),
        "the copy would go into another campaign"
    );
    assert!(
        dialog
            .error()
            .is_some_and(|why| why.contains("Old/Birch.md"))
    );
    assert!(!old.join("Birch.md").exists());

    fs::remove_file(old.join("Game.md")).unwrap();
    dialog.retry(&bench.campaigns, &bench.ctx);
    bench.prepare_copy(&mut dialog);
    assert!(dialog.plan().is_some());
    let game = bench.sync_campaign_into_package("Game.md");
    assert!(
        dialog.create(&bench.campaigns).is_none(),
        "copied from a campaign in the package"
    );
    assert!(dialog.error().is_some_and(|why| why.contains("Ash.md")));
    assert!(!old.join("Birch.md").exists());
    fs::remove_file(game).unwrap();

    // A paused copy keeps the DM's inputs while the package is gone.
    let mut drafts = splat_content_ui::copy_dialog::CopyDrafts::default();
    drafts.pause(&dialog);
    let key = drafts.paused(&bench.campaigns).pop().unwrap().0;
    bench.campaigns.unregister_module(&bench.module).unwrap();
    bench.campaigns.reload_from_disk();
    let original = bench.read("Ash.md");
    bench.write("Ash.md", original.clone() + "Different words.\n");
    let mut dialog = drafts.resume(&key, &bench.campaigns, &bench.ctx).unwrap();
    assert_eq!(dialog.name, "Birch");
    assert_eq!(
        dialog.source.text, original,
        "a paused copy read a removed package"
    );
    bench.prepare_copy(&mut dialog);
    assert!(dialog.plan().is_some());
    assert!(
        dialog.create(&bench.campaigns).is_none(),
        "a removed package supplied different words"
    );
    assert!(!old.join("Birch.md").exists());
    bench.write("Ash.md", &original);
    let game = bench.sync_campaign_into_package("Game.md");
    dialog.retry(&bench.campaigns, &bench.ctx);
    bench.prepare_copy(&mut dialog);
    assert!(dialog.create(&bench.campaigns).is_none());
    assert!(dialog.error().is_some_and(|why| why.contains("Ash.md")));
    assert!(!old.join("Birch.md").exists());
    fs::remove_file(game).unwrap();
    dialog.retry(&bench.campaigns, &bench.ctx);
    bench.prepare_copy(&mut dialog);
    let made = dialog
        .create(&bench.campaigns)
        .expect("an unchanged source can still be copied after removal");
    assert!(made.original.is_none());
    assert!(old.join("Birch.md").exists());

    // A resumed copy must not take the words of the new campaign, even
    // when a sync has kept the entry ID.
    let (bench, path, game) = stale_campaign_entry();
    let note = bench.library.open_note().unwrap();
    let source = CopySource {
        root: Some(bench.campaign.path.clone()),
        campaign: Some(bench.campaign.clone()),
        entry: note.entry.clone().unwrap(),
        text: note.text.to_string(),
    };
    let mut dialog = CopyDialog::new(source, &bench.campaigns, &bench.ctx);
    dialog.destination = Some((false, bench.module.id));
    bench.prepare_copy(&mut dialog);
    assert!(dialog.plan().is_some());
    assert!(dialog.create(&bench.campaigns).is_none());
    assert!(dialog.error().is_some_and(|why| why.contains(path)));
    let newer = format!("{}\nOther words.\n", note.text);
    fs::write(bench.campaign.path.join(path), &newer).unwrap();
    dialog.retry(&bench.campaigns, &bench.ctx);
    assert_eq!(dialog.source.text, note.text.as_str());
    fs::remove_file(&game).unwrap();
    dialog.retry(&bench.campaigns, &bench.ctx);
    assert_eq!(dialog.source.text, newer);
}

#[test]
fn undo_checks_the_campaign_that_received_the_copy() {
    let mut bench = Bench::new(&["Ash"]);
    let other = Campaign::local(Uuid::new_v4(), "Other", bench.dir.path().join("other"));
    fs::create_dir(&other.path).unwrap();
    CampaignDocument::save_metadata(&other, None).unwrap();
    bench.campaigns.open_for_test(&other);
    bench.campaigns.open_for_test(&bench.campaign);
    bench.copy_to(bench.source("Ash.md"), "Birch", (true, other.id));
    let birch = other.path.join("Rules/Birch.md");
    assert!(birch.exists());
    let saved = fs::read_to_string(&birch).unwrap();
    let game = birch.with_file_name("Game.md");
    fs::write(&game, note_text("Third", "campaign", Some("third"))).unwrap();
    let files = bench.files();
    let undo = "Undo copy Birch to Other/Rules";
    let refusal = bench.undo(undo);
    assert!(birch.exists(), "Undo must check the destination campaign");
    assert_eq!(bench.files(), files);
    assert!(refusal.is_some_and(|why| why.contains("Rules/Birch.md")));
    fs::remove_file(&game).unwrap();
    assert_eq!(bench.undo(undo), None);
    assert!(!birch.exists());

    assert!(
        bench.library.acts.next(true).is_some(),
        "the copy has a Redo"
    );
    fs::write(&birch, "The other campaign’s own rule.").unwrap();
    let outside = bench.files();
    let refused = bench.history(true).expect("the path is taken");
    assert!(refused.contains("Birch.md"), "{refused}");
    assert_eq!(bench.files(), outside);
    let kept = bench.library.acts.copies().next().expect("Copy text");
    assert_eq!(kept.2.as_ref(), saved);
    fs::remove_file(&birch).unwrap();
    let moved = other.path.join("Moved.md");
    fs::write(&moved, &saved).unwrap();
    assert!(
        bench
            .history(true)
            .is_some_and(|why| why.contains("Moved.md"))
    );
    assert!(!birch.exists());
    fs::remove_file(&moved).unwrap();
    assert_eq!(bench.history(true), None);
    assert_eq!(fs::read_to_string(&birch).unwrap(), saved);
    assert_eq!(bench.history(false), None);
    assert!(!birch.exists());

    let manifest = bench.campaign.path.join("Campaign.md");
    let before = fs::read_to_string(&manifest).unwrap();
    bench.copy_to(bench.source("Ash.md"), "Elm", (false, bench.module.id));
    let copied = "Rules/Elm.md";
    assert!(bench.file(copied).exists());
    let copied_text = bench.read(copied);
    let chosen = fs::read_to_string(&manifest).unwrap();
    assert_ne!(before, chosen, "the package copy was chosen");
    let undo = "Undo copy Elm to Test/Rules";
    bench.refuses_protected_undo(undo, copied);
    bench.undo_package_after_sync(undo, copied);
    assert!(!bench.file(copied).exists());
    assert_eq!(fs::read_to_string(&manifest).unwrap(), before);
    let unrelated = "\nMeet at the bridge.\n";
    fs::write(&manifest, format!("{before}{unrelated}")).unwrap();
    bench.write(copied, rule("Outside"));
    let blocked = bench.files();
    assert!(
        bench
            .history(true)
            .is_some_and(|why| why.contains("Elm.md"))
    );
    assert_eq!(bench.files(), blocked, "Redo left the package row alone");
    fs::remove_file(bench.file(copied)).unwrap();
    crate::content_workspace::use_in_campaign(&bench.campaign, bench.module.id, "Test", None)
        .unwrap();
    let whole = bench.files();
    assert!(
        bench
            .history(true)
            .is_some_and(|why| why.contains("Campaign.md"))
    );
    assert_eq!(
        bench.files(),
        whole,
        "the new choice prevented restoring the copy"
    );
    fs::write(&manifest, format!("{before}{unrelated}")).unwrap();
    assert_eq!(bench.history(true), None);
    assert_eq!(bench.read(copied), copied_text);
    assert_eq!(
        fs::read_to_string(&manifest).unwrap(),
        format!("{chosen}{unrelated}")
    );
    assert_eq!(bench.undo(undo), None);
    assert!(!bench.file(copied).exists());
    assert_eq!(
        fs::read_to_string(&manifest).unwrap(),
        format!("{before}{unrelated}")
    );
}

#[test]
fn a_campaign_inside_a_package_keeps_its_own_package() {
    let bench = Bench::new(&["Ash"]);
    let module = &bench.module;
    let mut dialog = CopyDialog::new(bench.source("Ash.md"), &bench.campaigns, &bench.ctx);
    dialog.destination = Some((false, module.id));
    dialog.name = "Elm".into();
    dialog.not_used = true;
    bench.prepare_copy(&mut dialog);
    let copied = "Rules/Elm.md";
    assert_eq!(dialog.plan().unwrap().relative, copied);

    let game = bench.sync_campaign_into_package("Old/Game.md");
    let folder = "Old/Campaign Package/Package.md";
    let manifest = note_text("Old package", "package", Some("old"));
    bench.write(folder, &manifest);
    let result = dialog.create(&bench.campaigns);
    assert!(
        result.is_some(),
        "a different campaign’s own package blocked the copy: {:?}",
        dialog.error()
    );
    assert!(bench.file(copied).exists());
    assert_eq!(bench.read(folder), manifest);

    let destination =
        |path| crate::content_workspace::check_destination(&module.path, module.id, false, path);
    let foreign = "Old/Elm.md";
    assert!(destination(foreign).is_err_and(|why| why.contains(foreign)));
    destination(copied).unwrap();
    fs::remove_file(bench.file(folder)).unwrap();
    fs::write(&game, "").unwrap();
    assert!(
        destination(foreign).is_err_and(|why| why.contains(foreign)),
        "an empty campaign file released the copy destination"
    );
    bench.write(folder, &manifest);
    destination(copied).expect("an empty campaign file exposed its private package");
    fs::remove_file(game).unwrap();
    assert!(
        destination(copied).is_err(),
        "the second package now belongs to this folder"
    );
    fs::remove_file(bench.file(folder)).unwrap();
    destination(copied).unwrap();
    bench.write("Package copy.md", bench.read("Package.md"));
    assert!(
        destination(copied).is_err(),
        "the registered package has two copies"
    );
}

fn stale_campaign_entry() -> (Bench, &'static str, PathBuf) {
    let mut bench = Bench::new(&[]);
    let path = "House/Oath.md";
    let file = bench.campaign.path.join(path);
    outside::create(&file, rule("Oath")).unwrap();
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    bench.open(path);
    let game = file.with_file_name("Campaign.md");
    bench.campaign.read_folder().unwrap();
    fs::write(&game, note_text("Other", "campaign", Some("other"))).unwrap();
    (bench, path, game)
}

#[test]
fn a_library_reply_belongs_to_the_folder_it_read() {
    let observed = [false, true].map(|package| {
        let mut bench = Bench::new(&[]);
        let path = "Oath.md";
        let folder = if package {
            &bench.module.path
        } else {
            &bench.campaign.path
        }
        .clone();
        let text = rule("Oath");
        fs::write(folder.join(path), &text).unwrap();
        bench.library.choose_scope(Scope::All);
        bench.watch();
        bench.open(path);
        bench.frame();
        assert_eq!(bench.library.open_file(), Some(folder.join(path)));
        assert_eq!(bench.library.draft_text(), text);
        bench.library.reload(&bench.ctx, &bench.campaigns);
        bench.library.wait_for_load();
        let moved = bench.dir.path().join("Moved");
        fs::rename(folder, &moved).unwrap();
        let changed = text + "\nAt the new location.\n";
        fs::write(moved.join(path), &changed).unwrap();
        if package {
            let mut copy = bench.module.clone();
            copy.path = moved.clone();
            bench
                .campaigns
                .restore_module(copy, Some(&bench.module))
                .unwrap();
        } else {
            bench
                .campaigns
                .follow_folder(bench.campaign.id, &moved)
                .unwrap();
        }
        bench.frame();
        (
            bench.library.open_file() == Some(moved.join(path)),
            bench.library.draft_text() == changed,
        )
    });
    assert_eq!(
        observed,
        [(true, true); 2],
        "campaign and package path and words"
    );
}

#[test]
fn a_campaign_entry_stays_put_when_its_folder_changes_campaign() {
    let (mut bench, path, _) = stale_campaign_entry();
    let before = bench.files();
    let walks = content::work::folders_walked();
    let refused = bench.library.delete(bench.at(path));
    assert_eq!(
        bench.files(),
        before,
        "Delete must not remove another campaign’s entry"
    );
    assert!(refused.is_err_and(|why| why.contains(path)));
    assert_eq!(
        content::work::folders_walked(),
        walks,
        "checking a deletion must not walk the campaign again"
    );
}

#[test]
fn a_campaign_draft_stays_put_when_its_folder_changes_campaign() {
    let (mut bench, path, game) = stale_campaign_entry();
    let before = bench.files();
    let draft = bench.draft(path, "My draft.");
    bench.library.save();
    assert_eq!(bench.files(), before);
    assert_eq!(bench.library.draft_text(), draft);
    assert!(
        bench
            .library
            .failure()
            .is_some_and(|why| why.contains(path))
    );
    fs::remove_file(&game).unwrap();
    bench.library.save();
    assert_eq!(
        fs::read_to_string(bench.campaign.path.join(path)).unwrap(),
        draft
    );

    // The file watcher and recovery also consult the path after ownership changes.
    let (mut bench, path, game) = stale_campaign_entry();
    let draft = bench.draft(path, "My draft.");
    let file = bench.campaign.path.join(path);
    let other = fs::read_to_string(&file).unwrap() + "\nOther campaign.\n";
    fs::write(&file, &other).unwrap();
    let elsewhere = bench.campaign.path.join("Elsewhere.md");
    fs::write(&elsewhere, rule("Elsewhere")).unwrap();
    let files = bench.files();
    bench.library.refresh_destination(&bench.campaign.path);
    bench.frame();
    let kept = |bench: &Bench| {
        assert_eq!(bench.library.draft_text(), draft);
        assert!(bench.library.dirty());
        assert_eq!(bench.files(), files);
        assert_eq!(bench.disk(), "none", "showed the other campaign’s words");
        assert!(
            bench
                .library
                .failure()
                .is_some_and(|why| why.contains(path))
        );
    };
    kept(&bench);
    let mut drafts = Drafts::new(Some(bench.campaign.id));
    restart(&mut bench, &mut drafts, |_| {});
    kept(&bench);
    bench.library.discard();
    bench.frame();
    bench.open("Elsewhere.md");
    let words = bench.draft("Elsewhere.md", "Still mine.");
    bench.library.save();
    assert_eq!(bench.undo("Undo discard of Oath"), None);
    assert_eq!(bench.library.draft_text(), draft);
    assert!(bench.library.dirty());
    assert_eq!(fs::read_to_string(&file).unwrap(), other);
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), words);

    fs::remove_file(&game).unwrap();
    bench.library.refresh_destination(&bench.campaign.path);
    assert_eq!(bench.disk(), "changed");
    bench.library.keep_draft();
    assert_eq!(fs::read_to_string(&file).unwrap(), draft);
    assert_eq!(fs::read_to_string(&elsewhere).unwrap(), words);

    // A later Save can find the note after a refusal. Only the new path matters now.
    let (mut bench, path, _) = stale_campaign_entry();
    let draft = bench.draft(path, "My draft.");
    let old = bench.campaign.path.join(path);
    let changed = fs::read_to_string(&old).unwrap() + "\nEdited elsewhere.\n";
    // A package copy with the same ID is not a move within this campaign.
    bench.write("Oath.md", &changed);
    bench.library.refresh_destination(&bench.campaign.path);
    bench.frame();
    assert!(bench.library.failure().unwrap().contains(path));
    assert_eq!(bench.disk(), "none");
    fs::remove_file(bench.file("Oath.md")).unwrap();
    let moved = bench.campaign.path.join("Elsewhere/Oath.md");
    fs::remove_file(&old).unwrap();
    outside::create(&moved, &changed).unwrap();
    bench.library.save();
    bench.frame();
    assert_eq!(bench.disk(), "moved");
    assert_eq!(bench.library.failure(), None, "the old refusal stayed");
    assert_eq!(fs::read_to_string(&moved).unwrap(), changed);
    bench.library.keep_draft();
    assert_eq!(fs::read_to_string(&moved).unwrap(), draft);
    assert!(!old.exists());

    // Save first, with a foreign file still at the old path.
    let (mut bench, path, _) = stale_campaign_entry();
    let draft = bench.draft(path, "My draft.");
    let old = bench.campaign.path.join(path);
    let original = fs::read_to_string(&old).unwrap();
    let moved = bench.campaign.path.join("Moved.md");
    let copy = bench.campaign.path.join("Copy.md");
    bench.write("Oath.md", &original);
    fs::write(&old, NOT_TEXT).unwrap();
    for ambiguous in [false, true] {
        if ambiguous {
            fs::write(&moved, &original).unwrap();
            fs::write(&copy, &original).unwrap();
        }
        let before = bench.files();
        bench.library.save();
        bench.frame();
        assert_eq!(bench.files(), before);
        assert_eq!(bench.library.draft_text(), draft);
        assert!(bench.library.failure().unwrap().contains(path));
        assert_eq!(bench.disk(), "none");
    }
    fs::remove_file(&copy).unwrap();
    bench.library.save();
    bench.frame();
    assert_eq!(
        fs::read_to_string(&moved).unwrap(),
        draft,
        "save the unique move"
    );
    assert_eq!(bench.read("Oath.md"), original);
    assert_eq!(fs::read(&old).unwrap(), NOT_TEXT);
    assert!(!bench.library.dirty());
    assert_eq!(bench.library.failure(), None);

    // A copy in a package is not a second file in this campaign.
    let with_copy = |twin, broken| {
        let mut bench = Bench::new(&["Oath"]);
        let path = "House/Oath.md";
        let old = bench.campaign.path.join(path);
        let moved = bench.campaign.path.join("Shrine.md");
        let original = bench.read("Oath.md");
        outside::create(&old, &original).unwrap();
        let package = if broken {
            let torn = original.replace("splat_rule: {}", "splat_rule: 1");
            assert!(Entry::parse("Oath.md", &torn).is_err());
            assert_eq!(note_id(&torn), note_id(&original));
            bench.write("Oath.md", &torn);
            torn
        } else {
            original
        };
        if twin {
            fs::write(&moved, &package).unwrap();
        }
        bench.watch();
        let draft = bench.draft(path, "Our promise.");
        assert!(bench.library.can_save_and_close());
        assert_eq!(bench.library.open_file().as_ref(), Some(&old));
        fs::remove_file(&old).unwrap();
        (bench, old, moved, package, draft)
    };

    for foreign in [false, true] {
        let (mut bench, old, moved, package, draft) = with_copy(false, false);
        fs::write(&moved, &package).unwrap();
        if foreign {
            let game = old.with_file_name("Campaign.md");
            fs::write(game, note_text("Other", "campaign", Some("other"))).unwrap();
            fs::write(&old, NOT_TEXT).unwrap();
        }
        bench.library.save();
        bench.frame();
        assert_eq!(
            fs::read_to_string(&moved).unwrap(),
            draft,
            "one campaign move"
        );
        assert!(!bench.library.dirty());
        assert_eq!(bench.read("Oath.md"), package);
        if foreign {
            assert_eq!(fs::read(&old).unwrap(), NOT_TEXT);
        } else {
            assert!(!old.exists());
        }
    }

    for reopen in [false, true] {
        let (mut bench, old, moved, package, draft) = with_copy(false, false);
        fs::write(&moved, format!("{package}\nNew words.\n")).unwrap();
        let before = bench.files();
        if reopen {
            let mut drafts = Drafts::new(Some(bench.campaign.id));
            restart(&mut bench, &mut drafts, |_| {});
            assert_eq!(bench.disk(), "moved");
            restart(&mut bench, &mut drafts, |_| {});
        } else {
            bench.library.refresh_destination(&bench.campaign.path);
            bench.frame();
        }
        assert_eq!(bench.disk(), "moved");
        assert_eq!(bench.library.draft_text(), draft);
        assert_eq!(bench.files(), before, "wait for a choice");
        bench.library.keep_draft();
        assert_eq!(fs::read_to_string(&moved).unwrap(), draft);
        assert_eq!(bench.read("Oath.md"), package);
        assert!(!old.exists());

        // A deleted file must not pass its words to either pre-existing copy.
        for (twin, broken) in [(false, false), (true, false), (false, true), (true, true)] {
            let (mut bench, old, other, package, draft) = with_copy(twin, broken);
            let before = bench.files();
            if reopen {
                let mut drafts = Drafts::new(Some(bench.campaign.id));
                restart(&mut bench, &mut drafts, |_| {});
            } else {
                bench.library.save();
                bench.frame();
            }
            assert_eq!(
                bench.disk(),
                "missing",
                "reopen={reopen} twin={twin} broken={broken}"
            );
            assert_eq!(bench.files(), before);
            assert_eq!(bench.library.draft_text(), draft);
            bench.library.keep_draft();
            bench.frame();
            assert_eq!(fs::read_to_string(&old).unwrap(), draft);
            assert_eq!(bench.read("Oath.md"), package);
            if twin {
                assert_eq!(fs::read_to_string(&other).unwrap(), package);
            }
        }
    }
}

#[test]
fn a_new_entry_and_a_deleted_one_come_back_byte_for_byte() {
    let mut bench = Bench::new(&["Ash"]);
    let before = bench.files();
    let campaign = OwnerKey::Campaign(bench.campaign.id);
    let create = |bench: &mut Bench, folder: &str| {
        bench.library.open_new_entry();
        bench.library.edit_new_entry(|form| {
            form.set_kind("rule");
            form.set_folder(folder);
            form.name = "Oath".into();
            form.destination = Some(campaign);
        });
        bench.library.create_entry(&bench.campaigns);
    };
    let file = bench.campaign.path.join("House/Oath.md");
    fs::create_dir(file.parent().unwrap()).unwrap();
    fs::write(&file, "Words that Splat did not write.").unwrap();
    create(&mut bench, "House");
    assert!(bench.refusal().is_some());
    assert_eq!(bench.library.new_entry.name, "Oath", "the form stays");
    assert_eq!(fs::read(&file).unwrap(), b"Words that Splat did not write.");
    fs::remove_file(&file).unwrap();

    let other = file.with_file_name("Campaign.md");
    fs::write(&other, note_text("Other", "campaign", Some("other"))).unwrap();
    create(&mut bench, "House");
    assert!(!file.exists(), "do not put Oath into the other campaign");
    assert!(
        bench
            .refusal()
            .is_some_and(|why| why.contains("House/Oath.md"))
    );
    assert_eq!(bench.library.new_entry.name, "Oath");
    fs::remove_file(other).unwrap();

    create(&mut bench, "House");
    let created = fs::read(&file).unwrap();
    assert_eq!(bench.library.open_name(), Some("Oath"));
    // Two unedited entries have the same name. Undo the second without touching the first.
    bench.frame();
    create(&mut bench, "Court");
    bench.frame();
    let other = bench.campaign.path.join("Court/Oath.md");
    assert!(other.is_file());
    for folder in ["House", "Court"] {
        let words = format!("Created “Oath” in Marches/{folder}.");
        let undo = format!("Undo create Oath in Marches/{folder}");
        assert!(
            bench
                .library
                .acts
                .newest_first()
                .any(|act| { act.words == words && act.undo.as_deref() == Some(undo.as_str()) })
        );
    }
    let court = fs::read(&other).unwrap();
    assert_eq!(bench.undo("Undo create Oath in Marches/Court"), None);
    assert!(!other.exists());
    assert_eq!(fs::read(&file).unwrap(), created);
    assert_eq!(bench.history(true), None);
    assert_eq!(fs::read(&other).unwrap(), court);
    assert_eq!(fs::read(&file).unwrap(), created);
    assert_eq!(bench.history(false), None);
    assert!(!other.exists());
    bench.open("House/Oath.md");
    bench.library.set_source(true);
    bench.library.edit_draft("Unsent words.");
    assert!(
        bench.undo("Undo create Oath in Marches/House").is_some(),
        "a draft is open"
    );
    bench.open("Ash.md");
    let why = bench
        .undo("Undo create Oath in Marches/House")
        .expect("a draft waits");
    assert!(why.contains("“Oath”") && file.exists(), "{why}");
    bench.open("House/Oath.md");
    assert_eq!(bench.library.draft_text(), "Unsent words.");
    let text = String::from_utf8(created).unwrap();
    bench.library.edit_draft(&text);
    let game = file.with_file_name("Game.md");
    let foreign = note_text("Other", "campaign", Some("other"));
    fs::write(&game, &foreign).unwrap();
    let files = bench.files();
    let refused = bench.undo("Undo create Oath in Marches/House");
    assert!(
        file.exists(),
        "Undo must not remove another campaign’s entry"
    );
    assert!(refused.is_some_and(|why| why.contains("House/Oath.md")));
    assert_eq!(bench.files(), files);
    fs::remove_file(&game).unwrap();
    assert_eq!(bench.undo("Undo create Oath in Marches/House"), None);
    assert_eq!(bench.files(), before);

    create(&mut bench, "House");
    fs::write(&file, "Outside.").unwrap();
    assert!(bench.undo("Undo create Oath in Marches/House").is_some());
    assert_eq!(fs::read(&file).unwrap(), b"Outside.");
    let crlf = text.replace('\n', "\r\n");
    fs::write(&file, &crlf).unwrap();
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    bench.open("House/Oath.md");
    let draft = DraftUse::in_file("House/Oath.md".into(), "Oath".into());
    bench.library.texts.set_drafts(vec![draft]);
    let refused = bench.library.delete(bench.at("House/Oath.md"));
    assert!(
        refused.is_err_and(|why| why.contains("“Oath”")),
        "another page has a draft of this file"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), crlf);
    bench.library.texts.set_drafts(Vec::new());
    assert_eq!(bench.library.delete(bench.at("House/Oath.md")), Ok(()));
    assert!(!file.exists());
    fs::write(&file, "A new file.").unwrap();
    assert!(
        bench
            .undo("Undo delete Oath · Campaign/House/Oath.md")
            .is_some()
    );
    assert_eq!(fs::read(&file).unwrap(), b"A new file.");
    fs::remove_file(&file).unwrap();
    fs::write(&game, &foreign).unwrap();
    let refused = bench.undo("Undo delete Oath · Campaign/House/Oath.md");
    assert!(
        !file.exists(),
        "Undo would restore the entry in another campaign"
    );
    assert!(refused.is_some_and(|why| why.contains("House/Oath.md")));
    fs::remove_file(&game).unwrap();
    assert_eq!(
        bench.undo("Undo delete Oath · Campaign/House/Oath.md"),
        None
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), crlf);
    assert_eq!(bench.library.open_name(), Some("Oath"));

    // Another entry at the path comes and goes before the Undo.
    assert_eq!(bench.library.delete(bench.at("House/Oath.md")), Ok(()));
    bench.frame();
    create(&mut bench, "House");
    assert_eq!(bench.undo("Undo create Oath in Marches/House"), None);
    assert!(!file.exists());
    let next = bench.library.acts.next(false).expect("the delete").id;
    let why = design::acts::undo(
        &mut bench as &mut World,
        |desk| &mut desk.library().0.acts,
        next,
    );
    assert_eq!(why, None);
    bench.frame();
    assert_eq!(fs::read_to_string(&file).unwrap(), crlf);

    // The file as the DM saw it, or no delete.
    fs::write(&file, crlf + "Outside.").unwrap();
    assert!(bench.library.delete(bench.at("House/Oath.md")).is_err());
    assert!(file.exists());
}

#[test]
fn a_linked_copy_names_the_host_and_both_campaign_files() {
    let source = "Woods/Watch.md";
    let twin = "Hills/Watch.md";
    let path = "Den/Pack.md";
    for kind in ["world", "rule"] {
        let mut bench = Bench::new(&[]);
        let text = note_text("Night Watch", kind, None);
        let id = note_id(&text).unwrap();
        outside::create(bench.campaign.path.join(source), &text).unwrap();
        let target = match kind {
            "world" => "[[Woods/Watch]] and [[Hills/Watch]]".to_owned(),
            _ => format!("[[{id}]]"),
        };
        bench.write(path, rule("Pack") + &format!("See {target}.\n"));
        // Library sees a sync copy before Lookup, or both have seen it
        // and Lookup gives each World note a temporary ID.
        let read = || ContentIndex::load(bench.campaigns.modules(), Some(&bench.campaign)).unwrap();
        let index = read();
        outside::create(bench.campaign.path.join(twin), &text).unwrap();
        let index = if kind == "world" { read() } else { index };
        bench.watch();
        bench.open(path);
        let links = bench.library.campaign_links(&index);
        assert_eq!(links.len(), 1, "{links:?}");
        assert_eq!(links[0].0, id);
        let before = bench.files();
        bench.library.copy_linked(id, &bench.campaigns);
        assert_eq!(bench.files(), before);
        let why = bench.refusal().unwrap();
        for word in [path, "Night Watch", source, twin] {
            assert!(why.contains(word), "{word} missing from {why}");
        }
    }
}

#[test]
fn linked_copies_name_the_package_folder_through_undo() {
    let mut bench = Bench::new(&[]);
    let guard = rule("Guard");
    let id = note_id(&guard).unwrap();
    outside::create(bench.campaign.path.join("East/Guard.md"), &guard).unwrap();
    let books = ["north", "south"].map(|side| {
        let module = create_module(&bench.dir.path().join(side), "Book", side).unwrap();
        let guide = rule("Guide") + &format!("See [[{id}]].\n");
        fs::write(module.path.join("Guide.md"), &guide).unwrap();
        bench.campaigns.register_module(module.clone()).unwrap();
        (side, module, guide)
    });
    bench.frame();
    let index = ContentIndex::load(&[], Some(&bench.campaign)).unwrap();
    for (side, module, _) in &books {
        let owner = OwnerKey::Package(module.id);
        let at = bench.library.file_at(owner, "Guide.md").unwrap();
        bench.library.press(at);
        let links = bench.library.campaign_links(&index);
        let link = links.iter().find(|link| link.0 == id).expect("Guard");
        let place = format!("Book · {side}");
        assert!(
            link.1.contains(&format!("Copy to {place}/Guard.md")),
            "{links:?}"
        );
        assert_eq!(link.2, format!("Copy East/Guard.md to {place}"));
        bench.library.copy_linked(id, &bench.campaigns);
        bench.frame();
        let action = format!("Copied East/Guard.md to {place}/Guard.md and updated Guide.md.");
        assert!(
            bench
                .library
                .acts
                .newest_first()
                .any(|act| act.words == action)
        );
    }
    let [(_, north, original), (_, south, other)] = books;
    let south_guide = fs::read_to_string(south.path.join("Guide.md")).unwrap();
    assert_ne!(south_guide, other);
    let copy = south.path.join("Guard.md");
    let saved = fs::read(&copy).unwrap();
    assert!(north.path.join("Guard.md").exists());
    assert_eq!(
        bench.undo("Undo copy East/Guard.md to Book · north/Guard.md"),
        None
    );
    assert!(!north.path.join("Guard.md").exists());
    assert_eq!(
        fs::read_to_string(north.path.join("Guide.md")).unwrap(),
        original
    );
    assert_eq!(
        fs::read_to_string(south.path.join("Guide.md")).unwrap(),
        south_guide
    );
    assert_eq!(fs::read(copy).unwrap(), saved);
    assert!(
        bench
            .undos()
            .contains(&"Undo copy East/Guard.md to Book · south/Guard.md")
    );
}

#[test]
fn a_linked_copy_checks_its_package_host_before_writing_either_file() {
    let mut bench = Bench::new(&[]);
    let guard = rule("Night Watch");
    let source = "East/Ford Sentry.md";
    let id = note_id(&guard).unwrap();
    outside::create(bench.campaign.path.join(source), guard).unwrap();
    let path = "Den/Guide.md";
    let host = rule("Guide")
        + "See [[Ford Sentry#Watch|the sentry]] and [[East/Ford Sentry.md]]. Keep `[[Ford Sentry]]`.\n";
    bench.write(path, &host);
    bench.watch();
    bench.open(path);
    let index = ContentIndex::load(bench.campaigns.modules(), Some(&bench.campaign)).unwrap();
    assert!(
        bench
            .library
            .campaign_links(&index)
            .iter()
            .any(|link| link.0 == id)
    );
    // An unrelated note can take the short name between the offer and the press.
    let twin = bench.campaign.path.join("West/Ford Sentry.md");
    outside::create(&twin, rule("West Watch")).unwrap();
    let before = bench.files();
    bench.library.copy_linked(id, &bench.campaigns);
    assert_eq!(
        bench.files(),
        before,
        "An ambiguous link must not leave a partial repair"
    );
    assert!(bench.refusal().unwrap().contains(path));
    fs::remove_file(twin).unwrap();
    bench.library.copy_linked(id, &bench.campaigns);
    let copied = note_id(&bench.read("Night Watch.md")).unwrap();
    assert_ne!(id, copied);
    assert_eq!(
        bench.read(path),
        host.replace("[[Ford Sentry#", &format!("[[{copied}#"))
            .replace(
                "[[East/Ford Sentry.md]]",
                &format!("[[{copied}|East/Ford Sentry.md]]")
            )
    );
    assert_eq!(
        bench.undo("Undo copy East/Ford Sentry.md to Test/Night Watch.md"),
        None
    );
    assert_eq!(bench.read(path), host);
    assert!(!bench.file("Night Watch.md").exists());

    let wolf = note_text("Wolf", "creature", None);
    let id = note_id(&wolf).unwrap();
    let source = "Woods/Wolf.md";
    outside::create(bench.campaign.path.join(source), wolf).unwrap();
    let path = "Den/Pack.md";
    bench.write(path, rule("Pack") + &format!("See [[{id}]].\n"));
    bench.watch();
    bench.open(path);
    let index = ContentIndex::load(&[], Some(&bench.campaign)).unwrap();
    let links = bench.library.campaign_links(&index);
    let link = links.iter().find(|link| link.0 == id).expect("Wolf");
    assert!(link.1.contains(source) && link.1.contains("Test/Wolf.md"));
    assert_eq!(link.2, "Copy Woods/Wolf.md to Test");
    let before = bench.files();
    let twin = bench.campaign.path.join("Other/Wolf.md");
    outside::create(&twin, fs::read(bench.campaign.path.join(source)).unwrap()).unwrap();
    let with_twin = bench.files();
    bench.library.copy_linked(id, &bench.campaigns);
    assert!(
        bench.files() == with_twin,
        "sync added a new claim after the offer"
    );
    let why = bench.refusal().unwrap();
    assert!(
        why.contains(source) && why.contains("Other/Wolf.md") && why.contains(path),
        "{why}"
    );
    fs::remove_file(twin).unwrap();
    let game = bench.sync_campaign_into_package("Den/Game.md");
    let synced = bench.files();
    bench.library.copy_linked(id, &bench.campaigns);
    assert!(
        bench.files() == synced,
        "a linked copy changed the other campaign"
    );
    assert!(bench.refusal().is_some_and(|why| why.contains(path)));
    fs::remove_file(game).unwrap();
    bench.refuses_after_sync(source, |b| b.library.copy_linked(id, &b.campaigns));
    bench.library.copy_linked(id, &bench.campaigns);
    let copied = note_id(&bench.read("Wolf.md")).unwrap();
    assert_ne!(copied, id);
    assert!(bench.read(path).contains(&copied.to_string()));
    bench.refuses_protected_undo("Undo copy Woods/Wolf.md to Test/Wolf.md", "Wolf.md");
    bench.roster_holds("Undo copy Woods/Wolf.md to Test/Wolf.md", copied);
    bench.undo_package_after_sync("Undo copy Woods/Wolf.md to Test/Wolf.md", path);
    assert_eq!(bench.files(), before);

    let undo = "Undo copy Woods/Wolf.md to Test/Wolf.md";
    // Ctrl+Z must return to the copy, not skip back to an unrelated deletion.
    bench.write("Oak.md", rule("Oak"));
    bench.watch();
    bench.library.delete(bench.at("Oak.md")).unwrap();
    bench.frame();
    bench.open(path);
    bench.library.campaign_links(&index);
    bench.library.copy_linked(id, &bench.campaigns);
    bench.frame();
    let linked = bench.read(path);
    let step = bench
        .library
        .acts
        .of(entry::file_object(&bench.file("Wolf.md")))
        .unwrap()
        .id;
    assert_eq!(bench.library.acts.next(false).unwrap().id, step);
    bench.library.delete(bench.at(path)).unwrap();
    bench.watch();
    assert!(!bench.file(path).exists());
    assert!(!bench.undos().contains(&undo));
    let delete = bench.library.acts.next(false).unwrap().id;
    assert_eq!(
        design::acts::undo(
            &mut bench as &mut World,
            |desk| &mut desk.library().0.acts,
            delete
        ),
        None
    );
    assert_eq!(bench.read(path), linked);
    assert_eq!(bench.library.acts.next(false).unwrap().id, step);
    bench.frame();
    assert!(bench.undos().contains(&undo), "the host was restored");
    assert_eq!(bench.library.acts.next(false).unwrap().id, step);
    assert_eq!(bench.undo(undo), None);
    assert_eq!(bench.files(), before);
    assert!(bench.undos().contains(&"Undo delete Oak · Test/Oak.md"));

    // A free-standing edit to the host hides the offer, even though the new
    // file is untouched. An edit to a different rule leaves it available.
    let original = bench.read(path);
    for in_editor in [true, false] {
        bench.open(path);
        bench.library.campaign_links(&index);
        bench.library.copy_linked(id, &bench.campaigns);
        bench.frame();
        let copy = bench.read("Wolf.md");
        let linked = bench.read(path);
        bench.write("Bear.md", rule("Bear"));
        bench.watch();
        assert!(bench.undos().contains(&undo));
        let edited = if in_editor {
            let edited = bench.draft(path, "A new rule.");
            bench.library.save();
            edited
        } else {
            let edited = bench.read(path) + "An outside rule.\n";
            bench.write(path, &edited);
            bench.watch();
            edited
        };
        assert_eq!(bench.read(path), edited);
        assert_eq!(bench.read("Wolf.md"), copy);
        assert!(!bench.undos().contains(&undo), "the host changed");
        bench.write("Wolf.md", rule("Changed copy"));
        bench.watch();
        bench.write(path, linked);
        bench.write("Wolf.md", copy);
        bench.watch();
        assert!(!bench.undos().contains(&undo), "the copy itself changed");
        bench.write(path, &original);
        fs::remove_file(bench.file("Wolf.md")).unwrap();
        bench.watch();
    }

    // A later Splat write ends the receipt for the copy, even if the words come back.
    bench.open(path);
    bench.library.campaign_links(&index);
    bench.library.copy_linked(id, &bench.campaigns);
    let copy = bench.module.path.join("Wolf.md");
    let saved = fs::read(&copy).unwrap();
    let both = bench.files();
    use splat_campaign::file_batch::write;
    write(&copy, Some(&saved), b"Later words.").unwrap();
    write(&copy, Some(b"Later words."), &saved).unwrap();
    let why = bench.undo("Undo copy Woods/Wolf.md to Test/Wolf.md");
    assert!(why.is_some_and(|why| why.contains("Wolf.md changed on disk")));
    assert_eq!(bench.files(), both);
}

#[test]
fn choosing_a_new_package_entry_again_changes_only_the_campaign() {
    let mut bench = Bench::new(&["Ash"]);
    let destination = OwnerKey::Package(bench.module.id);
    bench.library.open_new_entry();
    bench.library.edit_new_entry(|form| {
        form.set_kind("rule");
        form.set_folder("House");
        form.name = "Oath".into();
        form.destination = Some(destination);
    });
    let manifest = bench.campaign.path.join("Campaign.md");
    let campaign = fs::read(&manifest).unwrap();
    fs::write(&manifest, "Campaign under repair.").unwrap();
    bench.library.create_entry(&bench.campaigns);
    let file = "House/Oath.md";
    let saved = bench.read(file);
    let warning = |library: &Library| {
        library
            .acts
            .shown(|owner| library.shows_act(owner))
            .any(|act| act.attention == Some(design::Tone::Warning) && act.words.contains("Oath"))
    };
    assert!(warning(&bench.library));
    assert_eq!(bench.undos(), ["Undo create Oath in Test/House"]);
    fs::write(&manifest, &campaign).unwrap();
    bench.frame();
    bench.open("Ash.md");
    assert!(!warning(&bench.library));
    bench.open(file);
    assert!(warning(&bench.library));
    bench.press_offer();
    let selected = fs::read(&manifest).unwrap();
    assert_ne!(selected, campaign);
    // The named Undo can run while the Library still shows the previous choice.
    bench.library.begin(&bench.ctx, &mut bench.campaigns, None);
    assert!(bench.library.loading());
    let waiting = bench.undo("Undo create Oath in Test/House");
    assert!(
        bench.file(file).exists(),
        "Undo deleted Oath while the campaign still chose it"
    );
    assert_eq!(waiting.as_deref(), Some("Wait for the Library to load."));
    assert_eq!(fs::read(&manifest).unwrap(), selected);
    assert!(!warning(&bench.library));
    assert_eq!(bench.read(file), saved);
    let reason = bench
        .undo("Undo create Oath in Test/House")
        .expect("the campaign still chooses Oath");
    assert!(reason.contains("Undo the package choice"));
    assert_eq!(bench.read(file), saved);
    assert_eq!(fs::read(&manifest).unwrap(), selected);
    assert_eq!(
        bench.undo("Undo package choice · Oath · Test/House/Oath.md"),
        None
    );
    assert_eq!(fs::read(&manifest).unwrap(), campaign);
    assert!(!warning(&bench.library));
    assert_eq!(bench.undo("Undo create Oath in Test/House"), None);
    assert!(!bench.file(file).exists());
}

#[test]
fn a_replacement_package_cannot_receive_an_entry_or_its_undo() {
    let path = "Rules/Oath.md";
    let ready = || {
        let mut bench = Bench::new(&["Ash"]);
        bench.campaigns.choose(None);
        bench.frame();
        assert_eq!(bench.campaigns.active_id(), None);
        let owner = OwnerKey::Package(bench.module.id);
        bench.library.open_new_entry();
        bench.library.edit_new_entry(|form| {
            form.set_kind("rule");
            form.name = "Oath".into();
            form.destination = Some(owner);
        });
        assert_eq!(bench.library.new_entry.path(), path);
        assert_eq!(bench.library.create_blocked(&bench.campaigns), None);
        (bench, owner)
    };
    let (mut bench, owner) = ready();
    let original = bench.read("Package.md");
    let other = note_text("Winter", "package", Some("winter"));
    bench.write("Package.md", &other);
    let before = bench.files();
    bench.library.create_entry(&bench.campaigns);
    assert_eq!(bench.files(), before, "Create wrote into Winter");
    let why = bench.refusal().unwrap();
    assert!(
        why.contains("Test") && why.contains("Winter") && why.contains("Package.md"),
        "{why}"
    );
    assert_eq!(bench.library.new_entry.name, "Oath");
    assert!(bench.library.form == Form::Entry);
    bench.write("Package.md", &original);
    bench.library.create_entry(&bench.campaigns);
    bench.frame();
    assert!(bench.file(path).exists());
    let label = "Undo create Oath in Test/Rules";
    bench.write("Package.md", &other);
    let before = bench.files();
    assert!(bench.undo(label).is_some_and(|why| why.contains("Winter")));
    assert_eq!(bench.files(), before);
    assert!(
        bench
            .library
            .plan_delete(bench.at("Ash.md"))
            .is_err_and(|why| why.contains("Winter"))
    );
    let words = bench.draft("Ash.md", "My revision.");
    bench.library.save();
    assert_eq!(bench.library.draft_text(), words);
    assert!(
        bench
            .library
            .failure()
            .is_some_and(|why| why.contains("Winter"))
    );
    assert_eq!(bench.files(), before);
    bench.write("Package.md", &original);
    bench.library.save();
    bench.frame();
    assert_eq!(bench.read("Ash.md"), words);
    assert_eq!(bench.undo(label), None);
    assert!(!bench.file(path).exists());
    assert_eq!(bench.read("Ash.md"), words);
    bench.write("Package.md", &other);
    bench.watch();
    assert_eq!(
        bench.library.loaded.as_ref().unwrap().file(owner, "Ash.md"),
        None
    );

    // A fault in the package file alone must not stop work on its entries.
    let changes: [(&str, Outside); 3] = [
        ("same ID", |b| {
            b.write(
                "Package (conflict).md",
                b.read("Package.md") + "Sync copy.\n",
            );
        }),
        ("damaged", |b| b.write("Package.md", BROKEN)),
        ("missing", |b| {
            fs::remove_file(b.file("Package.md")).unwrap()
        }),
    ];
    for (case, change) in changes {
        let (mut bench, _) = ready();
        bench.library.create_entry(&bench.campaigns);
        bench.frame();
        assert!(bench.file(path).exists());
        let words = bench.draft("Ash.md", "My revision.");
        change(&bench);
        let mut expected = bench.files();
        bench.library.save();
        bench.frame();
        expected.insert(bench.file("Ash.md"), words.into_bytes());
        assert_eq!(bench.files(), expected, "Save Ash with {case}");
        assert_eq!(bench.undo(label), None, "Undo Oath with {case}");
        expected.remove(&bench.file(path));
        assert_eq!(
            bench.files(),
            expected,
            "Undo must remove only Oath with {case}"
        );
        assert_eq!(bench.library.draft_text(), bench.read("Ash.md"));
    }
}

#[test]
fn a_package_entry_and_its_undo_stay_out_of_a_synced_campaign() {
    let mut bench = Bench::new(&[]);
    let destination = OwnerKey::Package(bench.module.id);
    bench.library.open_new_entry();
    bench.library.edit_new_entry(|form| {
        form.set_kind("rule");
        form.set_folder("House/Rules");
        form.name = "Oath".into();
        form.destination = Some(destination);
    });
    let path = "House/Rules/Oath.md";
    let game = bench.sync_campaign_into_package("House/Game.md");
    let before = bench.files();
    bench.library.create_entry(&bench.campaigns);
    assert!(bench.files() == before, "a new entry went into a campaign");
    assert!(bench.refusal().is_some_and(|why| why.contains(path)));
    assert_eq!(bench.library.new_entry.name, "Oath");
    fs::remove_file(game).unwrap();
    bench.library.create_entry(&bench.campaigns);
    assert!(bench.file(path).exists());
    let manifest = bench.campaign.path.join("Campaign.md");
    assert_ne!(
        fs::read(&manifest).unwrap(),
        before[&manifest],
        "creation also chose the entry"
    );
    bench.refuses_protected_undo("Undo create Oath in Test/House/Rules", path);
    bench.undo_package_after_sync("Undo create Oath in Test/House/Rules", path);
    assert!(!bench.file(path).exists());
}

#[test]
fn an_entry_of_a_package_is_deleted_and_comes_back() {
    use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};

    let mut bench = Bench::new(&["Ash", "Birch"]);
    bench.write("Birch.md", rule("Birch") + "See [[Ash]].\n");
    let needs = vec![note_id(&bench.read("Ash.md")).unwrap().to_string()].into();
    let needs = [("splat_requires", Some(needs))];
    for name in ["Bridge", "Shrine"] {
        let text = patch_fields(&rule(name), &needs).unwrap();
        bench.write(&format!("{name}.md"), text);
    }
    bench.watch();
    let ash = bench.at("Ash.md");
    bench.library.choose(ash, &bench.campaigns);
    bench.frame();
    let before = bench.files();
    let game = bench.sync_campaign_into_package("Game.md");
    let synced = bench.files();
    let walks = content::work::folders_walked();
    let refused = bench.library.delete(bench.at("Ash.md"));
    assert!(
        bench.files() == synced,
        "Delete removed another campaign’s entry"
    );
    assert!(refused.is_err_and(|why| why.contains("Ash.md")));
    assert_eq!(content::work::folders_walked(), walks);
    fs::remove_file(game).unwrap();
    let data = tempfile::tempdir().unwrap();
    let trashed = data.path().join("Trash/files/Ash.md");
    let ash = bench.read("Ash.md");
    set_test_trash(TestTrash {
        data: Some(data.path().to_owned()),
        top: None,
    });
    assert_eq!(bench.library.delete(bench.at("Ash.md")), Ok(()));
    set_test_trash(TestTrash::default());
    assert_eq!(fs::read_to_string(&trashed).ok(), Some(ash));
    let words = "Deleted “Ash” from Test/Ash.md. Bridge and Shrine now need a missing entry. \
        Links to it in Birch now lead nowhere. Marches chose it.";
    let newest = bench.library.acts.newest_first().next();
    assert_eq!(newest.map(|act| act.words.clone()).as_deref(), Some(words));
    assert!(!bench.file("Ash.md").exists());
    bench.frame();
    // A package that is not in Splat now gets no file back.
    let module = bench.module.clone();
    bench.campaigns.unregister_module(&module).unwrap();
    bench.frame();
    assert!(bench.undo("Undo delete Ash · Test/Ash.md").is_some());
    assert!(!bench.file("Ash.md").exists());
    bench.campaigns.register_module(module).unwrap();
    bench.frame();
    bench.undo_package_after_sync("Undo delete Ash · Test/Ash.md", "Ash.md");
    assert!(!trashed.exists());
    assert_eq!(bench.files(), before);
    assert_eq!(bench.library.open_name(), Some("Ash"));

    // An alias can keep the link alive without supplying the required id.
    let other = bench.campaign.path.join("Own elm.md");
    let elm = note_text("Elm", "world", None).replacen("---\n", "---\naliases: [aSH]\n", 1);
    fs::write(&other, elm).unwrap();
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    assert_eq!(bench.library.delete(bench.at("Ash.md")), Ok(()));
    let index = splat_content_ui::lookup::ContentIndex::load(&[], Some(&bench.campaign)).unwrap();
    let target = index.resolve_link("Ash", None);
    assert!(
        matches!(target, splat_content_ui::world::Go::Item(at, _) if index.items[at].entry.name == "Elm")
    );
    let kept = words.replace(" Links to it in Birch now lead nowhere.", "");
    let newest = bench.library.acts.newest_first().next().unwrap();
    assert_eq!(newest.words, kept);
    bench.frame();
    assert_eq!(bench.undo("Undo delete Ash · Test/Ash.md"), None);
    fs::remove_file(other).unwrap();

    // The second deletion can leave no namesake in the list. Both results still need a path.
    let east = "East/Guard.md";
    let west = "West/Guard.md";
    let first = rule("Guard");
    let second = rule("Guard");
    assert_ne!(first, second);
    bench.write(east, &first);
    bench.write(west, &second);
    bench.watch();
    for path in [east, west] {
        bench.draft(path, "A different patrol.");
        bench.library.discard();
        let label = format!("Undo discard of Guard · Test/{path}");
        assert!(bench.undos().contains(&label.as_str()), "{label}");
    }
    for path in [east, west] {
        bench.library.delete(bench.at(path)).unwrap();
        bench.frame();
        assert!(!bench.file(path).exists());
    }
    for path in [east, west] {
        let label = format!("Undo delete Guard · Test/{path}");
        assert!(
            bench.library.acts.newest_first().any(|act| {
                act.words.contains(&format!("Test/{path}"))
                    && act.undo.as_deref() == Some(label.as_str())
            }),
            "{label}"
        );
    }
    assert_eq!(bench.undo("Undo delete Guard · Test/East/Guard.md"), None);
    assert_eq!(bench.read(east), first);
    assert!(!bench.file(west).exists());
    assert_eq!(bench.undo("Undo delete Guard · Test/West/Guard.md"), None);
    assert_eq!(bench.read(west), second);

    // Another entry of the name takes the links.
    fs::write(bench.campaign.path.join("Own ash.md"), rule("Ash")).unwrap();
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    assert_eq!(bench.library.delete(bench.at("Ash.md")), Ok(()));
    let newest = bench.library.acts.newest_first().next();
    assert_eq!(newest.map(|act| act.words.clone()), Some(kept));
}

#[test]
fn a_rename_updates_the_links_that_still_are_as_read() {
    let mut bench = Bench::new(&["Watch", "Pier", "Road", "Ash"]);
    for name in ["Pier.md", "Road.md"] {
        bench.write(name, bench.read(name) + "See [[Watch#Gate|the gate]].\n");
    }
    bench.watch();
    bench.rename("Watch.md", "Watch", "Ward");
    let offer = |bench: &Bench| {
        let act = bench.library.acts.newest_first().next().unwrap();
        act.offers.first().map(|(label, _)| label.clone())
    };
    assert_eq!(offer(&bench).as_deref(), Some("Update links"));
    bench.frame();
    let (pier, road) = (bench.read("Pier.md"), bench.read("Road.md"));
    for (open, shown) in [("Ash.md", 0), ("Watch.md", 1)] {
        bench.open(open);
        let library = &bench.library;
        let acts = library.acts.shown(|owner| library.shows_act(owner));
        assert_eq!(acts.count(), shown, "the offer shows with its entry");
    }

    // A note with an unsaved edit gets no other words in its file.
    bench.draft("Pier.md", "Mine.");
    bench.open("Watch.md");
    bench.press_offer();
    assert!(bench.refusal().unwrap().contains("“Pier”"));
    assert_eq!(
        (bench.read("Pier.md"), bench.read("Road.md")),
        (pier.clone(), road.clone())
    );
    bench.open("Pier.md");
    bench.library.edit_draft(&pier);
    bench.open("Watch.md");

    // The renamed entry is another one now.
    let ward = bench.read("Watch.md");
    bench.write("Watch.md", ward.clone() + "Outside.");
    let files = bench.files();
    bench.press_offer();
    assert!(bench.refusal().is_some());
    assert_eq!(bench.files(), files);
    bench.write("Watch.md", &ward);
    let refusal = bench.library.acts.newest_first().next().unwrap().id;
    bench.library.acts.dismiss(refusal);

    // A sync brought another entry with the old name.
    bench.write("Den/Watch.md", rule("Watch"));
    bench.watch();
    let files = bench.files();
    bench.press_offer();
    let why = bench.refusal().unwrap_or_default();
    assert!(why.contains("Watch.md or Den/Watch.md"), "{why}");
    assert_eq!(bench.files(), files);
    fs::remove_file(bench.file("Den/Watch.md")).unwrap();
    bench.watch();
    let refusal = bench.library.acts.newest_first().next().unwrap().id;
    bench.library.acts.dismiss(refusal);

    // A draft of a note whose link gets no other words is in the way of neither the act nor its Undo.
    let post = format!("See [[{}|the post]].\n", note_id(&ward).unwrap());
    bench.write("Ash.md", bench.read("Ash.md") + &post);
    bench.watch();
    let ash = bench.read("Ash.md");
    bench.draft("Ash.md", "Mine.");
    bench.open("Watch.md");
    bench.write("Road.md", "Outside words.");
    bench.press_offer();
    assert_eq!(bench.read("Pier.md"), pier.replace("[[Watch#", "[[Ward#"));
    assert_eq!(bench.read("Road.md"), "Outside words.");
    let warning = {
        let mut acts = bench.library.acts.newest_first();
        let kept = acts.next().unwrap();
        assert!(matches!(kept.attention, Some(design::Tone::Warning)));
        assert!(kept.words.contains("Road.md"), "{}", kept.words);
        assert!(kept.undo.is_none());
        let updated = acts.next().unwrap();
        assert_eq!(updated.words, "Links in 1 note now say “Ward”.");
        assert_eq!(updated.undo.as_deref(), Some("Undo link update to Ward"));
        kept.id
    };
    bench.library.acts.dismiss(warning);
    assert_eq!(bench.undos(), ["Undo link update to Ward"]);
    bench.write("Road.md", &road);
    bench.frame();
    let linked = bench.read("Pier.md");
    bench.draft("Pier.md", "Mine.");
    bench.open("Watch.md");
    let refused = bench.undo("Undo link update to Ward").unwrap();
    assert!(refused.contains("“Pier”"), "{refused}");
    assert_eq!(bench.read("Pier.md"), linked);
    bench.open("Pier.md");
    bench.library.edit_draft(&linked);
    bench.open("Watch.md");
    assert_eq!(bench.undo("Undo link update to Ward"), None);
    assert_eq!(bench.read("Pier.md"), pier);
    bench.open("Ash.md");
    bench.library.edit_draft(&ash);
    bench.open("Watch.md");

    bench.frame();
    bench.press_offer();
    bench.frame();
    bench.write("Pier.md", "Newer words.");
    assert_eq!(bench.undo("Undo link update to Ward"), None);
    assert_eq!(bench.read("Pier.md"), "Newer words.");
    assert_eq!(bench.read("Road.md"), road);
    let mut acts = bench.library.acts.newest_first();
    assert!(acts.any(|act| act.words.contains("Pier.md")), "it is named");
    drop(acts);
    // The links changed since the offer: the press counts them again.
    bench.write("Road.md", "No link.");
    bench.watch();
    bench.press_offer();
    let act = bench.library.acts.newest_first().next().unwrap();
    assert_eq!(act.words, "No note links to “Watch” now.");
    assert!(act.offers.is_empty());

    // A second entry or file with the old or the new name: no one can say what a link means.
    let loaded = bench.library.loaded.as_ref().unwrap();
    let at = bench.at("Watch.md");
    let other = |loaded: &Loaded, at, new| {
        let other = loaded.also_named(at, "Watch", new);
        other.map(|note| note.path.clone())
    };
    assert_eq!(other(loaded, at, "Ward"), None);
    assert_eq!(other(loaded, at, "Ash").as_deref(), Some("Ash.md"));
    for path in ["Den/WATCH.md", "Den/Ward.md"] {
        bench.write(path, rule("Other"));
        bench.watch();
        let loaded = bench.library.loaded.as_ref().unwrap();
        let at = bench.at("Watch.md");
        assert_eq!(other(loaded, at, "Ward").as_deref(), Some(path));
        fs::remove_file(bench.file(path)).unwrap();
    }
    // YAML writes an apostrophe two times in such a property.
    bench.write(
        "Road.md",
        road.replacen("---\n", "---\nhint: 50%% off\nby: '[[Smith''s Oath]]'\n", 1),
    );
    bench.write("Ash.md", rule("Smith's Oath"));
    bench.watch();
    let loaded = bench.library.loaded.as_ref().unwrap();
    assert_eq!(loaded.linking(bench.at("Ash.md"), "Smith's Oath").len(), 1);
    assert_eq!(loaded.users_of(bench.at("Ash.md")).links, ["Road"]);

    // A path leads to the file from the folder of the note, or from the top.
    let file = "Creatures/Großer Röt.md";
    let coded = "Creatures/Gro%C3%9Fer%20R%C3%B6t.md";
    bench.write(file, rule("Röt"));
    bench.write("Lair/Creatures/Großer Röt.md", rule("Another"));
    let links = [
        ("Top.md", format!("[Röt]({coded}#Bite) [the red]({coded})")),
        ("Top angled.md", format!("[Röt](<{file}>)")),
        (
            "Den/Sub.md",
            format!("[Röt]({coded}) and [Röt][r].\n\n[r]: ../{coded}"),
        ),
        ("Den/Wiki.md", "[[../creatures/großer röt|Röt]]".to_owned()),
    ];
    // From here, the path leads to another file.
    let lair = rule("Lair") + &format!("See [Röt]({coded}).\n");
    bench.write("Lair/Lair.md", &lair);
    // The campaign has no such file.
    let away = bench.campaign.path.join("Away.md");
    let far = rule("Away") + "See [[../Creatures/Großer Röt|Röt]].\n";
    fs::write(&away, &far).unwrap();
    // This folder of the campaign has its own file at the path, so the path leads to that one.
    let sub = bench.campaign.path.join("Sub/By path.md");
    let own = sub.with_file_name("Creatures/Großer Röt.md");
    outside::create(&own, rule("Their own")).unwrap();
    let theirs = rule("By path") + &format!("See [Röt]({coded}).\n");
    fs::write(&sub, &theirs).unwrap();
    let links = links.map(|(path, words)| (path, rule(path) + &words + "\n"));
    for (path, text) in &links {
        bench.write(path, text);
    }
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    bench.rename(file, "Röt", "Red Wyrm");
    bench.frame();
    bench.press_offer();
    for (path, text) in &links {
        let text = text.replace("[Röt]", "[Red Wyrm]");
        let text = text.replace("|Röt]", "|Red Wyrm]");
        assert_eq!(bench.read(path), text);
    }
    assert_eq!(bench.read("Lair/Lair.md"), lair);
    assert_eq!(fs::read_to_string(&away).unwrap(), far);
    assert_eq!(fs::read_to_string(&sub).unwrap(), theirs);
    bench.frame();
    assert_eq!(bench.undo("Undo link update to Red Wyrm"), None);
    for (path, text) in &links {
        assert_eq!(bench.read(path), *text);
    }

    // An encounter names a creature by its file or its key, with the name as the words of the link.
    let wolf = note_text("Wolf", "creature", None);
    let key = ("splat_key", Some("test:creatures/wolf".into()));
    bench.write("Den/Grim.md", patch_fields(&wolf, &[key]).unwrap());
    let fight = |name: &str, id: u8, link: &str, prose: &str| {
        let front = format!(
            "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-00000000000{id}\nsplat_kind: encounter\nsplat_name: {name}\n---\n\n"
        );
        let head = "| Side | Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- | --- |\n";
        let rows = ["Wolf", "The old Wolf"]
            .map(|words| format!("| enemies | 1 | {} | | | |\n", link.replace('@', words)));
        let path = bench.campaign.path.join(format!("{name}.md"));
        let text = format!("{front}{prose}\n\n## Roster\n\n{head}{}", rows.concat());
        fs::write(&path, &text).unwrap();
        (path, text)
    };
    let (bridge, by_file) = fight("Bridge", 1, "[[Den/Grim\\|@]]", "By [[Wolf]].");
    let (ford, by_key) = fight("Ford", 2, "[@](splat:test:creatures/wolf)", "Rain.");
    // `Copy to…` writes a link by the id.
    let id = note_id(&wolf).unwrap();
    let see = format!("See [[{id}|Wolf]].");
    let (glade, by_id) = fight("Glade", 3, &format!("[[{id}\\|@]]"), &see);
    let path = "House/Shelter.md";
    let shelter = bench.campaign.path.join(path);
    let linked = rule("Shelter") + &see;
    outside::create(&shelter, &linked).unwrap();
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    bench.rename("Den/Grim.md", "Wolf", "Hound");
    bench.frame();
    bench.refuses_after_sync(path, Bench::press_offer);
    bench.press_offer();
    let read = |path: &Path| fs::read_to_string(path).unwrap();
    assert_eq!(read(&bridge), by_file.replace("|Wolf]]", "|Hound]]"));
    assert_eq!(read(&ford), by_key.replace("[Wolf](", "[Hound]("));
    assert_eq!(read(&glade), by_id.replace("|Wolf]]", "|Hound]]"));
    assert_eq!(read(&shelter), linked.replace("|Wolf]]", "|Hound]]"));
    // The book has a Wolf too, so a link by the name alone stays.
    let stays = "A link by the name “Wolf” stays";
    let mut acts = bench.library.acts.newest_first();
    assert!(acts.any(|act| act.words.starts_with(stays)));
    drop(acts);
    bench.frame();
    assert_eq!(bench.undo("Undo link update to Hound"), None);
    assert_eq!((read(&bridge), read(&ford)), (by_file, by_key));
    assert_eq!(read(&glade), by_id);
    assert_eq!(read(&shelter), linked);
    // At the top of the folder a file is a name. When another file has it, the link can mean both.
    let see = |file: &str, words: &str| {
        rule(&format!("On {file}")) + &format!("See [[{file}|{words}]].\n")
    };
    for (file, old, other) in [("Moss", "Fern", false), ("Reed", "Sedge", true)] {
        let path = format!("{file}.md");
        bench.write(&path, rule(old));
        bench.write(&format!("See {path}"), see(file, old));
        if other {
            bench.write(&format!("Den/{path}"), rule("Another"));
        }
        bench.watch();
        bench.rename(&path, old, "Vine");
        let offer = format!("Change links from “{old}” to “Vine”.");
        let mut acts = bench.library.acts.newest_first();
        assert_eq!(acts.any(|act| act.words == offer), !other, "{path}");
        drop(acts);
        fs::remove_file(bench.file(&path)).unwrap();
    }
}

#[test]
fn library_checks_every_registered_copy_before_separating_a_campaign_note() {
    let mut bench = Bench::new(&[]);
    let note = note_text("Watch", "world", None);
    let source = bench.campaign.path.join("Watch.md");
    outside::create(&source, &note).unwrap();
    for path in ["Watch.md", "More/Watch.md"] {
        bench.write(path, &note);
    }
    bench.watch();
    bench.open("More/Watch.md");
    let repairs = bench.library.repairs();
    assert_eq!(repairs.len(), 3);
    for choice in repairs.iter() {
        assert_eq!(choice.files, 3);
        assert_eq!(
            choice.help.as_deref(),
            Some("2 files will still share the ID.")
        );
    }
    let local = repairs
        .iter()
        .find(|choice| choice.copies[0].0.root() == bench.campaign.path)
        .unwrap();
    bench.write("More/Watch.md", note.replace("Watch", "Gate"));
    let changed = bench.files();
    bench.library.separate(local, &bench.campaigns);
    assert!(bench.refusal().unwrap().contains("More/Watch.md"));
    assert_eq!(bench.files(), changed);
    bench.write("More/Watch.md", &note);
    let before = bench.files();
    bench.library.separate(local, &bench.campaigns);
    assert_ne!(
        note_id(&fs::read_to_string(&source).unwrap()),
        note_id(&note)
    );
    assert_eq!(bench.read("Watch.md"), note);
    assert_eq!(bench.read("More/Watch.md"), note);
    assert_eq!(bench.undo("Undo separate entry"), None);
    assert_eq!(bench.files(), before);
}

#[test]
fn library_names_the_roster_that_will_need_a_replacement() {
    let mut bench = Bench::new(&[]);
    let text = note_text("Night Watch", "creature", None);
    let id = note_id(&text).unwrap();
    let rule = patch_fields(&rule("Gate"), &[("splat_id", Some(id.to_string().into()))]).unwrap();
    let meet = Uuid::new_v4();
    let fields = format!(
        "splat_id: {meet}\nsplat_kind: encounter\nsplat_name: Patrol\nsplat_encounter: {{roster: [{{key: actor_one, creature: {{id: {id}}}, side: enemies, controller: {{kind: manual, role: gm}}}}]}}\n"
    );
    let fight = content::formats::fixture("Patrol.md", &fields, "").unwrap();
    let sentries = format!(
        "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter\nsplat_name: Sentries\n---\n\n## Roster\n\n\
         | Side | Count | Creature | Name | Changes | Note |\n\
         | --- | --- | --- | --- | --- | --- |\n\
         | enemies | 1 | [[Goblin Warrior]] | | | |\n\
         | enemies | 1 | [[Watch]] %% splat id={id} %% | | | |\n",
        Uuid::new_v4()
    );
    for (path, words) in [
        ("Watch.md", &text),
        ("Gate.md", &rule),
        ("Patrol.md", &fight),
        ("Sentries.md", &sentries),
    ] {
        outside::create(bench.campaign.path.join(path), words).unwrap();
    }
    bench.watch();
    bench.open("Watch.md");
    let choices = bench.library.repairs();
    let help = |path: &str| {
        choices
            .iter()
            .find(|choice| choice.target == path)
            .unwrap()
            .help
            .as_deref()
            .unwrap()
    };
    let warning = help("Watch.md");
    assert!(
        warning.contains("Gate.md") && warning.contains("Patrol") && warning.contains("Replace"),
        "{warning}"
    );
    let safe = help("Gate.md");
    assert!(
        safe.contains("Watch.md") && safe.contains("Patrol") && !safe.contains("Replace"),
        "{safe}"
    );
    for help in [warning, safe] {
        assert!(help.contains("Sentries"), "{help}");
    }
    let repair = choices
        .iter()
        .find(|choice| choice.target == "Watch.md")
        .unwrap();
    let before = bench.files();
    bench.library.separate(repair, &bench.campaigns);
    let now = fs::read_to_string(bench.campaign.path.join("Watch.md")).unwrap();
    let separated = note_id(&now).unwrap();
    assert_ne!(separated, id);
    bench.roster_holds("Undo separate entry", separated);
    assert_eq!(bench.undo("Undo separate entry"), None);
    assert_eq!(bench.files(), before);
}

#[test]
fn two_files_with_one_id_become_two_entries() {
    let mut bench = Bench::new(&["Wolf", "Ash"]);
    let text = bench.read("Wolf.md");
    bench.write("Den/Wolf.md", text.clone() + "Variant.\n");
    bench.watch();
    let choices = CampaignDocument::load(&bench.campaign).unwrap();
    let catalogue = Catalogue::load(bench.campaigns.modules(), Some(&choices.campaign));
    let (id, catalogue) = (note_id(&text).unwrap(), catalogue.unwrap());
    assert!(!catalogue.entries.contains_key(&id), "neither file is used");
    let ash = note_id(&bench.read("Ash.md")).unwrap();
    assert!(catalogue.entries.contains_key(&ash), "the others work");

    // A save of one file leaves the other.
    let draft = bench.draft("Wolf.md", "My words.");
    bench.library.save();
    assert_eq!(bench.read("Wolf.md"), draft);
    let copy = bench.read("Den/Wolf.md");
    assert_eq!(copy, text + "Variant.\n");

    bench.open("Den/Wolf.md");
    let repairs = bench.library.repairs();
    let ours =
        |repair: &&Repair| repair.copies.len() == 1 && repair.copies[0].0.path() == "Den/Wolf.md";
    let repair = repairs.iter().find(ours).unwrap();
    fs::remove_file(bench.file("Wolf.md")).unwrap();
    bench.library.separate(repair, &bench.campaigns);
    assert_eq!(bench.read("Den/Wolf.md"), copy, "this file now owns the ID");
    assert!(bench.refusal().unwrap().contains("Wolf.md"));
    bench.write("Wolf.md", &draft);
    let newer = copy.clone() + "Outside.\n";
    bench.write("Den/Wolf.md", &newer);
    bench.library.separate(repair, &bench.campaigns);
    assert!(bench.refusal().is_some(), "not the file that the DM saw");
    assert_eq!(bench.read("Den/Wolf.md"), newer);
    bench.write("Den/Wolf.md", &copy);
    bench.draft("Den/Wolf.md", "Mine.");
    bench.open("Ash.md");
    bench.library.separate(repair, &bench.campaigns);
    assert!(bench.refusal().unwrap().contains("“Wolf”"), "a draft waits");
    assert_eq!(bench.read("Den/Wolf.md"), copy);
    bench.open("Den/Wolf.md");
    bench.library.edit_draft(&copy);

    bench.library.separate(repair, &bench.campaigns);
    let words = &bench.library.acts.newest_first().next().unwrap().words;
    assert_eq!(words, "Den/Wolf.md is now a separate entry.");
    let separate = bench.read("Den/Wolf.md");
    assert_ne!(note_id(&separate), Some(id));
    assert!(separate.ends_with("Variant.\n"));
    assert_eq!(bench.read("Wolf.md"), draft);
    assert_eq!(bench.undo("Undo separate entry"), None);
    assert_eq!(bench.read("Den/Wolf.md"), copy);
    let commented = copy.replace("splat_kind: rule", "splat_kind: rule # Check at dusk.");
    assert_ne!(commented, copy);
    bench.write("Den/Wolf.md", &commented);
    bench.library.separate(repair, &bench.campaigns);
    let separated = bench.read("Den/Wolf.md");
    assert_ne!(note_id(&separated).unwrap(), id);
    assert!(separated.contains("rule # Check at dusk."));
    assert_eq!(bench.undo("Undo separate entry"), None);
    assert_eq!(bench.read("Den/Wolf.md"), commented);
    bench.write("Den/Wolf.md", &copy);
    bench.library.separate(repair, &bench.campaigns);
    bench.write("Den/Wolf.md", &newer);
    assert!(bench.undo("Undo separate entry").is_some());
    assert_eq!(bench.read("Den/Wolf.md"), newer);
    fs::remove_file(bench.file("Den/Wolf.md")).unwrap();

    // A copied folder: one press for all its files, and the links between them follow.
    let den = create_module(&bench.dir.path().join("den"), "Den", "den").unwrap();
    bench.campaigns.register_module(den.clone()).unwrap();
    let needs = serde_yaml_ng::from_str("['[[Wolf]]']").unwrap();
    let ash = patch_fields(&bench.read("Ash.md"), &[("splat_requires", Some(needs))]);
    bench.write("Ash.md", ash.unwrap());
    for name in ["Ash.md", "Wolf.md"] {
        fs::copy(bench.file(name), den.path.join(name)).unwrap();
    }
    bench.watch();
    let files = bench.files();
    bench.open("Wolf.md");
    let repairs = bench.library.repairs();
    let all = "Make all 2 files in den/ separate entries";
    let repair = repairs.iter().find(|repair| repair.label == all).unwrap();
    let original = bench.read("Ash.md");
    bench.write("Ash.md", rule("Another entry"));
    let changed = bench.files();
    bench.library.separate(repair, &bench.campaigns);
    assert_eq!(
        bench.files(),
        changed,
        "the whole folder waits for the new choice"
    );
    assert!(bench.refusal().unwrap().contains("Ash.md"));
    bench.write("Ash.md", &original);
    bench.library.separate(repair, &bench.campaigns);
    let read = |name: &str| fs::read_to_string(den.path.join(name)).unwrap();
    let wolf = note_id(&read("Wolf.md")).unwrap().to_string();
    assert_ne!(wolf, id.to_string());
    assert!(read("Ash.md").contains(&wolf), "{}", read("Ash.md"));
    bench.frame();
    assert!(bench.library.repairs().is_empty());
    let mut notes = bench.library.loaded.as_ref().unwrap().notes.iter();
    let in_den = |note: &Note| note.owner.package_id() == Some(den.id) && note.path == "Ash.md";
    let copied = notes.position(in_den).unwrap();
    bench.library.press(copied);
    bench.library.set_source(true);
    let saved = bench.library.draft_text().to_owned();
    bench.library.edit_draft(&format!("{saved}Mine.\n"));
    bench.open("Ash.md");
    let refused = bench.undo("Undo separate entry").unwrap();
    assert!(refused.contains("“Ash”"), "{refused}");
    assert_eq!(read("Ash.md"), saved);
    bench.library.press(copied);
    bench.library.edit_draft(&saved);
    bench.open("Ash.md");
    assert_eq!(bench.undo("Undo separate entry"), None);
    assert_eq!(bench.files(), files);

    // One private copy changes campaign. The other copy must keep its ID too.
    let path = "House/Wolf.md";
    let local = bench.campaign.path.join("Ash.md");
    let nested = bench.campaign.path.join(path);
    outside::create(&local, bench.read("Ash.md")).unwrap();
    outside::create(&nested, bench.read("Wolf.md")).unwrap();
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    bench.open(path);
    let repairs = bench.library.repairs();
    let all = "Make all 2 files in campaign/ separate entries";
    let repair = repairs.iter().find(|repair| repair.label == all).unwrap();
    let files = bench.files();
    bench.refuses_after_sync(path, |b| b.library.separate(repair, &b.campaigns));
    bench.library.separate(repair, &bench.campaigns);
    for (file, original) in [(local, "Ash.md"), (nested, "Wolf.md")] {
        let new = note_id(&fs::read_to_string(file).unwrap()).unwrap();
        assert_ne!(new, note_id(&bench.read(original)).unwrap());
    }
    assert_eq!(bench.undo("Undo separate entry"), None);
    assert_eq!(bench.files(), files);

    // After separating the open entry the reader offers the two that still share its ID.
    let mut bench = Bench::new(&["Wolf"]);
    let text = bench.read("Wolf.md");
    for file in ["North/Wolf.md", "South/Wolf.md"] {
        bench.write(file, &text);
    }
    bench.watch();
    bench.open("North/Wolf.md");
    let repairs = bench.library.repairs();
    assert_eq!(repairs.len(), 3);
    for repair in repairs.iter() {
        assert_eq!(
            repair.help.as_deref(),
            Some("2 files will still share the ID.")
        );
    }
    let repair = repairs
        .iter()
        .find(|r| r.label == "Make North/Wolf.md a separate entry")
        .unwrap();
    bench.library.separate(repair, &bench.campaigns);
    bench.frame();
    assert_eq!(bench.library.repairs().len(), 2);
    assert_ne!(note_id(&bench.read("North/Wolf.md")), note_id(&text));
    assert_eq!(bench.read("South/Wolf.md"), text);
    assert_eq!(bench.read("Wolf.md"), text);

    // A key alone can put two different IDs in the same question.
    let mut bench = Bench::new(&["Wolf", "Bear"]);
    let keyed =
        |text: &str| patch_fields(text, &[("splat_key", Some("test:beast".into()))]).unwrap();
    let wolf = keyed(&bench.read("Wolf.md"));
    let bear = keyed(&bench.read("Bear.md"));
    bench.write("Wolf.md", &wolf);
    bench.write("Bear.md", &bear);
    bench.watch();
    bench.open("Wolf.md");
    let choices = bench.library.repairs();
    let repair = choices
        .iter()
        .find(|repair| repair.label == "Make Wolf.md a separate entry")
        .unwrap();
    assert_eq!(repair.help.as_deref(), Some("Bear.md keeps the key."));
    bench.write("Bear.md", bear.replace("test:beast", "test:bear"));
    bench.library.separate(repair, &bench.campaigns);
    assert_eq!(bench.read("Wolf.md"), wolf);
    assert!(bench.refusal().unwrap().contains("Bear.md"));
    bench.write("Bear.md", &bear);
    bench.library.separate(repair, &bench.campaigns);
    let changed = Entry::parse("Wolf.md", &bench.read("Wolf.md")).unwrap();
    assert_eq!(changed.key, None);
    assert_ne!(Some(changed.id), note_id(&wolf));
    assert_eq!(bench.read("Bear.md"), bear);
}

#[test]
fn copied_packages_keep_their_folders_in_recent_actions() {
    let mut bench = Bench::new(&[]);
    let original = bench.read("Package.md");
    let mut copies = Vec::new();
    for folder in ["North", "South"] {
        let copy = bench.dir.path().join(folder);
        let manifest = copy.join("Package.md");
        outside::create(&manifest, &original).unwrap();
        bench.library.open_package_form(PackageFocus::Folder);
        bench.library.set_package_path(&copy.display().to_string());
        bench.library.add_package_folder(&mut bench.campaigns);
        bench.library.package.copy_not_used = true;
        bench.library.register_copied_package(&mut bench.campaigns);
        bench.frame();
        assert_eq!(local_module(&copy).unwrap().name, "Test copy");
        copies.push(manifest);
    }
    assert_eq!(bench.campaigns.modules().len(), 3);
    for folder in ["North", "South"] {
        let label = format!("Undo add Test copy in {folder}/");
        let mut acts = bench.library.acts.newest_first();
        let act = acts
            .find(|act| act.undo.as_ref() == Some(&label))
            .expect("each Undo names its folder");
        assert!(act.words.contains(&format!("“Test copy” in {folder}/")));
        assert_eq!(
            act.offers[0].0,
            format!("Use the copy in encounters · {folder}/")
        );
    }
    let south = fs::read(&copies[1]).unwrap();
    assert_eq!(bench.undo("Undo add Test copy in North/"), None);
    assert_eq!(fs::read_to_string(&copies[0]).unwrap(), original);
    assert_eq!(fs::read(&copies[1]).unwrap(), south);
    assert_eq!(bench.undo("Undo add Test copy in South/"), None);
    assert_eq!(fs::read_to_string(&copies[1]).unwrap(), original);
}

#[test]
fn adding_a_copy_checks_the_package_seen_before_naming_it() {
    for recover in [false, true] {
        for change in ["prose", "name", "identity", "folder"] {
            let mut bench = Bench::new(&["Ash"]);
            let root = bench.dir.path().join("copy");
            let chosen = bench.dir.path().join("chosen");
            let file = root.join("Package.md");
            // The copy already has a different name from the registered original.
            let original = bench.read("Package.md");
            let seen = original.replace("Test", "Local");
            outside::create(&file, &seen).unwrap();
            fs::copy(bench.file("Ash.md"), root.join("Ash.md")).unwrap();
            std::os::unix::fs::symlink(&root, &chosen).unwrap();
            bench.library.open_package_form(PackageFocus::Folder);
            bench.library.set_package_path(&chosen.to_string_lossy());
            bench.library.add_package_folder(&mut bench.campaigns);
            let source = local_module(&root).unwrap();
            assert_eq!(source.name, "Local");
            assert_eq!(bench.library.package.copy.as_ref(), Some(&source));
            bench.library.package.naming = true;
            bench.library.package.copy_name = "My copy".into();
            assert!(!bench.library.package.copy_not_used);
            bench.library.package.copy_not_used = change != "prose";
            let sync = |_: &Bench| match change {
                "prose" => fs::write(&file, format!("{seen}\nKeep these words.\n")).unwrap(),
                "name" => fs::write(&file, &original).unwrap(),
                "identity" => {
                    let other = seen.replace(&source.id.to_string(), &Uuid::new_v4().to_string());
                    fs::write(&file, other).unwrap();
                }
                _ => {
                    let other = root.with_file_name("other");
                    outside::create(other.join("Package.md"), &seen).unwrap();
                    fs::remove_file(&chosen).unwrap();
                    std::os::unix::fs::symlink(other, &chosen).unwrap();
                }
            };
            if recover {
                let mut drafts = Drafts::new(Some(bench.campaign.id));
                restart(&mut bench, &mut drafts, sync);
            } else {
                sync(&bench);
            }
            let before = bench.files();
            if change == "prose" {
                bench.library.register_copied_package(&mut bench.campaigns);
                bench.frame();
                assert_eq!(local_module(&root).unwrap().name, "My copy");
                assert!(
                    fs::read_to_string(&file)
                        .unwrap()
                        .ends_with("Keep these words.\n")
                );
                assert_eq!(bench.undo("Undo add My copy in copy/"), None);
                assert_eq!(bench.files(), before);
                continue;
            }
            assert_ne!(local_module(&chosen).unwrap(), source);
            // A refusal must not accept the new owner on a second press.
            for _ in 0..2 {
                bench.library.register_copied_package(&mut bench.campaigns);
                bench.frame();
                assert!(bench.files() == before, "{change}, recovered {recover}");
                assert_eq!(
                    bench.campaigns.modules(),
                    std::slice::from_ref(&bench.module)
                );
                assert!(
                    bench
                        .refusal()
                        .is_some_and(|why| why.contains("Package.md"))
                );
                assert!(bench.library.form == Form::Packages && bench.library.package.naming);
                assert_eq!(bench.library.package.copy_name, "My copy");
                assert_eq!(bench.library.package.copy.as_ref(), Some(&source));
            }
            if matches!(change, "name" | "folder") {
                bench.library.set_package_path("");
                assert!(bench.library.package.copy.is_none());
                bench.library.set_package_path(&chosen.to_string_lossy());
                bench.library.add_package_folder(&mut bench.campaigns);
                let reviewed = local_module(&chosen).unwrap();
                assert_eq!(bench.library.package.copy.as_ref(), Some(&reviewed));
                let expected = if change == "name" {
                    "My copy"
                } else {
                    "Test copy"
                };
                assert_eq!(bench.library.package.copy_name, expected);
                assert_eq!(
                    bench.library.package.copy_not_used,
                    change == "name",
                    "a retry keeps the explicit choice only for the same copy, recovered {recover}"
                );
                assert_eq!(bench.files(), before);
            }
        }
    }
}

#[test]
fn a_source_switch_follows_the_roster_and_keeps_the_other_cells_and_prose() {
    let mut bench = Bench::new(&[]);
    let wolf = patch_fields(
        &note_text("Ash Wolf", "creature", None),
        &[("splat_key", Some("test:creatures/wolf".into()))],
    )
    .unwrap();
    let original = note_id(&wolf).unwrap();
    bench.write("Cinder Wolf.md", &wolf);
    let copy = bench.dir.path().join("copy");
    fs::create_dir(&copy).unwrap();
    for name in ["Package.md", "Cinder Wolf.md"] {
        fs::copy(bench.file(name), copy.join(name)).unwrap();
    }
    let local = note_text("My wolf", "creature", None);
    outside::create(bench.campaign.path.join("Ash Wolf.md"), &local).unwrap();
    let fight = bench.campaign.path.join("East/Bridge.md");
    let other = bench.campaign.path.join("West/Bridge.md");
    let file = |rows: &str| {
        format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter\nsplat_name: Bridge\n---\n\n## Roster\n\n| Side | Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- | --- |\n{rows}\nA story about [[Cinder Wolf]].\n",
            Uuid::new_v4()
        )
    };
    let own = "| enemies | 2 | [[Ash Wolf]] | Grey | HP +5 | Sleeps |\n";
    let before = file(&format!(
        "{own}| enemies | 1 | [[Cinder Wolf#Den\\|the stranger]] | | | |\n"
    ));
    let unrelated = file(own);
    outside::create(&fight, &before).unwrap();
    outside::create(&other, &unrelated).unwrap();
    for folder in ["Pines", "Hills"] {
        outside::create(
            bench.campaign.path.join(folder).join("Pine Wolf.md"),
            note_text("Pine Wolf", "creature", None),
        )
        .unwrap();
    }
    let ambiguous = bench.campaign.path.join("North/Bridge.md");
    let waiting =
        file("| enemies | 1 | [[Pine Wolf]] | | | |\n| enemies | 1 | [[Cinder Wolf]] | | | |\n");
    outside::create(&ambiguous, &waiting).unwrap();
    let malformed = bench.campaign.path.join("South/Bridge.md");
    let bad_count = file(
        "| enemies | 2d4 | [[Cinder Wolf]] | | | Ask [[Cinder Wolf]] |\n| enemies | 1 | [[Cinder Wolf]] | | | |\n",
    );
    outside::create(&malformed, &bad_count).unwrap();
    let group = bench.campaign.path.join("Pack.md");
    let label = "the only wolf that knows the ford";
    let key = format!("[{label}](splat:test:creatures/wolf)");
    let pack = format!(
        "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter_group\nsplat_name: Pack\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 2 | {key} | Grey | HP +5 | Hides |\n",
        Uuid::new_v4()
    );
    outside::create(&group, &pack).unwrap();
    bench.watch();
    let all = Catalogue::load(bench.campaigns.modules(), Some(&bench.campaign)).unwrap();
    assert_eq!(
        all.links().resolve("[[Ash Wolf]]", |_| true).unwrap(),
        note_id(&local).unwrap()
    );
    assert_eq!(
        all.links().resolve("[[Cinder Wolf]]", |_| true).unwrap(),
        original
    );
    bench.library.set_package_path(&copy.display().to_string());
    bench.library.add_package_folder(&mut bench.campaigns);
    bench.library.register_copied_package(&mut bench.campaigns);
    let copied = note_id(&fs::read_to_string(copy.join("Cinder Wolf.md")).unwrap()).unwrap();
    assert_ne!(original, copied);
    // Without the copy, this filename matches only the original. Keep the saved copy's row.
    let saved =
        format!("| enemies | 1 | [[Cinder Wolf]] %% splat id={copied} %% | Red | | Waits |\n");
    let before = before.replace(own, &format!("{own}{saved}"));
    assert!(before.contains(&saved));
    fs::write(&fight, &before).unwrap();
    bench.press_offer();
    let read = |path: &Path| fs::read_to_string(path).unwrap();
    assert_eq!(
        read(&other),
        unrelated,
        "The campaign filename wins over a package title"
    );
    assert_eq!(read(&ambiguous), waiting, "An ambiguous roster stays whole");
    assert_eq!(
        read(&malformed),
        bad_count,
        "A malformed roster stays whole"
    );
    assert!(
        bench
            .library
            .acts
            .newest_first()
            .any(|act| act.words.contains("South/Bridge.md"))
    );
    assert!(
        bench
            .library
            .acts
            .newest_first()
            .any(|act| act.words.contains("North/Bridge.md"))
    );
    let result = bench
        .library
        .acts
        .newest_first()
        .find(|act| act.undo.as_deref() == Some("Undo source change"))
        .unwrap();
    assert!(
        result.words.contains("Bridge · East") && !result.words.contains("Bridge · West"),
        "{}",
        result.words
    );
    assert_eq!(
        read(&fight),
        before.replace(
            "[[Cinder Wolf#Den\\|the stranger]]",
            &format!("[[{copied}#Den\\|the stranger]] %% splat id={copied} %%")
        )
    );
    assert_eq!(
        read(&group),
        pack.replace(
            &key,
            &format!("[[{copied}\\|{label}]] %% splat id={copied} %%")
        )
    );
    fs::write(&other, format!("{unrelated}More notes.\n")).unwrap();
    assert_eq!(bench.undo("Undo source change"), None);
    assert_eq!(read(&fight), before);
    assert_eq!(read(&group), pack);
    assert_eq!(read(&other), format!("{unrelated}More notes.\n"));
}

#[test]
fn namesake_rules_and_packages_keep_their_places_in_history() {
    let mut bench = Bench::new(&[]);
    let second = create_module(&bench.dir.path().join("other"), "Test", "other").unwrap();
    let first = bench.module.clone();
    for module in [&first, &second] {
        outside::create(module.path.join("Rules/Ward.md"), rule("Ward")).unwrap();
    }
    bench.campaigns.register_module(second.clone()).unwrap();
    bench.watch();
    for path in ["Rules/Ward.md", "Package.md"] {
        for module in [&first, &second] {
            let loaded = bench.library.loaded.as_ref().unwrap();
            let at = loaded.file(OwnerKey::Package(module.id), path).unwrap();
            bench.library.choose(at, &bench.campaigns);
            bench.frame();
        }
        let what = |folder: &str| match path {
            "Package.md" => format!("Every entry in Test · {folder}"),
            _ => format!("Ward · Test · {folder}/Rules/Ward.md"),
        };
        for folder in ["package", "other"] {
            let what = what(folder);
            let label = format!("Undo package choice · {what}");
            let words = format!("{what} is now chosen for this campaign.");
            assert!(
                bench.library.acts.newest_first().any(|act| {
                    act.words == words && act.undo.as_deref() == Some(label.as_str())
                }),
                "{label}"
            );
        }
    }
}

#[test]
fn a_choice_and_a_copied_package_give_back_only_their_own_words() {
    // Undo of the whole package restores an individual choice. Sync can
    // duplicate that file before the Library hears about it.
    for another in [false, true] {
        let mut bench = Bench::new(&["Ash Scout", "Ash Guard"]);
        let wolf = "Ash Wolf.md";
        let text = note_text("Ash Wolf", "creature", None);
        let id = note_id(&text).unwrap();
        bench.write(wolf, &text);
        bench.watch();
        let first = if another {
            // A dispute on the second entry must stop the entire Undo.
            bench.open("Ash Guard.md");
            bench.choose();
            bench.frame();
            let guard = note_id(&bench.read("Ash Guard.md")).unwrap();
            format!("[[Ash Guard|Ash Guard]] %% splat id={guard} %%, ")
        } else {
            String::new()
        };
        bench.open(wolf);
        bench.choose();
        bench.frame();
        let campaign = bench.campaign.path.join("Campaign.md");
        let read = || fs::read_to_string(&campaign).unwrap();
        let individual = read();
        let signed = format!("[[Ash Wolf|Ash Wolf]] %% splat id={id} %%");
        assert!(individual.contains(&format!("  - Only: {first}{signed}\n")));
        let loaded = bench.library.loaded.as_ref().unwrap();
        assert_eq!(loaded.chose(bench.at("Ash Guard.md")), another);
        assert!(loaded.chose(bench.at(wolf)));
        assert!(!loaded.chose(bench.at("Ash Scout.md")));

        bench.library.choose_scope(Scope::Package(bench.module.id));
        bench.frame();
        assert!(bench.library.open_about());
        let about = bench.library.selected().unwrap();
        assert_eq!(
            bench.library.choose_label(about, &bench.campaigns),
            Some("Use whole package now")
        );
        bench.choose();
        bench.frame();
        let whole = read();
        assert_eq!(
            whole,
            individual.replace(&format!("  - Only: {first}{signed}\n"), "")
        );
        let step = bench
            .library
            .acts
            .next(false)
            .expect("Undo whole package")
            .id;
        let undo = |bench: &mut Bench| {
            design::acts::undo(bench as &mut World, |desk| &mut desk.library().0.acts, step)
        };
        let prose = "\nWe meet on Sunday.\n";
        fs::write(&campaign, format!("{whole}{prose}")).unwrap();
        let copy = "Ash Wolf (conflict).md";
        bench.write(copy, &text);
        let files = bench.files();
        let refused = undo(&mut bench);
        assert_eq!(
            read(),
            format!("{whole}{prose}"),
            "Undo restored a disputed Wolf"
        );
        let why = refused.expect("Undo must check the individual choice");
        assert!(why.contains(wolf), "{why}");
        assert_eq!(bench.files(), files);

        fs::remove_file(bench.file(copy)).unwrap();
        assert_eq!(undo(&mut bench), None);
        assert_eq!(read(), format!("{individual}{prose}"));
        assert_eq!(bench.read(wolf), text);
        bench.frame();
        let loaded = bench.library.loaded.as_ref().unwrap();
        assert_eq!(loaded.chose(bench.at("Ash Guard.md")), another);
        assert!(loaded.chose(bench.at(wolf)));
        assert!(!loaded.chose(bench.at("Ash Scout.md")));

        // Redo removes the disputed link. Only restoring it needs a check.
        bench.write(copy, &text);
        assert_eq!(bench.history(true), None);
        assert_eq!(read(), format!("{whole}{prose}"));
        assert!(bench.history(false).is_some_and(|why| why.contains(wolf)));
        assert_eq!(read(), format!("{whole}{prose}"));
        assert_eq!(bench.files(), files);
    }

    let mut bench = Bench::new(&["Ash"]);
    bench.write("Wolf.md", note_text("Wolf", "creature", None));
    let fight = bench.campaign.path.join("Bridge.md");
    let roster = "## Roster\n\n| Side | Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- | --- |\n| enemies | 3 | [[Wolf]] | Grey | | Hides |\n";
    let front = "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000001\nsplat_kind: encounter\nsplat_name: Bridge\n---\n\n";
    fs::write(&fight, format!("{front}{roster}")).unwrap();
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    let file = bench.campaign.path.join("Campaign.md");
    let read = |path: &Path| fs::read_to_string(path).unwrap();
    let (before, prose) = (read(&file), "\nWe meet on Sunday.\n");
    // The finder or Library can still show the entry that sync has just copied or moved.
    bench.open("Ash.md");
    let copy = "Ash (conflict).md";
    bench.write(copy, bench.read("Ash.md"));
    bench.choose();
    assert_eq!(read(&file), before, "a disputed entry was chosen");
    assert!(
        bench
            .library
            .acts
            .refusal()
            .is_some_and(|why| why.contains("Ash.md"))
    );
    fs::remove_file(bench.file("Ash.md")).unwrap();
    bench.choose();
    assert_eq!(
        read(&file),
        before,
        "the choice followed the ID to a different file"
    );
    fs::rename(bench.file(copy), bench.file("Ash.md")).unwrap();

    // Two choices in one package change one row in sequence. Later prose stays in both directions.
    bench.open("Ash.md");
    bench.choose();
    bench.frame();
    let first_choice = read(&file);
    assert_ne!(first_choice, before);

    // Sync can copy an entry after Undo and before the Library hears about it.
    assert_eq!(bench.history(false), None);
    assert_eq!(read(&file), before);
    let twin = "Ash (conflict).md";
    bench.write(twin, bench.read("Ash.md"));
    assert!(bench.library.acts.next(true).is_some());
    let refused = bench.history(true);
    assert_eq!(read(&file), before, "Redo chose a disputed entry");
    assert!(
        refused.is_some_and(|why| why.contains("Ash.md")),
        "Redo must name the disputed file"
    );
    fs::remove_file(bench.file(twin)).unwrap();
    assert_eq!(bench.history(true), None);
    assert_eq!(read(&file), first_choice);
    let loaded = bench.library.loaded.as_ref().unwrap();
    assert!(loaded.chose(bench.at("Ash.md")));
    assert!(!loaded.chose(bench.at("Wolf.md")));

    bench.open("Wolf.md");
    bench.choose();
    bench.frame();
    let both = read(&file);
    assert_ne!(both, first_choice);
    fs::write(&file, format!("{both}{prose}")).unwrap();
    assert_eq!(bench.history(false), None);
    assert_eq!(read(&file), format!("{first_choice}{prose}"));
    assert!(
        bench.library.acts.next(false).is_some(),
        "Ash still has an Undo"
    );
    assert_eq!(bench.history(false), None);
    assert_eq!(read(&file), format!("{before}{prose}"));
    for expected in [&first_choice, &both] {
        assert_eq!(bench.history(true), None);
        assert_eq!(read(&file), format!("{expected}{prose}"));
    }
    let first = "Undo package choice · Ash · Test/Ash.md";
    assert!(
        bench
            .undo(first)
            .is_some_and(|why| why.contains("Campaign.md"))
    );
    assert_eq!(read(&file), format!("{both}{prose}"));
    assert_eq!(bench.history(false), None);
    assert_eq!(bench.undo(first), None, "the original row is back");
    assert_eq!(read(&file), format!("{before}{prose}"));
    fs::write(&file, &before).unwrap();

    // What a saved entry needs is required at once.
    bench.open("Ash.md");
    bench.choose();
    bench.frame();
    bench.open("Ash.md");
    let needs = vec![note_id(&bench.read("Wolf.md")).unwrap().to_string()].into();
    let ash = patch_fields(&bench.read("Ash.md"), &[("splat_requires", Some(needs))]);
    bench.library.set_source(true);
    bench.library.edit_draft(&ash.unwrap());
    bench.library.save();
    bench.frame();
    let (wolf, loaded) = (bench.at("Wolf.md"), bench.library.loaded.as_ref().unwrap());
    assert!(loaded.in_scope(wolf, Scope::Uses));
    assert_eq!(loaded.users_of(wolf).requires, ["Ash"]);
    assert_eq!(bench.undo("Undo package choice · Ash · Test/Ash.md"), None);

    let chosen = |bench: &Bench, id: Uuid| {
        let document = CampaignDocument::load(&bench.campaign).unwrap();
        let mut choices = document.selections.into_iter();
        choices.any(|choice| choice.package.id == Some(id))
    };
    // The row of the package goes back as it was, also one with the DM's own label.
    let id = bench.module.id;
    let own = format!("## Packages\n- [ ] My rules ^{id}\n");
    let own = before.replace("## Packages\n", &own);
    assert_ne!(own, before);
    // An entry of the package is chosen, and the DM wrote a line of their own above it.
    bench.open("Ash.md");
    bench.choose();
    let entry = read(&file).replace("  - Only:", "  %% Mine %%\n  - Only:");
    assert!(entry.contains("Mine"));
    let dos = own.replace('\n', "\r\n");
    let rows = [&own, &before, &entry, &dos].map(|row| [(row, prose), (row, "")]);
    for (before, outside) in rows.into_iter().flatten() {
        fs::write(&file, before).unwrap();
        bench.frame();
        bench.open("Package.md");
        bench.choose();
        assert!(chosen(&bench, bench.module.id));
        fs::write(&file, read(&file) + outside).unwrap();
        assert_eq!(
            bench.undo("Undo package choice · Every entry in Test"),
            None
        );
        let before = before.replace("\r\n", "\n");
        assert_eq!(read(&file), format!("{before}{outside}"));
    }
    // The row is at the end of the file, with no line end, and the DM adds a line under it.
    let last = entry.split("## Rule choices").next().unwrap().trim_end();
    assert!(last.lines().last().unwrap().starts_with("  - Only:"));
    fs::write(&file, last).unwrap();
    bench.frame();
    bench.open("Package.md");
    bench.choose();
    fs::write(&file, read(&file) + "- [ ] More games\n").unwrap();
    assert_eq!(
        bench.undo("Undo package choice · Every entry in Test"),
        None
    );
    assert_eq!(read(&file), format!("{last}\n- [ ] More games\n"));
    // An act on one package changes no word of another.
    let mut builtin = content::builtin::entries().iter();
    let short = builtin.find(|entry| entry.kind != "package").unwrap().id;
    let rest = format!("- [ ] My rules for Sunday nights ^{id}");
    let first = before
        .lines()
        .find(|line| line.starts_with("- [x]"))
        .unwrap();
    let linked = format!("{first}\n  - Only: [[{short}]]\n{rest}");
    fs::write(&file, before.replace(first, &linked)).unwrap();
    bench.frame();
    bench.open("Package.md");
    bench.choose();
    let written = read(&file);
    assert!(
        chosen(&bench, id) && written.contains(&linked.replace(&rest, &rest.replace("[ ]", "[x]")))
    );
    assert_eq!(
        bench.undo("Undo package choice · Every entry in Test"),
        None
    );
    assert!(read(&file).contains(&format!("\n{rest}\n")));
    fs::write(&file, &before).unwrap();
    bench.frame();
    // Create writes nothing when the package has another choice than the page shows.
    bench.open("Package.md");
    bench.choose();
    bench.frame();
    fs::write(&file, &before).unwrap();
    bench.library.new_entry.name = "Drake".into();
    bench.library.new_entry.destination = Some(OwnerKey::Package(bench.module.id));
    let files = bench.files();
    bench.library.create_entry(&bench.campaigns);
    assert!(bench.refusal().is_some() && bench.files() == files);
    assert_eq!(bench.library.new_entry.name, "Drake");
    bench.library.new_entry = NewEntry::default();
    bench.frame();
    bench.open("Ash.md");
    bench.choose();
    let campaign = bench.campaign.clone();
    crate::content_workspace::use_in_campaign(&campaign, id, "Test", None).unwrap();
    let whole = read(&file);
    assert!(
        bench
            .undo("Undo package choice · Ash · Test/Ash.md")
            .is_some(),
        "another choice"
    );
    assert_eq!(read(&file), whole);

    // Both this package and the built-in rules have Wolf.md. Use the
    // roster's saved ID to say which Wolf the source switch must follow.
    let original = note_id(&bench.read("Wolf.md")).unwrap();
    let named = format!("[[Wolf]] %% splat id={original} %%");
    fs::write(&fight, read(&fight).replace("[[Wolf]]", &named)).unwrap();
    // The copy takes the encounters, and each Undo gives them back.
    let copy = bench.dir.path().join("copy");
    fs::create_dir(&copy).unwrap();
    for name in ["Package.md", "Ash.md", "Wolf.md"] {
        fs::copy(bench.file(name), copy.join(name)).unwrap();
    }
    // A folder that is not one package says which file is wrong.
    let manifest = read(&copy.join("Package.md"));
    let twin = "Package (conflict).md";
    for (name, text, why) in [
        ("Package.md", BROKEN, "Package.md: Line 2 opens a list"),
        (twin, &*manifest, "Package (conflict).md"),
    ] {
        fs::write(copy.join(name), text).unwrap();
        bench.library.set_package_path(&copy.display().to_string());
        bench.library.add_package_folder(&mut bench.campaigns);
        let refused = bench.library.package.refused.take().unwrap();
        assert!(refused.contains(why), "{refused}");
        assert_eq!(refused.contains("Keep one file"), name == twin);
        fs::write(copy.join("Package.md"), &manifest).unwrap();
    }
    fs::remove_file(copy.join(twin)).unwrap();
    let found = copy.join("North.md");
    for words in [note_text("North", "campaign", Some("north")), String::new()] {
        fs::write(&found, &words).unwrap();
        if words.is_empty() {
            bench.read_other_packages();
        }
        bench.library.add_package_folder(&mut bench.campaigns);
        assert_eq!(
            bench.library.package.refused.as_deref(),
            Some("This folder has a campaign. Choose the folder of one package."),
            "Add folder forgot the campaign with North.md holding {words:?}"
        );
    }
    fs::remove_file(found).unwrap();
    let extra = copy.join("Rules/Extra.md");
    outside::create(&extra, rule("Extra")).unwrap();
    let old = campaign.path.join("Old/Ford.md");
    let ford = front
        .replace("000000000001", "000000000002")
        .replace("Bridge", "Ford")
        + roster;
    outside::create(&old, &ford).unwrap();
    let pack = campaign.path.join("Older/Pack.md");
    let group = format!(
        "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: encounter_group\nsplat_name: Pack\nsplat_side: enemies\n---\n\n## Members\n\n| Count | Creature | Name | Changes | Note |\n| --- | --- | --- | --- | --- |\n| 2 | [[Wolf]] | | | |\n",
        Uuid::new_v4()
    );
    let group = group.replace("[[Wolf]]", &named);
    outside::create(&pack, &group).unwrap();
    let files = bench.files();
    for one_undo in [false, true] {
        bench.library.set_package_path(&copy.display().to_string());
        bench.library.add_package_folder(&mut bench.campaigns);
        assert!(
            bench.library.package.copy_not_used,
            "the original is in use"
        );
        bench.library.package.copy_not_used = false;
        bench.refuses_mixed_copy(&copy, "Rules/Extra.md", "Register", |b| {
            b.library.register_copied_package(&mut b.campaigns);
            b.refusal().map(str::to_owned)
        });
        // A failed choice must not leave a removed package in the local settings.
        let settings = bench.dir.path().join("settings.json");
        let saved = fs::read(&settings).unwrap();
        let registered = bench.campaigns.modules().to_owned();
        let permissions = fs::metadata(&file).unwrap().permissions();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
        bench.library.register_copied_package(&mut bench.campaigns);
        fs::set_permissions(&file, permissions).unwrap();
        assert!(bench.refusal().unwrap().contains("Campaign.md"));
        assert_eq!(bench.campaigns.modules(), registered);
        assert_eq!(bench.files(), files);
        assert_eq!(fs::read(&settings).unwrap(), saved);
        bench.library.register_copied_package(&mut bench.campaigns);
        let module = bench.campaigns.modules().last().unwrap();
        let (copied, undo) = (module.id, format!("Undo add {} in copy/", module.name));
        assert!(chosen(&bench, copied));
        let open = bench.campaigns.active_campaign();
        let all = Catalogue::load(bench.campaigns.modules(), open.as_ref()).unwrap();
        assert!(all.errors.is_empty(), "{:?}", all.errors);
        bench.refuses_mixed_copy(&copy, "North.md", "Use the copy in encounters", |b| {
            b.press_offer();
            b.refusal().map(str::to_owned)
        });
        bench.refuses_mixed_copy(&copy, "Rules/Game.md", "Undo add", |b| b.undo(&undo));
        let ash = read(&copy.join("Ash.md"));
        fs::write(copy.join("Ash.md"), "Outside.").unwrap();
        let now = bench.files();
        assert!(bench.undo(&undo).is_some());
        assert_eq!(bench.files(), now);
        // The editor that puts the words back writes other line endings.
        fs::write(copy.join("Ash.md"), ash.replace('\n', "\r\n")).unwrap();
        bench.frame();
        let before = read(&fight);
        let wolf = read(&copy.join("Wolf.md"));
        bench.roster_holds(&undo, note_id(&wolf).unwrap());
        fs::remove_file(copy.join("Wolf.md")).unwrap();
        bench.press_offer();
        assert!(bench.refusal().unwrap().contains("Wolf.md"));
        assert_eq!(read(&fight), before, "no link to an entry that is gone");
        fs::write(copy.join("Wolf.md"), &wolf).unwrap();
        // The fight waits for its own draft, before the change and before its Undo.
        let with_draft = |bench: &mut Bench, act: &dyn Fn(&mut Bench) -> String| {
            let saved = read(&fight);
            bench.frame();
            bench.draft("Bridge.md", "Mine.");
            bench.open("Ash.md");
            let refused = act(bench);
            assert!(refused.contains("“Bridge”"), "{refused}");
            assert_eq!(read(&fight), saved);
            bench.open("Bridge.md");
            bench.library.edit_draft(&saved);
            bench.open("Ash.md");
            // The editor of Encounters has a draft of the same file.
            let other = DraftUse::in_file("Bridge.md".into(), "Bridge".into());
            bench.library.texts.set_drafts(vec![other]);
            let refused = act(bench);
            assert!(refused.contains("“Bridge”"), "{refused}");
            assert_eq!(read(&fight), saved);
            bench.library.texts.set_drafts(Vec::new());
        };
        with_draft(&mut bench, &|bench| {
            bench.press_offer();
            bench.refusal().unwrap().to_owned()
        });
        // Sync brought another campaign into Old. Older still belongs to Marches.
        let game = old.with_file_name("Game.md");
        fs::write(&game, note_text("Old", "campaign", Some("old"))).unwrap();
        if one_undo {
            let home = read(&file);
            fs::write(&file, note_text("Other", "campaign", Some("other"))).unwrap();
            let all = bench.files();
            bench.press_offer();
            assert_eq!(
                bench.files(),
                all,
                "a different campaign took over the root"
            );
            assert!(bench.refusal().unwrap().contains("Campaign.md"));
            fs::write(&file, home).unwrap();
        }
        let torn = campaign.path.join("Torn.md");
        fs::write(&torn, BROKEN).unwrap();
        let switch_offered = |bench: &Bench| {
            bench
                .library
                .acts
                .newest_first()
                .any(|act| act.undo.as_deref() == Some(undo.as_str()) && !act.offers.is_empty())
        };
        assert!(switch_offered(&bench));
        bench.press_offer();
        assert!(
            !switch_offered(&bench),
            "Use the copy waits for source Undo"
        );
        assert!(
            bench.library.acts.newest_first().any(
                |act| act.words.contains("Torn.md") && act.words.contains("Undo source change")
            )
        );
        assert_eq!(read(&torn), BROKEN);
        let wolf = note_id(&wolf).unwrap().to_string();
        assert!(ash.contains(&wolf), "{ash}");
        let now = read(&fight);
        assert!(now.contains(&wolf) && now.contains("| Grey |") && now.contains("| 3 |"));
        assert!(read(&pack).contains(&wolf));
        assert_eq!(read(&old), ford, "Use the copy changed another campaign");
        // Undo add would remove a package that the unreadable note may need.
        // Repair it before checking the separate draft and ownership refusals.
        let kept = bench.files();
        assert!(bench.undo(&undo).unwrap().contains("Torn.md"));
        assert_eq!(bench.files(), kept);
        assert!(!switch_offered(&bench));
        let repaired = group.replace("Pack", "Torn").replace(
            &note_id(&group).unwrap().to_string(),
            &Uuid::new_v4().to_string(),
        );
        fs::write(&torn, &repaired).unwrap();
        with_draft(&mut bench, &|bench| bench.undo(&undo).unwrap());
        // Either Undo waits for a group that has since changed campaign.
        let claim = pack.with_file_name("Game.md");
        fs::write(&claim, note_text("New", "campaign", Some("new"))).unwrap();
        let all = bench.files();
        let action = if one_undo {
            &undo
        } else {
            "Undo source change"
        };
        assert!(bench.undo(action).unwrap().contains("Older/Pack.md"));
        assert_eq!(bench.files(), all);
        assert!(
            !switch_offered(&bench),
            "A refused Undo keeps the switch active"
        );
        fs::remove_file(claim).unwrap();
        if !one_undo {
            assert_eq!(bench.undo("Undo source change"), None);
            assert_eq!(read(&fight), before);
            assert_eq!(read(&pack), group);
            assert_eq!(read(&torn), repaired);
            assert!(switch_offered(&bench));
            bench.press_offer();
            assert!(read(&torn).contains(&wolf));
            assert_eq!(bench.undo("Undo source change"), None);
            assert_eq!(read(&torn), repaired);
            // A source switch also edits a roster that already used the copy in another row.
            let mixed =
                format!("{before}| enemies | 1 | [[Wolf]] %% splat id={wolf} %% | Red | | |\n");
            fs::write(&fight, &mixed).unwrap();
            bench.press_offer();
            assert_ne!(read(&fight), mixed);
            assert_eq!(
                read(&fight),
                mixed.replace(&named, &format!("[[{wolf}\\|Wolf]] %% splat id={wolf} %%"))
            );
            let registered = bench.campaigns.modules().to_owned();
            let after = bench.files();
            assert!(
                bench
                    .undo(&undo)
                    .is_some_and(|why| why.contains("Bridge.md"))
            );
            assert_eq!(bench.files(), after);
            assert_eq!(bench.campaigns.modules(), registered);
            assert_eq!(bench.undo("Undo source change"), None);
            assert_eq!(read(&fight), mixed);
            fs::write(&fight, &before).unwrap();
        }
        fs::remove_file(torn).unwrap();
        fs::write(&file, read(&file) + prose).unwrap();
        // Refusing the settings write must leave the package, choice and roster Undos live.
        let saved = fs::read(&settings).unwrap();
        let registered = bench.campaigns.modules().to_owned();
        let kept = bench.files();
        let permissions = fs::metadata(bench.dir.path()).unwrap().permissions();
        fs::set_permissions(bench.dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let why = bench.undo(&undo);
        fs::set_permissions(bench.dir.path(), permissions).unwrap();
        assert!(
            why.as_deref()
                .is_some_and(|why| why.contains("settings.json")),
            "{why:?}"
        );
        assert_eq!(bench.files(), kept);
        assert_eq!(fs::read(&settings).unwrap(), saved);
        assert_eq!(bench.campaigns.modules(), registered);
        assert!(chosen(&bench, copied));
        assert_eq!(bench.undo(&undo), None);
        assert!(bench.campaigns.registered_module(copied).is_none());
        assert!(!chosen(&bench, copied) && read(&file).ends_with(prose));
        assert_eq!(read(&old), ford);
        fs::remove_file(game).unwrap();
        fs::write(&file, &whole).unwrap();
        assert_eq!(bench.files(), files);
    }

    // A campaign can choose the package by its name.
    let named = |name: &str| {
        before.replace(
            "## Packages\n",
            &format!("## Packages\n\n- [x] [[{name}]]\n"),
        )
    };
    let twin = create_module(&bench.dir.path().join("twin"), "Test", "twin").unwrap();
    for (name, uses, label) in [
        ("Test", true, "Test"),
        ("Test pieces", false, "Test"),
        ("Test", false, "Test · package"),
    ] {
        if label != "Test" {
            // Two packages have the name, so the campaign uses neither. One of them is away.
            bench.campaigns.register_module(twin.clone()).unwrap();
            fs::rename(&twin.path, bench.dir.path().join("away")).unwrap();
        }
        fs::write(&file, named(name)).unwrap();
        let module = bench.module.clone();
        bench
            .library
            .unregister(&module, Default::default(), &mut bench.campaigns);
        let words = &bench.library.acts.newest_first().next().unwrap().words;
        assert_eq!(words.contains("Marches chose it"), uses, "{words}");
        assert_eq!(bench.undo(&format!("Undo remove {label}")), None);
    }
}

#[test]
fn the_caret_finds_the_row_of_what_is_missing() {
    let mut library = Library::default();
    for armor in ["| AC | ", "| **AC** | "] {
        let text = format!("---\r\n---\r\n{armor} |\r\n| hit points | |\r\n\r\n## Actions\r\n");
        library.draft.replace(text.as_str());
        for (gap, before) in [
            ("Armor Class", armor),
            ("Hit Points", "| hit points | "),
            ("actions", "## Actions\r\n"),
        ] {
            let at = library.caret(Focus::Gap(gap)).unwrap();
            assert!(text[..at].ends_with(before), "{gap}: {:?}", &text[..at]);
        }
    }
}

#[test]
fn a_manifest_is_written_again_only_over_what_the_dm_saw() {
    let mut bench = Bench::new(&["Ash"]);
    let valid = bench.read("Package.md");
    bench.write("Package.md", NOT_TEXT);
    bench.watch();
    bench.open("Package.md");
    assert!(bench.library.manifest_repair().is_none());
    let front = "---\nsplat_id: [\nlicense: CC\ntags:\n  - house\n---\n";
    let own = "\n# House\n\nThe rules of my table.\n";
    for seen in [
        "My README.\n\n---\n\nMore.\n",
        "",
        "---\ntags: [mine]\n---\nMy README.",
    ] {
        bench.write("Package.md", seen);
        bench.watch();
        bench.open("Package.md");
        assert!(
            bench.library.manifest_repair().is_none(),
            "a plain note is not a damaged manifest"
        );
        let why = bench.library.problem().unwrap();
        assert!(
            why.contains("Package.md") && why.contains("Move it"),
            "{why}"
        );
        assert!(!bench.library.editable());
        bench.library.write_manifest();
        assert_eq!(bench.read("Package.md"), seen);
        let catalogue = Catalogue::load(bench.campaigns.modules(), None).unwrap();
        let repair = &catalogue.manifest_problems[&bench.module.id];
        assert!(repair.write().is_err_and(|why| why.contains("Move it")));
        assert_eq!(bench.read("Package.md"), seen);
    }
    for (seen, own, lost) in [
        (format!("{BROKEN}{own}"), own, None),
        (BROKEN.to_owned(), "", None),
        (
            format!("{front}{own}"),
            own,
            Some("removes “license” and “tags”."),
        ),
    ] {
        bench.write("Package.md", &seen);
        bench.watch();
        bench.open("Package.md");
        let help = bench.library.manifest_repair().unwrap().help().unwrap();
        assert_eq!(help.contains("removes"), lost.is_some(), "{help}");
        assert!(help.contains(lost.unwrap_or_default()), "{help}");
        bench.write("Package.md", "Outside.");
        bench.library.write_manifest();
        assert_eq!(bench.read("Package.md"), "Outside.");
        bench.write("Package.md", &seen);
        bench.library.write_manifest();
        let written = bench.read("Package.md");
        assert_eq!(note_id(&written), Some(bench.module.id));
        assert!(written.ends_with(own) && Entry::parse("Package.md", &written).is_ok());
        bench.frame();
        bench.write("Package.md", "Outside.");
        assert!(bench.undo("Undo write Package.md").is_some());
        assert_eq!(bench.read("Package.md"), "Outside.");
        bench.write("Package.md", &written);
        bench.refuses_protected_undo("Undo write Package.md", "Package.md");
        assert_eq!(bench.undo("Undo write Package.md"), None);
        assert_eq!(bench.read("Package.md"), seen);
    }
    // A README is not a second manifest beside the one with another name.
    bench.write("Marches.md", &valid);
    bench.write("Package.md", "My README.\n");
    bench.watch();
    let notes = &bench.library.loaded.as_ref().unwrap().notes;
    let manifests = notes.iter().filter(|note| note.is_manifest());
    let paths: Vec<_> = manifests.map(|note| note.path.as_str()).collect();
    assert_eq!(paths, ["Marches.md"]);
    fs::remove_file(bench.file("Marches.md")).unwrap();
    fs::remove_file(bench.file("Package.md")).unwrap();
    bench.watch();
    bench.open("Package.md");
    let game = bench.sync_campaign_into_package("Game.md");
    bench.library.write_manifest();
    assert!(
        !bench.file("Package.md").exists(),
        "manifest repair wrote into a campaign"
    );
    assert!(
        bench
            .refusal()
            .is_some_and(|why| why.contains("Package.md"))
    );
    fs::remove_file(game).unwrap();
    bench.write("Package.md", BROKEN);
    bench.library.write_manifest();
    assert_eq!(bench.read("Package.md"), BROKEN, "the place was free");

    // The manifest is gone, and the draft of it is written only while its place is free.
    fs::remove_file(bench.file("Package.md")).unwrap();
    bench.watch();
    bench.open("Package.md");
    bench.library.set_source(true);
    bench.library.edit_draft(&valid);
    bench.write("Package.md", "");
    bench.library.save();
    bench.frame();
    assert_eq!(bench.read("Package.md"), "");
    assert_eq!(bench.library.draft_text(), valid);
    fs::remove_file(bench.file("Package.md")).unwrap();
    bench.library.keep_draft();
    bench.library.save();
    bench.frame();
    assert_eq!(bench.disk(), "missing");
    bench.library.keep_draft();
    bench.frame();
    assert_eq!(bench.read("Package.md"), valid);

    // This time the manifest parsed when the DM started the draft.
    for (path, disk) in [
        ("Package.md", "missing"),
        ("Package.md", "changed"),
        ("Core.md", "missing"),
        ("Core.md", "changed"),
    ] {
        let mut bench = Bench::new(&["Ash"]);
        if path != "Package.md" {
            fs::rename(bench.file("Package.md"), bench.file(path)).unwrap();
            bench.watch();
        }
        bench.library.choose_scope(Scope::Package(bench.module.id));
        bench.frame();
        assert!(bench.library.open_about());
        assert!(bench.library.about_open());
        bench.library.set_source(true);
        let draft = format!("{}\nMy table rules.\n", bench.library.draft_text());
        bench.library.edit_draft(&draft);
        let note = bench.library.open_note().unwrap();
        assert_eq!(note.path, path);
        assert_eq!(note.entry.as_ref().unwrap().id, bench.module.id);
        if disk == "missing" {
            fs::remove_file(bench.file(path)).unwrap();
        } else {
            bench.write(path, format!("{BROKEN}\nOutside words.\n"));
        }
        let mut expected = bench.files();
        bench.library.save();
        bench.frame();
        assert_eq!(bench.disk(), disk, "{path} after {disk}");
        assert_eq!(bench.library.draft_text(), draft);
        assert_eq!(bench.files(), expected, "Save must wait for a choice");
        bench.library.keep_draft();
        bench.frame();
        expected.insert(bench.file(path), draft.into_bytes());
        assert_eq!(bench.files(), expected, "Keep draft with {disk}");
        assert!(bench.library.about_open());
        assert_eq!(bench.library.draft_text(), bench.read(path));
        assert_eq!(bench.disk(), "none");
        assert!(!bench.library.dirty());
    }
}

#[test]
fn a_file_with_a_fault_stops_only_itself() {
    let mut bench = Bench::new(&["Ash", "Wolf", "Locked"]);
    bench.write("Bad.md", NOT_TEXT);
    bench.write("Torn.md", BROKEN);
    bench.write("Art Index.md", "No pictures yet.");
    bench.write("Wolf copy.md", bench.read("Wolf.md"));
    let locked = bench.file("Locked.md");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    bench.watch();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
    let issues = bench.library.loaded.as_ref().unwrap().issues(None);
    for (path, words) in [
        ("Bad.md", "Not a text"),
        ("Torn.md", "Torn.md"),
        ("Locked.md", "No permission"),
        ("Wolf.md", "Duplicate"),
        ("Art Index.md", "no JSON block.\nChoose Reload"),
    ] {
        let mut rows = issues.rows.iter();
        let named = |row: &&Issue| row.words.contains(path) && row.words.contains(words);
        assert!(rows.any(|row| named(&row)), "{path}: {:?}", issues.rows);
        if path != "Art Index.md" {
            bench.open(path);
            assert_eq!(bench.library.open_file(), Some(bench.file(path)));
        }
    }
    let draft = bench.draft("Ash.md", "Ash still works.");
    bench.library.save();
    assert_eq!(bench.read("Ash.md"), draft);
    bench.frame();

    // The repair of one file, and no Markdown for the one without text.
    bench.open("Bad.md");
    bench.library.set_source(true);
    assert!(!bench.library.source);
    bench.open("Torn.md");
    bench.library.set_source(true);
    let whole = rule("Torn");
    bench.library.edit_draft(&whole);
    bench.library.save();
    assert_eq!(bench.read("Torn.md"), whole);
    bench.frame();
    assert_eq!(bench.library.open_name(), Some("Torn"));
    assert_eq!(fs::read(bench.file("Bad.md")).unwrap(), NOT_TEXT);

    // A full notice can confirm a missing package. A change to one
    // World file cannot tell us whether the package has come back.
    let modules = std::slice::from_ref(&bench.module);
    let campaign = Some(&bench.campaign);
    let root = &bench.module.path;
    let away = bench.dir.path().join("offline");
    fs::rename(root, &away).unwrap();
    let offline = load_all(modules, campaign).unwrap();
    let key = || Arc::clone(Catalogue::load(modules, campaign).unwrap().source_key());
    let needs = |change| CatalogueRead::<()>::needed(None, offline.catalogue.as_ref(), &change);
    let same = needs(CatalogueChange::All(key()));
    assert!(needs(CatalogueChange::World {
        from: key(),
        files: vec![("Old.md".to_owned(), None)].into(),
    }));
    fs::write(root, "Not a folder").unwrap();
    assert!(needs(CatalogueChange::All(key())), "different error");
    fs::remove_file(root).unwrap();
    // The folder can be read through a link, but the Library refuses
    // to open notes through it. The folder key cannot confirm that result.
    std::os::unix::fs::symlink(&away, root).unwrap();
    let linked = load_all(modules, campaign).unwrap();
    assert!(linked.catalogue.is_none());
    assert!(
        linked
            .issues(None)
            .rows
            .iter()
            .any(|row| row.words.contains("symbolic link"))
    );
    fs::remove_file(root).unwrap();
    fs::rename(&away, root).unwrap();
    assert!(needs(CatalogueChange::All(key())), "package returned");
    assert!(!same, "the same missing folder needs no second read");

    // The DM moves the campaign folder and leaves a link in its place.
    let folder = bench.campaign.path.clone();
    fs::write(folder.join("Oath.md"), rule("Oath")).unwrap();
    let moved = bench.dir.path().join("synced");
    fs::rename(&folder, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &folder).unwrap();
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    assert_eq!(bench.library.load_error, None);
    let issues = bench.library.loaded.as_ref().unwrap().issues(None);
    let linked = |row: &Issue| {
        row.words
            .contains("Marches: The folder is now a symbolic link.")
    };
    assert!(issues.rows.iter().any(linked), "{:?}", issues.rows);
    bench.open("Ash.md");
}

#[test]
fn a_note_gets_back_the_property_lines_that_it_lost() {
    const ASH: &str = "Rules/Ash.md";
    let mut bench = Bench::new(&["Wolf"]);
    // The list holds the entry before and after the repair.
    bench.library.choose_scope(Scope::All);
    bench.frame();
    let whole = format!("{}\nMy words.\n", rule("Ash"));
    let id = note_id(&whole);
    let without = |starts: &[&str]| {
        let lines = whole.split_inclusive('\n');
        lines
            .filter(|line| !starts.iter().any(|start| line.starts_with(start)))
            .collect::<String>()
    };
    let no_kind = without(&["splat_kind"]);
    let group = no_kind.replace("splat_rule:", "splat_rule_group:");
    let open = |bench: &mut Bench, path: &str, text: &str| {
        bench.write(path, text);
        bench.watch();
        bench.open(path);
    };
    let unopened = whole.strip_prefix("---\n").unwrap().to_owned();
    let no_name = without(&["splat_name"]);
    for (path, torn, kind, same_id) in [
        (ASH, unopened.clone(), "rule", true),
        (ASH, format!("\n{unopened}"), "rule", true),
        (ASH, without(&["splat_schema"]), "rule", true),
        (ASH, no_kind.clone(), "rule", true),
        (ASH, no_name.clone(), "rule", true),
        (ASH, no_name.replace('\n', "\r\n"), "rule", true),
        (ASH, without(&["splat_id"]), "rule", false),
        // The property of a kind comes before the folder, which holds rules and rule groups.
        (ASH, group, "rule_group", true),
        ("Ash.md", no_kind.clone(), "rule", true),
    ] {
        open(&mut bench, path, &torn);
        assert!(bench.library.lost_lines(), "{torn}");
        bench.library.add_lost_lines();
        bench.frame();
        let now = bench.read(path);
        let kept = torn.replace('\r', "");
        let kept = kept.trim_start().trim_start_matches("---\n");
        assert!(now.ends_with(kept), "{now}");
        let entry = Entry::parse(path, &now).unwrap();
        assert_eq!((&*entry.name, &*entry.kind), ("Ash", kind), "{torn}");
        assert_eq!(Some(entry.id) == id, same_id, "{torn}");
        assert_eq!(bench.library.open_name(), Some("Ash"));
        assert_eq!(bench.undo("Undo added lines"), None);
        assert_eq!(bench.read(path), torn);
        fs::remove_file(bench.file(path)).unwrap();
    }

    // A wrong line, a kind that nothing says, or a folder of another kind waits for the DM.
    let pack = note_text("Ash", "item", None).replace("splat_kind: item\n", "");
    let pack = pack
        + "\n<!-- splat:inventory -->\n\n| Key | Item | Quantity | Equipment |\n\
        | --- | --- | --- | --- |\n| rope | test:rope | 1 | stored |\n";
    let wrong = [
        (ASH, BROKEN.to_owned()),
        (ASH, whole.replace("splat_id: ", "splat_id: x")),
        (ASH, no_name.replacen("\n---\n", "\n", 1)),
        (ASH, no_kind.replace("splat_rule: {}", "splat_type: npc")),
        ("Effects/Ash.md", no_kind),
        ("Ash.md", without(&["splat_kind", "splat_rule"])),
        // A feat is a rule too, and only its folder says so.
        ("Ash.md", without(&["splat_name", "splat_rule"])),
    ];
    for (path, text) in wrong {
        open(&mut bench, path, &text);
        assert!(!bench.library.lost_lines(), "{text}");
        bench.library.add_lost_lines();
        assert_eq!(bench.read(path), text);
        fs::remove_file(bench.file(path)).unwrap();
    }

    // An item with contents can be a container: the DM says which, and Splat adds the rest.
    let pack = pack.lines().filter(|line| !line.starts_with("splat_id"));
    let pack = pack.collect::<Vec<_>>().join("\n") + "\n";
    open(&mut bench, "Items/Ash.md", &pack);
    assert!(!bench.library.lost_lines());
    let asks = bench.library.problem().unwrap();
    assert!(
        asks.contains("splat_kind: item") && asks.contains("splat_kind: container"),
        "{asks}"
    );
    for kind in ["item", "container"] {
        let said = pack.replacen("---\n", &format!("---\nsplat_kind: {kind}\n"), 1);
        open(&mut bench, "Items/Ash.md", &said);
        assert!(bench.library.lost_lines(), "{said}");
        bench.library.add_lost_lines();
        let now = bench.read("Items/Ash.md");
        assert_eq!(Entry::parse("Items/Ash.md", &now).unwrap().kind, kind);
    }
    fs::remove_file(bench.file("Items/Ash.md")).unwrap();

    // The editor gets the lines first, and the file at Save.
    let torn = no_name;
    open(&mut bench, ASH, &torn);
    bench.library.set_source(true);
    bench.library.add_lost_lines();
    assert_eq!(bench.read(ASH), torn);
    bench.library.save();
    assert!(Entry::parse(ASH, &bench.read(ASH)).is_ok());
    bench.library.set_source(false);

    // Bytes that Splat did not read stay.
    open(&mut bench, ASH, &torn);
    let outside = format!("{torn}Words from another editor.\n");
    bench.write(ASH, &outside);
    bench.library.add_lost_lines();
    assert!(bench.refusal().is_some());
    assert_eq!(bench.read(ASH), outside);

    // The conflict copy of a sync does not get the id of the first file.
    bench.write(ASH, &whole);
    open(&mut bench, "Rules/Ash (conflict).md", &torn);
    bench.library.add_lost_lines();
    assert!(bench.refusal().unwrap().contains(ASH));
    assert_eq!(bench.read("Rules/Ash (conflict).md"), torn);

    // Repair from the reader writes the private file directly.
    let path = "Rules/Oath.md";
    let file = bench.campaign.path.join(path);
    let whole = rule("Oath") + "\nKeep these words.\n";
    let torn = whole.strip_prefix("---\n").unwrap();
    outside::create(&file, torn).unwrap();
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    bench.open(path);
    assert!(bench.library.lost_lines());
    bench.refuses_after_sync(path, |b| b.library.add_lost_lines());
    bench.library.add_lost_lines();
    assert_eq!(fs::read_to_string(&file).unwrap(), whole);
    assert_eq!(bench.undo("Undo added lines"), None);
    assert_eq!(fs::read_to_string(&file).unwrap(), torn);
}

/// Close Splat with a draft, change the files, and start again.
fn restart(bench: &mut Bench, drafts: &mut Drafts, outside: impl FnOnce(&Bench)) {
    bench.library.recover(drafts, &bench.campaigns);
    drafts.restart();
    outside(bench);
    bench.library = Library::default();
    bench.library.recover(drafts, &bench.campaigns);
    for _ in 0..2 {
        bench.frame();
        bench.library.recover(drafts, &bench.campaigns);
    }
}

#[test]
fn a_draft_comes_back_after_a_crash_over_the_file_as_it_is_now() {
    let same: Outside = |_| {};
    let moved: Outside = |b| {
        fs::create_dir(b.file("Den")).unwrap();
        fs::rename(b.file("Wolf.md"), b.file("Den/Wolf.md")).unwrap();
    };
    let cases = [("the same", same, "none"), ("moved", moved, "none")];
    let outside = OUTSIDE.iter().copied();
    for (name, outside, disk) in cases.into_iter().chain(outside) {
        let mut bench = Bench::new(&["Wolf"]);
        let mut drafts = Drafts::new(Some(bench.campaign.id));
        bench.draft("Wolf.md", "My words.");
        // Also words that no longer parse.
        let words = bench.library.draft_text().replace("kind: rule", "kind: [");
        bench.library.edit_draft(&words);
        restart(&mut bench, &mut drafts, outside);
        let files = bench.files();
        assert_eq!(bench.library.draft_text(), words, "{name}");
        assert!(bench.library.source && bench.library.dirty(), "{name}");
        assert_eq!(bench.disk(), disk, "{name}");
        // Another crash before the choice keeps the draft and the conflict.
        restart(&mut bench, &mut drafts, |_| {});
        assert_eq!(bench.library.draft_text(), words, "{name}");
        assert_eq!(bench.disk(), disk, "{name}");
        assert_eq!(bench.files(), files, "{name}: recovery writes nothing");
        if matches!(disk, "changed" | "missing" | "moved") {
            assert!(bench.library.edit_before_save().is_some(), "{name}");
            bench.library.keep_draft();
            assert_eq!(bench.disk(), "none", "{name}: the editor reopened");
            bench.library.refresh_destination(&bench.module.path);
            assert_eq!(
                bench.disk(),
                "none",
                "{name}: still editing during the check"
            );
            bench.frame();
            assert_eq!(bench.disk(), "none", "{name}: the same conflict can wait");
            assert_eq!(bench.library.draft_text(), words);
            assert_eq!(bench.files(), files);
            let corrected = words.replace("kind: [", "kind: rule");
            bench.library.edit_draft(&corrected);
            bench.library.save();
            bench.frame();
            assert_eq!(bench.disk(), disk, "{name}: Save asks again");
            assert_eq!(bench.files(), files);
        }
        match bench.library.disk.is_some() {
            true => bench.library.lose_draft(),
            false => bench.library.discard(),
        }
        bench.library.recover(&mut drafts, &bench.campaigns);
        assert!(drafts.is_empty(), "{name}");
    }

    // The words of a field that its table cannot hold come back too, and no Save leaves them out.
    let mut bench = Bench::new(&["Ash"]);
    let mut drafts = Drafts::new(Some(bench.campaign.id));
    let wolf = note_text("Wolf", "creature", None);
    bench.write("Wolf.md", wolf.clone());
    bench.library.reload(&bench.ctx, &bench.campaigns);
    bench.frame();
    bench.open("Wolf.md");
    bench.library.set_source(true);
    let gear = "Rope, a lamp and a map to [[Cinder";
    for (at, _) in gear.char_indices().skip(1) {
        bench.library.set_field("Gear", &gear[..at]);
    }
    bench.library.set_field("Gear", gear);
    bench.library.set_field("Hit Points", "22");
    let whole = |bench: &mut Bench, step: &str| {
        let file = bench.file("Wolf.md");
        let library = &mut bench.library;
        assert_eq!(library.typed("Gear"), Some((gear, true)), "{step}");
        assert!(
            library
                .draft_words()
                .any(|(path, words)| path == file && words.contains(gear)),
            "World must see the words outside the table: {step}"
        );
        assert!(library.draft_text().contains("| Hit Points | 22 |"));
        let wrong = library.save_state().wrong.expect(step);
        assert!(wrong.contains("“Gear”"), "{step}: {wrong}");
        library.save();
        assert_eq!(bench.read("Wolf.md"), wolf, "{step}");
    };
    whole(&mut bench, "typed");
    for step in ["a crash", "another crash"] {
        restart(&mut bench, &mut drafts, |_| {});
        whole(&mut bench, step);
    }
    bench.library.discard();
    assert!(!bench.library.dirty());
    assert_eq!(bench.undo("Undo discard of Wolf"), None);
    whole(&mut bench, "Undo of the discard");
    assert!(
        bench.library.words_outside().is_empty(),
        "the field shows them"
    );
    bench.library.show_as(fields::Mode::Markdown);
    let outside = [("Gear".to_owned(), gear.to_owned())];
    assert_eq!(bench.library.words_outside(), outside);
    bench.library.drop_words("Gear");
    assert!(bench.library.words_outside().is_empty());
    assert!(
        !bench.library.draft_text().contains("Rope"),
        "no part stays"
    );
    assert_eq!(bench.undo("Undo discard of Gear in Wolf"), None);
    whole(&mut bench, "Undo of the words");
    bench.library.set_field("Gear", gear);
    bench.library.drop_words("Gear");
    assert_eq!(
        bench.library.typed("Gear"),
        None,
        "the field shows the file"
    );
    bench.library.set_field("Gear", "Rope");
    bench.library.save();
    let saved = bench.read("Wolf.md");
    assert!(saved.contains("| Gear | Rope |") && saved.contains("| Hit Points | 22 |"));
    // The DM types on in the same field after the save.
    bench.library.set_field("Gear", "Rope, see [[Cinder");
    bench.library.drop_words("Gear");
    assert_eq!(bench.library.draft_text(), saved, "the saved words stay");
    // Words that the DM cleared and saved do not come back.
    bench.library.set_field("Gear", "");
    bench.library.save();
    let cleared = bench.read("Wolf.md");
    bench.library.set_field("Gear", "see [[Cinder");
    bench.library.drop_words("Gear");
    assert_eq!(bench.library.draft_text(), cleared);
    bench.library.set_field("Gear", "Rope");
    bench.library.save();
    assert_eq!(bench.read("Wolf.md"), saved);
    // No other change holds this draft. Undo can still put it back while Ash is open.
    bench.library.set_field("Gear", gear);
    bench.library.drop_words("Gear");
    assert!(!bench.library.dirty());
    let other = bench.draft("Ash.md", "My other draft.");
    assert_eq!(
        bench.history(false),
        None,
        "a clean entry has no waiting draft"
    );
    assert_eq!(bench.library.draft_text(), other);
    bench.library.recover(&mut drafts, &bench.campaigns);
    assert_eq!(bench.history(true), None);
    assert!(!bench.library.unsaved(bench.at("Wolf.md")));
    assert_eq!(bench.history(false), None);
    restart(&mut bench, &mut drafts, |_| {});
    assert_eq!(bench.library.draft_text(), other);
    bench.open("Wolf.md");
    assert_eq!(bench.library.typed("Gear"), Some((gear, true)));
    assert_eq!(bench.library.draft_text(), saved);
    let cold = "Cold from [[Winter";
    for (first, last) in [("Gear", "Immunities"), ("Immunities", "Gear")] {
        bench.library.set_field("Immunities", cold);
        bench.library.drop_words(first);
        bench.open("Ash.md");
        bench.library.recover(&mut drafts, &bench.campaigns);
        assert_eq!(bench.library.draft_text(), other);
        assert_eq!(bench.history(false), None, "restore a parked field");
        restart(&mut bench, &mut drafts, |_| {});
        assert_eq!(bench.library.draft_text(), other);
        bench.open("Wolf.md");
        assert_eq!(bench.library.typed("Gear"), Some((gear, true)));
        assert_eq!(bench.library.typed("Immunities"), Some((cold, true)));
        bench.library.drop_words(first);
        bench.library.drop_words(last);
        assert!(!bench.library.dirty());
        bench.open("Ash.md");
        bench.open("Wolf.md");
        assert_eq!(bench.history(false), None);
        assert_eq!(bench.library.typed(first), None);
        assert_eq!(
            bench.history(false),
            None,
            "the first discard survives reopening"
        );
        let all = format!("{saved}\n\nGear: {gear}\n\nImmunities: {cold}");
        assert_eq!(&*bench.library.draft_for_review(), all);
        assert_eq!(bench.read("Wolf.md"), saved);
    }
    bench.library.drop_words("Gear");
    let newer = saved.replace("| Gear | Rope |", "| Gear | A lantern |");
    assert_ne!(newer, saved);
    bench.library.edit_draft(&newer);
    let refused = bench
        .undo("Undo discard of Gear in Wolf")
        .expect("the field changed");
    assert!(refused.contains("Wolf.md"));
    assert_eq!(bench.library.draft_text(), newer);
    assert_eq!(bench.library.typed("Gear"), None);
    assert_eq!(bench.library.typed("Immunities"), Some((cold, true)));
    bench.library.edit_draft(&saved);
    assert_eq!(bench.undo("Undo discard of Gear in Wolf"), None);
    assert_eq!(bench.library.typed("Gear"), Some((gear, true)));
    bench.library.drop_words("Gear");
    bench.library.set_field("Gear", "New [[link");
    assert!(!bench.undos().contains(&"Undo discard of Gear in Wolf"));
    assert_eq!(bench.library.typed("Gear"), Some(("New [[link", true)));
    bench.library.drop_words("Gear");
    bench.library.drop_words("Immunities");
    assert!(!bench.library.dirty());

    // Also after the save of an empty score, its modifier follows the next one.
    for (score, row) in [
        ("15", "| Dex | 15 | +2 | +2 |"),
        ("", "| Dex |  | +2 | +2 |"),
    ] {
        bench.library.set_field("Dex", score);
        bench.library.save();
        assert!(bench.read("Wolf.md").contains(row), "{row}");
    }
    for score in ["1", "18"] {
        bench.library.set_field("Dex", score);
    }
    let draft = bench.library.draft_text();
    assert!(draft.contains("| Dex | 18 | +4 | +4 |"), "{draft}");
    bench.library.discard();
    // The field cannot repair a row with a cell too many, so its line shows in the Markdown.
    for (row, mode) in [
        ("| Gear | Rope |", fields::Mode::Form),
        ("| Gear | Rope | Lamp |", fields::Mode::Markdown),
    ] {
        let text = saved.replace("| Gear | Rope |", row);
        bench.write("Wolf.md", &text);
        bench.watch();
        bench.open("Wolf.md");
        bench.library.show_as(fields::Mode::Form);
        let line = text.lines().position(|line| line == row).unwrap();
        bench.library.edit_line(line + 1);
        assert_eq!(bench.library.mode(), mode, "{row}");
    }

    // The first visit after a restart opens one entry, and it has the draft that the DM left.
    let words = bench.draft("Ash.md", "Later.");
    bench.open("Wolf.md");
    bench.library.recover(&mut drafts, &bench.campaigns);
    let ash = entry_file(bench.library.note(bench.at("Ash.md")).unwrap()).unwrap();
    drafts.restart();
    bench.library = Library::default();
    bench.library.read_file(ash, Some(bench.campaign.id));
    for _ in 0..2 {
        bench.frame();
        bench.library.recover(&mut drafts, &bench.campaigns);
    }
    assert_eq!(bench.library.draft_text(), words);
    assert!(bench.library.source && bench.library.dirty());
    assert_eq!(bench.library.left_drafts().count(), 0);
    assert_eq!(drafts.sources().len(), 1, "one entry has one draft");
    // The DM asks for another entry than the one with the draft.
    let wolf = entry_file(bench.library.note(bench.at("Wolf.md")).unwrap()).unwrap();
    drafts.restart();
    bench.library = Library::default();
    bench.library.read_file(wolf, Some(bench.campaign.id));
    for _ in 0..2 {
        bench.frame();
        bench.library.recover(&mut drafts, &bench.campaigns);
    }
    assert_eq!(bench.library.open_name(), Some("Wolf"));
    assert_eq!(bench.library.left_drafts().count(), 1);
    bench.open("Ash.md");
    assert_eq!(bench.library.draft_text(), words);
}

#[test]
fn a_draft_waits_for_its_package_and_the_forms_keep_their_words() {
    for left in [false, true] {
        draft_waits_for_its_package(left);
    }
}

/// `left`: the DM went on to another entry before the package went away.
fn draft_waits_for_its_package(left: bool) {
    let mut bench = Bench::new(&["Wolf"]);
    let mut drafts = Drafts::new(Some(bench.campaign.id));
    let words = bench.draft("Wolf.md", "My words.");
    let module = bench.module.clone();
    let other = create_module(&bench.dir.path().join("other"), "Other", "other").unwrap();
    fs::write(other.path.join("Birch.md"), rule("Birch")).unwrap();
    bench.campaigns.register_module(other).unwrap();
    bench.library.recover(&mut drafts, &bench.campaigns);
    if left {
        // A new package loads only while no draft is open.
        assert!(bench.library.leave_draft());
        bench.frame();
        bench.open("Birch.md");
        bench.library.recover(&mut drafts, &bench.campaigns);
    }
    bench.campaigns.unregister_module(&module).unwrap();
    if left {
        bench.frame();
    }
    restart(&mut bench, &mut drafts, |_| {});
    assert!(!bench.library.dirty(), "no other file gets the draft");
    let mut waiting = Library::waiting_sources(&drafts);
    let source = waiting.next().expect("the draft waits");
    drop(waiting);
    assert!(!source.registered(&bench.campaigns));
    let seen = source.read(&drafts).unwrap();
    assert_eq!(seen.words, words);

    let second = bench.draft("Birch.md", "Other words.");
    bench.library.package.path = "/copied/folder".into();
    bench
        .library
        .edit_new_package(|form| form.name = "Next book".into());
    bench.library.new_entry.name = "Oath".into();
    bench.library.new_entry.set_folder("House");
    restart(&mut bench, &mut drafts, |_| {});
    assert_eq!(bench.library.draft_text(), second);
    let library = &bench.library;
    assert_eq!(library.package.creation.name, "Next book");
    assert_eq!(library.package.path, "/copied/folder");
    assert_eq!(
        (&*library.new_entry.name, &*library.new_entry.folder),
        ("Oath", "House")
    );

    let slot = |drafts: &Drafts| {
        let mut waiting = Library::waiting_sources(drafts);
        waiting.find(|other| other.key() == source.key())
    };
    let source = slot(&drafts).unwrap();
    assert!(source.discard(&mut drafts, &seen));
    assert!(!source.discard(&mut drafts, &seen), "once");
    assert!(source.vacant(&drafts, &bench.library));
    drafts.restore_source(&seen);
    bench.library.discard();
    bench.library.recover(&mut drafts, &bench.campaigns);
    bench.campaigns.register_module(module).unwrap();
    bench.frame();
    bench.library.recover(&mut drafts, &bench.campaigns);
    // It does not take the page from the open entry.
    assert!(!bench.library.dirty() && bench.library.unsaved(bench.at("Wolf.md")));
    bench.open("Wolf.md");
    assert_eq!(bench.library.draft_text(), words, "the package is back");
}

#[test]
fn a_sorted_list_keeps_what_the_dm_reads_and_puts_a_missing_fact_last() {
    let mut bench = Bench::new(&[]);
    let whole = "1 (XP 200; PB +2)";
    for (name, rating) in [
        ("Ash", "3 (XP 700; PB +2)"),
        ("Bog", ""),
        ("Cur", "1/2 (XP 100; PB +2)"),
        ("Dun", "3 (XP 700; PB +2)"),
    ] {
        let text = note_text(name, "creature", None);
        assert!(text.contains(whole));
        bench.write(&format!("{name}.md"), text.replace(whole, rating));
    }
    bench.watch();
    let package = bench.module.id;
    bench.library.choose_scope(Scope::Package(package));
    bench.library.choose_section(Section::Creatures);
    bench.frame();
    let names = |bench: &Bench| {
        let found = bench.library.found().unwrap().notes().into_iter();
        let name = |at| bench.library.note(at).unwrap().name().to_owned();
        found.map(name).collect::<Vec<_>>().join(" ")
    };
    let open = |bench: &Bench| bench.library.open_note().unwrap().name().to_owned();
    assert_eq!(
        (names(&bench), open(&bench)),
        ("Ash Bog Cur Dun".into(), "Ash".into())
    );
    let rating = Some(Fact::Of(Facet::Challenge));
    bench.library.sort_by(rating);
    bench.frame();
    assert_eq!(names(&bench), "Cur Ash Dun Bog");
    assert_eq!(open(&bench), "Cur", "the list opens its first entry");
    bench.open("Bog.md");
    bench.library.sort_by(rating);
    bench.frame();
    assert_eq!(names(&bench), "Ash Dun Cur Bog", "equal ratings go by name");
    assert_eq!(open(&bench), "Bog", "the entry of the DM stays");
    // A new order keeps a draft, and a change outside gives its entry a new place.
    let draft = bench.draft("Bog.md", "It hums.");
    bench.library.sort_by(rating);
    let ash = bench.read("Ash.md").replace("3 (XP 700", "1/8 (XP 25");
    bench.write("Ash.md", ash);
    bench.watch();
    assert_eq!(names(&bench), "Cur Ash Dun Bog");
    assert_eq!(bench.library.draft_text(), draft);
    bench.library.discard();
    bench.frame();
    assert_eq!(names(&bench), "Ash Cur Dun Bog");

    // A line has five facts, and the one that sorts the list comes first.
    bench.library.choose_scope(Scope::All);
    bench.library.choose_section(Section::Creatures);
    let shrub = |bench: &mut Bench| {
        bench.frame();
        let rows = 0..bench.library.found().unwrap().len();
        let mut rows = rows.filter_map(|row| bench.library.entry_row(row, None, &[]));
        let row = rows.find(|row| row.name == "Awakened Shrub");
        let row = row.unwrap();
        let hover = row.line.whole();
        assert!(
            hover.contains("Small") && hover.contains("Forest"),
            "{hover}"
        );
        row.line.facts()
    };
    assert_eq!(shrub(&mut bench), "CR 0 · AC 9 · Max HP 10 · Plant · Small");
    bench.library.sort_by(Some(Fact::Of(Facet::Habitat)));
    assert_eq!(
        shrub(&mut bench),
        "Forest · CR 0 · AC 9 · Max HP 10 · Plant"
    );
}

#[test]
fn the_index_finds_what_a_read_of_every_note_finds() {
    let mut bench = Bench::new(&["Ash Drake", "Cinder Wolf", "Lantern"]);
    // A change of one file reads no other file again.
    let body = |bench: &Bench, path: &str| {
        let note = &bench.library.loaded.as_ref().unwrap().notes[bench.at(path)];
        note.entry.as_ref().unwrap().body.as_ptr()
    };
    let kept = body(&bench, "Lantern.md");
    let hollow = rule("Hollow") + "The drakes sleep under the bridge.\n";
    bench.write("Den/Hollow.md", hollow);
    bench.watch();
    assert_eq!(body(&bench, "Lantern.md"), kept);
    bench.library.choose_scope(Scope::All);
    let find = |bench: &mut Bench, words: &str| {
        bench.library.set_search(words);
        bench.frame();
        let found = bench.library.found().unwrap();
        let notes = &bench.library.loaded.as_ref().unwrap().notes;
        let names = found.notes().into_iter().map(|at| &notes[at]);
        let own = names.filter(|note| note.owner.editable() || words.contains(':'));
        own.map(|note| note.name().to_owned()).collect::<Vec<_>>()
    };
    let rituals = [
        "Comprehend Languages",
        "Detect Magic",
        "Detect Poison and Disease",
        "Identify",
        "Speak with Animals",
    ];
    let reactions = ["Counterspell", "Feather Fall", "Hellish Rebuke", "Shield"];
    for (words, expected) in [
        ("cinder", &["Cinder Wolf"][..]),
        ("wolf cinder", &["Cinder Wolf"]),
        ("drake", &["Ash Drake", "Hollow"]),
        ("under bridge", &["Hollow"]),
        ("den/hollow", &["Hollow"]),
        ("lanterm", &["Lantern"]),
        ("school:divination ritual:yes level:1", &rituals),
        ("casting:reaction", &reactions),
        ("nowhere", &[]),
    ] {
        let before = view::entry_work_done();
        assert_eq!(find(&mut bench, words), expected, "{words}");
        let judged = view::entry_work_done()[view::EntryWork::Scope as usize]
            - before[view::EntryWork::Scope as usize];
        assert_eq!(
            judged, 0,
            "{words}: the list already has the notes of its scope"
        );
    }
    // The other kinds hold the rest of the whole list. To count them reads none of their notes: only
    // a row of the list gets a rank.
    let mut wizard = Filter::default();
    wizard.toggle(Facet::SpellClass, "Wizard");
    let index = bench.library.loaded.as_ref().unwrap().index();
    let all = (Scope::All, Section::All);
    for word in ["", "f", "fi"] {
        use crate::matching::POSTINGS_READ;
        use splat::content::creature_filter::FACT_VISITS;
        POSTINGS_READ.set(0);
        FACT_VISITS.set(0);
        let named = index.find(all, &format!("class:wizard {word}"), &Filter::default());
        let menu = index.find(all, word, &wizard);
        assert!(!named.is_empty());
        assert_eq!(named.notes(), menu.notes(), "{word}");
        assert_eq!(
            FACT_VISITS.get(),
            0,
            "facts read for the Wizard menu and class:wizard {word}"
        );
        if word.is_empty() {
            assert_eq!(
                POSTINGS_READ.get(),
                0,
                "a filter alone reads no individual positions"
            );
        }
    }
    let mut found = |words: &str, filter: &Filter, section: Section| {
        bench.library.choose_section(section);
        bench.library.set_search(words);
        bench.library.view.search_filter = filter.clone();
        let ranks = || view::entry_work_done()[view::EntryWork::Rank as usize];
        let before = ranks();
        bench.frame();
        let hidden = bench.library.found().unwrap().hidden;
        let hidden = hidden.map_or(0, |(_, count)| count);
        let rows = bench.library.found().unwrap().len();
        (rows, hidden, ranks() - before)
    };
    for (words, filter) in [
        ("spells", Filter::default()),
        ("s", Filter::default()),
        ("dragon", Filter::default()),
        ("class:wizard", Filter::default()),
        ("spells", wizard.clone()),
        ("fire", wizard),
        ("black adult", Filter::default()),
        ("dragn", Filter::default()),
    ] {
        let (all, ..) = found(words, &filter, Section::All);
        let (own, hidden, ranked) = found(words, &filter, Section::Glossary);
        assert!(hidden > 0, "{words}: the other kinds have matches");
        assert_eq!(own + hidden, all, "{words}");
        assert_eq!(ranked, own, "{words}");
    }
    let (own, _, ranked) = found("class:wizard", &Filter::default(), Section::Spells);
    assert!(
        own > 0 && ranked == 0,
        "facts alone give no rank: {own} {ranked}"
    );
    // A kind alone reads the list of the kind, and not all the notes.
    let read = crate::matching::POSTINGS_READ.get();
    let (spells, ..) = found("type:spells", &Filter::default(), Section::All);
    let read = crate::matching::POSTINGS_READ.get() - read;
    assert!(spells > 100 && read <= spells, "{spells} {read}");
    // The index follows a save.
    bench.library.choose_section(Section::All);
    find(&mut bench, "");
    bench.draft("Lantern.md", "It shines on the bridge.");
    bench.library.save();
    assert_eq!(find(&mut bench, "shines bridge"), ["Lantern"]);
    // A pasted page has more parts than there are ranks.
    let leaves: Vec<_> = (0..250).map(|n| format!("leaf{n}")).collect();
    bench.draft(
        "Lantern.md",
        &format!("It shines on the bridge. {}", leaves.join(" ")),
    );
    bench.library.save();
    let pasted: Vec<_> = leaves.into_iter().rev().collect();
    assert_eq!(find(&mut bench, &pasted.join(" ")), ["Lantern"]);
    // The rows of the old words stay while the search runs.
    bench.library.set_search("sleep bridge");
    bench.library.begin(&bench.ctx, &mut bench.campaigns, None);
    let best = |bench: &Bench| {
        let at = bench.library.found().unwrap().note(0).unwrap();
        let note = &bench.library.loaded.as_ref().unwrap().notes[at];
        note.name().to_owned()
    };
    assert!(bench.library.searching_bodies());
    assert_eq!(best(&bench), "Lantern");
    bench.frame();
    assert_eq!(best(&bench), "Hollow");
    find(&mut bench, "");
    bench.open("Den/Hollow.md");
    bench.library.set_source(true);
    let text = bench.library.draft_text().replace("Hollow", "Quarry");
    bench.library.edit_draft(&text.replace("bridge", "mill"));
    bench.library.save();
    assert_eq!(find(&mut bench, "bridge"), ["Lantern"]);
    assert_eq!(find(&mut bench, "quarry"), ["Quarry"]);
    assert_eq!(find(&mut bench, "under mill"), ["Quarry"]);
    // Rules of one chapter with one name also have the heading near each in the list.
    let loaded = bench.library.loaded.as_ref().unwrap();
    let mut lines = std::collections::BTreeSet::new();
    for (at, note) in loaded.notes.iter().enumerate() {
        let line = format!("{} · {}", note.name(), loaded.subtitle(at, None));
        assert!(lines.insert(line.clone()), "{line}");
    }
    assert!(lines.contains("Ability Modifier · Rule · D20 Tests › Ability Checks"));
}

#[test]
fn the_words_of_a_dm_find_what_the_dm_means() {
    let mut bench = Bench::new(&[]);
    searches::write_campaign(&bench.campaign.path);
    bench
        .library
        .refresh_destination(&bench.campaign.path.clone());
    bench.frame();
    bench.library.choose_scope(Scope::All);
    searches::check('L', |words| {
        bench.library.set_search(words);
        bench.frame();
        let notes = &bench.library.loaded.as_ref().unwrap().notes;
        let found = bench.library.found().unwrap().notes().into_iter();
        found.map(|at| notes[at].name().to_owned()).collect()
    });
}

#[test]
fn a_row_names_the_end_of_its_folder_that_no_other_file_has() {
    let campaign = Campaign::local(Uuid::new_v4(), "Marches", "/marches");
    let cases: [&[(&str, &str)]; 6] = [
        &[
            ("Reach/East/Ada.md", "East/"),
            ("Reach/West/Ada.md", "West/"),
        ],
        &[
            ("Far/North/Old/Ada.md", "…/North/Old/"),
            ("Far/South/Old/Ada.md", "…/South/Old/"),
        ],
        &[
            ("East/Ada.md", "East/"),
            ("Reach/East/Ada.md", "Reach/East/"),
        ],
        &[("Ada.md", "Main folder/"), ("Reach/Ada.md", "Reach/")],
        &[
            ("Reach/Ada.md", "Reach/Ada.md"),
            ("Reach/Ada 2.md", "Ada 2.md"),
            ("West/Ada.md", "West/"),
        ],
        &[("Reach/Ada.md", "")],
    ];
    for case in cases {
        let note = |(path, _): &(&str, &str)| {
            Note::read(Owner::Campaign(campaign.clone()), path, rule("Ada"))
        };
        let mut loaded = Loaded::fixture(case.iter().map(note).collect());
        let folder = |loaded: &Loaded, at| {
            let place = (Scope::Uses, Section::Rules);
            let line = loaded.row_line(at, (place, None), None);
            line.folder.as_deref().unwrap_or_default().to_owned()
        };
        for (at, (path, end)) in case.iter().enumerate() {
            assert_eq!(folder(&loaded, at), *end, "{path}");
        }
        // A new file changes the ends once. The next draws compare no notes.
        let compared = || view::entry_work_done()[view::EntryWork::Compare as usize];
        let before = compared();
        assert!(before > 0);
        assert_eq!(folder(&loaded, 0), case[0].1);
        assert_eq!(compared(), before);
        let path = format!("Second/{}", case[0].0);
        let second = loaded.push(note(&(&path, "")));
        let end = folder(&loaded, second);
        assert!(
            end.starts_with("Second/") || end.starts_with("…/Second/"),
            "{end}"
        );
        assert_ne!(folder(&loaded, 0), end);
    }

    let marked = |clue: &FileClue, word: &str| {
        let at = clue.full().find(word).unwrap();
        assert!(
            clue.differences().contains(&at),
            "missing mark for {word} at byte {at} in {clue:?}"
        );
    };
    let dir = tempfile::tempdir().unwrap();
    let modules = [("Book One", "one"), ("Book Two", "two")].map(|(folder, namespace)| {
        create_module(&dir.path().join(folder), "Bestiary", namespace).unwrap()
    });
    let packages = modules.clone().map(Owner::Package);
    let notes = packages.iter().flat_map(|owner| {
        ["East/Ada.md", "West/Ada.md"].map(|path| Note::read(owner.clone(), path, rule("Ada")))
    });
    let mut loaded = Loaded::fixture(notes.collect());
    loaded.owners = packages.into();
    let place = (Scope::Uses, Section::Rules);
    for (at, (book, side)) in [
        ("One", "East"),
        ("One", "West"),
        ("Two", "East"),
        ("Two", "West"),
    ]
    .into_iter()
    .enumerate()
    {
        let folder = format!("Book {book}/{side}/");
        let line = loaded.row_line(at, (place, None), None);
        let clue = line.folder.as_ref().unwrap();
        assert_eq!(clue.full(), folder);
        marked(clue, book);
        marked(clue, side);
        assert!(loaded.name_with_source(at).contains(&folder));
        // A run draft stores just the label. Loading it must preserve the
        // input that a later Redo compares with the picked creature.
        let saved = serde_yaml_ng::to_value(&line.folder).unwrap();
        assert_eq!(saved, serde_yaml_ng::Value::String(folder));
        let restored: Option<FileClue> = serde_yaml_ng::from_value(saved).unwrap();
        assert_eq!(restored, line.folder);
    }

    loaded.rename_package(modules[1].id, "Other");
    let east = loaded.row_line(0, (place, None), None).folder.unwrap();
    assert_eq!(east.full(), "East/");
    marked(&east, "East");
    loaded.rename_package(modules[1].id, "Bestiary");
    let east = loaded.row_line(0, (place, None), None).folder.unwrap();
    assert_eq!(east.full(), "Book One/East/");
    marked(&east, "One");
    marked(&east, "East");

    // Creature choices show the package label even when only one file
    // in each book has that name.
    let mut rows = Vec::new();
    for module in &modules {
        for (name, lower, path) in [
            ("Ada", "ada", "Far/East/Old/Ada.md"),
            ("Ada", "ada", "Far/West/Old/Ada.md"),
            ("Bo", "bo", "Bo.md"),
        ] {
            let file = module.path.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            let text = note_text(name, "creature", None);
            rows.push((rows.len(), lower, note_id(&text).unwrap()));
            fs::write(file, text).unwrap();
        }
    }
    let catalogue = Catalogue::load(&modules, None).unwrap();
    let files: BTreeMap<_, _> = entry_files(&catalogue, rows.into_iter())
        .into_iter()
        .collect();
    assert_eq!(files.len(), 6);
    for (first, book) in [(0, "One"), (3, "Two")] {
        let source = format!("Bestiary · Book {book}");
        for (at, side) in [(first, "East"), (first + 1, "West")] {
            let clue = &files[&at];
            assert_eq!(clue.full(), format!("{source} · …/{side}/Old/"));
            marked(clue, book);
            marked(clue, side);
        }
        let bo = &files[&(first + 2)];
        assert_eq!(bo.full(), source);
        marked(bo, book);
    }
    // The two books have one title. The folder identifies the edition.
    let other = loaded.owners[1].clone();
    loaded.push(Note::read(other, "East/Ada.md", rule("Ada")));
    let place = (Scope::Uses, Section::Rules);
    let row = loaded.row_line(0, (place, None), None);
    assert_eq!(row.folder.as_deref(), Some("Book One/East/"));
    assert!(!row.needs_source, "a repeated title crowds out the edition");
}

#[test]
fn a_new_package_that_is_not_chosen_keeps_its_warning() {
    let mut bench = Bench::new(&[]);
    let folder = bench.dir.path().to_owned();
    bench.library.edit_new_package(|form| {
        form.name = "Next book".into();
        form.folder = Some(folder);
    });
    fs::remove_file(bench.campaign.path.join("Campaign.md")).unwrap();
    bench.library.create_package(&mut bench.campaigns);
    let warning = bench.library.acts.newest_first().next().unwrap();
    assert!(warning.words.starts_with("Created “Next book” in "));
    assert!(matches!(warning.attention, Some(design::Tone::Warning)));
}
