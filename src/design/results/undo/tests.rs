//! The model of one Undo (AGENTS.md, Undo), as a table, for each ready-made act.
use super::*;
use splat_campaign::file_batch::{self, Change, Written};

impl Owner for &'static str {
    type Scope = ();
    fn scope(&self) -> &() {
        &()
    }
}

/// Two objects, `a` and `b`, in one world with the store of their acts.
trait World: Sized {
    type Act: Act<World = Self, Object = &'static str>;
    fn store(&mut self) -> &mut Undos<Self::Act>;
    /// The DM's act on `of`: its words become `words`.
    fn act(&mut self, of: &'static str, words: &str) -> Self::Act;
    /// The words of `of` changed by hand (an editor, a sync).
    fn change(&mut self, of: &str, words: &str);
    fn words(&self, of: &str) -> String;
}

#[derive(Debug)]
enum Move {
    Record(&'static str, &'static str),
    /// A change by hand that the store is not told of.
    Edit(&'static str, &'static str),
    /// A change by hand, then the store's check of each act (`changed`).
    Told(&'static str, &'static str),
    /// A press with the ticket of the act recorded `n`th (from 0), and what it did.
    Press(usize, &'static str),
    Answered,
    End,
}

/// Each move, then the state of the acts on `a` and `b`, and their words.
fn model<W: World>(mut world: W) {
    use Move::*;
    let table = [
        (Record("a", "two"), ["open", "ended"], ["two", "one"]),
        (Record("b", "two"), ["open", "open"], ["two", "two"]),
        // A press also ends another act that no longer stands, and leaves its words.
        (Edit("b", "other"), ["open", "open"], ["two", "other"]),
        (Press(0, "done"), ["ended", "ended"], ["one", "other"]),
        (Record("a", "two"), ["open", "ended"], ["two", "other"]),
        (
            Edit("a", "by hand"),
            ["open", "ended"],
            ["by hand", "other"],
        ),
        (
            Press(2, "refused"),
            ["refused", "ended"],
            ["by hand", "other"],
        ),
        // The answer outlives a change, and a stale ticket reaches nothing.
        (Told("b", "else"), ["refused", "ended"], ["by hand", "else"]),
        (Press(0, "gone"), ["refused", "ended"], ["by hand", "else"]),
        // The next act on the object ends the answer, and the act that no longer stands.
        (Answered, ["ended", "ended"], ["by hand", "else"]),
        (Record("a", "three"), ["open", "ended"], ["three", "else"]),
        // A change of another object leaves the act; a change of its own ends it.
        (Told("b", "other"), ["open", "ended"], ["three", "other"]),
        (
            Told("a", "by hand"),
            ["ended", "ended"],
            ["by hand", "other"],
        ),
        (Record("a", "four"), ["open", "ended"], ["four", "other"]),
        (End, ["ended", "ended"], ["four", "other"]),
    ];
    let mut tickets = Vec::new();
    for (step, states, words) in table {
        match step {
            Record(of, words) => {
                let act = world.act(of, words);
                tickets.push(world.store().record(act));
            }
            Edit(of, words) => world.change(of, words),
            Told(of, words) => {
                world.change(of, words);
                changed(&mut world, W::store);
            }
            Answered => answered(&mut world, W::store, |act| act.object() == "a"),
            End => world.store().end(&"a"),
            Press(n, did) => {
                let got = match press(&mut world, W::store, &tickets[n], &(), |_, _| Ok(())) {
                    Undone::Done(..) => "done",
                    Undone::Refused => "refused",
                    Undone::Gone => "gone",
                };
                assert_eq!(got, did, "{step:?}");
            }
        }
        let mut state = |of| match world.store().get(&of) {
            None => "ended",
            Some(shown) if shown.refusal().is_some() => "refused",
            Some(_) => "open",
        };
        let now = [state("a"), state("b")];
        let said = [world.words("a"), world.words("b")];
        assert_eq!((now, said), (states, words.map(str::to_owned)), "{step:?}");
    }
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
    type Object = &'static str;
    type World = Rows;
    type Done = ();
    fn object(&self) -> &'static str {
        self.0.after.0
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
    fn act(&mut self, of: &'static str, words: &str) -> RowAct {
        let before = std::mem::replace(&mut self.0[at(of)].1, words.to_owned());
        let after = self.0[at(of)].clone();
        RowAct(ItemAct {
            after,
            how: How::Edit(Row(of, before)),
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
struct Files(tempfile::TempDir, Undos<FileUndo<Files, &'static str>>);

impl World for Files {
    type Act = FileUndo<Files, &'static str>;
    fn store(&mut self) -> &mut Undos<Self::Act> {
        &mut self.1
    }
    fn act(&mut self, of: &'static str, words: &str) -> Self::Act {
        let (path, after) = (self.0.path().join(of), Some(words.as_bytes().to_vec()));
        let before = std::fs::read(&path).ok();
        let act = FileAct::write(vec![Change {
            path,
            before,
            after,
        }])
        .unwrap();
        FileUndo::new(of, act, File::SessionNote, ())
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
struct Form([String; 2], Undos<Swap<Form, &'static str, String>>);

impl Holds<&'static str, String> for Form {
    fn value(&self, object: &&'static str) -> &String {
        &self.0[at(object)]
    }
    fn set(&mut self, object: &&'static str, value: String) {
        self.0[at(object)] = value;
    }
}

impl World for Form {
    type Act = Swap<Form, &'static str, String>;
    fn store(&mut self) -> &mut Undos<Self::Act> {
        &mut self.1
    }
    fn act(&mut self, of: &'static str, words: &str) -> Self::Act {
        let before = std::mem::replace(&mut self.0[at(of)], words.to_owned());
        Swap::new(of, before, words.to_owned(), File::SessionNote)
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
