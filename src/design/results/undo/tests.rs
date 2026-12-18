//! The model of one Undo (AGENTS.md, Undo), as a table, for each ready-made act.
use super::*;
use splat_campaign::file_batch::{self, Change, Written};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Id(&'static str);

impl Owner for Id {
    type Scope = ();
    fn scope(&self) -> &() {
        &()
    }
}

/// Two objects, `a` (the act's) and `b` (another in the same world), and the store.
trait World: Sized {
    type Act: Act<World = Self, Object = Id>;
    fn store(&mut self) -> &mut Undos<Self::Act>;
    /// The DM's act on `a`: its words become `words`.
    fn act(&mut self, words: &str) -> Self::Act;
    /// The words of `of` changed by hand (an editor, a sync).
    fn change(&mut self, of: &str, words: &str);
    fn words(&self, of: &str) -> String;
}

#[derive(Debug)]
enum Move {
    Record(&'static str),
    Change(&'static str, &'static str),
    Changed,
    /// A press with the ticket of the act recorded `n`th (from 0), and what it did.
    Press(usize, &'static str),
    Answered,
    End,
}

/// Each move, then the act's state and the words of `a`.
fn model<W: World>(mut world: W) {
    use Move::*;
    let table = [
        (Record("two"), "open", "two"),
        (Change("b", "other"), "open", "two"),
        (Changed, "open", "two"),
        (Press(0, "done"), "ended", "one"),
        (Record("two"), "open", "two"),
        (Change("a", "by hand"), "open", "by hand"),
        (Press(1, "refused"), "refused", "by hand"),
        // The answer outlives the change that caused it; a stale ticket reaches nothing.
        (Changed, "refused", "by hand"),
        (Press(0, "gone"), "refused", "by hand"),
        // The next act on the object ends the answer, and the act that no longer stands.
        (Answered, "ended", "by hand"),
        (Record("three"), "open", "three"),
        (Change("a", "by hand"), "open", "by hand"),
        (Changed, "ended", "by hand"),
        (Record("four"), "open", "four"),
        (End, "ended", "four"),
        (Press(3, "gone"), "ended", "four"),
    ];
    let mut tickets = Vec::new();
    for (step, state, words) in table {
        match step {
            Record(words) => {
                let act = world.act(words);
                tickets.push(world.store().record(act));
            }
            Change(of, words) => world.change(of, words),
            Changed => changed(&mut world, W::store),
            Answered => answered(&mut world, W::store, |act| act.object() == Id("a")),
            End => world.store().end(&Id("a")),
            Press(n, did) => {
                let got = match press(&mut world, W::store, &tickets[n], &(), |_, _| Ok(())) {
                    Undone::Done(..) => "done",
                    Undone::Refused => "refused",
                    Undone::Gone => "gone",
                };
                assert_eq!(got, did, "{step:?}");
            }
        }
        let now = match world.store().get(&Id("a")) {
            None => "ended",
            Some(shown) if shown.refusal().is_some() => "refused",
            Some(_) => "open",
        };
        assert_eq!((now, world.words("a").as_str()), (state, words), "{step:?}");
    }
    assert_eq!(world.words("b"), "other", "the other object's change stays");
}

/// `a` and `b` in a world of two.
fn at(of: &str) -> usize {
    usize::from(of == "b")
}

#[derive(Clone, Debug, PartialEq)]
struct Row(&'static str, String);

impl Item for Row {
    fn id(&self) -> &str {
        self.0
    }
}

/// A plain list of structs in memory: a piece table with no words between its items.
struct Rows(Vec<Row>, Undos<RowAct>);

struct RowAct(ItemAct<Row>);

impl Act for RowAct {
    type Object = Id;
    type World = Rows;
    type Done = ();
    fn object(&self) -> Id {
        Id(self.0.after.0)
    }
    fn stands(&self, rows: &Rows) -> Result<(), Refusal> {
        let file = File::SessionNote;
        let refusal = nothing_put_back(Cause::ChangedAfter(file), file);
        self.0.stands(&rows.0).then_some(()).ok_or(refusal)
    }
    fn put_back(&self, rows: &mut Rows) -> Result<(), Refusal> {
        self.0.put_back(&mut rows.0);
        Ok(())
    }
}

impl World for Rows {
    type Act = RowAct;
    fn store(&mut self) -> &mut Undos<RowAct> {
        &mut self.1
    }
    fn act(&mut self, words: &str) -> RowAct {
        let before = std::mem::replace(&mut self.0[0].1, words.to_owned());
        let before = Row("a", before);
        RowAct(ItemAct {
            after: self.0[0].clone(),
            how: How::Edit(before),
        })
    }
    fn change(&mut self, of: &str, words: &str) {
        self.0[at(of)].1 = words.to_owned();
    }
    fn words(&self, of: &str) -> String {
        self.0[at(of)].1.clone()
    }
}

/// Whole files on disk.
struct Files(tempfile::TempDir, Undos<FileUndo<Files, Id>>);

impl World for Files {
    type Act = FileUndo<Files, Id>;
    fn store(&mut self) -> &mut Undos<Self::Act> {
        &mut self.1
    }
    fn act(&mut self, words: &str) -> Self::Act {
        let (path, after) = (self.0.path().join("a"), Some(words.as_bytes().to_vec()));
        let before = std::fs::read(&path).ok();
        let act = FileAct::write(vec![Change {
            path,
            before,
            after,
        }])
        .unwrap();
        FileUndo::new(Id("a"), act, File::SessionNote, ())
    }
    fn change(&mut self, of: &str, words: &str) {
        let path = self.0.path().join(of);
        let before = std::fs::read(&path).ok();
        let written = file_batch::write(&path, before.as_deref(), words.as_bytes());
        assert!(matches!(written, Written::Done(_)));
    }
    fn words(&self, of: &str) -> String {
        std::fs::read_to_string(self.0.path().join(of)).unwrap()
    }
}

/// A form's values in memory.
struct Form([String; 2], Undos<Swap<Form, Id, String>>);

impl Holds<Id, String> for Form {
    fn value(&self, object: &Id) -> &String {
        &self.0[at(object.0)]
    }
    fn set(&mut self, object: &Id, value: String) {
        self.0[at(object.0)] = value;
    }
}

impl World for Form {
    type Act = Swap<Form, Id, String>;
    fn store(&mut self) -> &mut Undos<Self::Act> {
        &mut self.1
    }
    fn act(&mut self, words: &str) -> Self::Act {
        let before = std::mem::replace(&mut self.0[0], words.to_owned());
        Swap::new(Id("a"), before, words.to_owned(), File::SessionNote)
    }
    fn change(&mut self, of: &str, words: &str) {
        self.0[at(of)] = words.to_owned();
    }
    fn words(&self, of: &str) -> String {
        self.0[at(of)].clone()
    }
}

/// The same moves for an item of a list, whole files and a value in memory.
#[test]
fn every_act_follows_one_model() {
    let one = || "one".to_owned();
    model(Rows(
        vec![Row("a", one()), Row("b", one())],
        Undos::default(),
    ));
    let mut files = Files(tempfile::tempdir().unwrap(), Undos::default());
    files.change("a", "one");
    files.change("b", "one");
    model(files);
    model(Form([one(), one()], Undos::default()));
}
