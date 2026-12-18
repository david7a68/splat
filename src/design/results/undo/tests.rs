//! The rule for one Undo (AGENTS.md, Undo), with a fixed trace and a two-object model.
use super::*;
use splat_campaign::file_batch::{Change, outside};

const OBJECTS: [&str; 2] = ["a", "b"];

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

#[derive(Clone, Copy, Debug)]
enum Move {
    Record(&'static str, &'static str),
    /// A change by hand that the store is not told of.
    Edit(&'static str, &'static str),
    /// A change by hand, then the store's check of each act (`changed`).
    Told(&'static str, &'static str),
    /// A press with the ticket of the act recorded `n`th (from 0).
    Press(usize),
    Answered(&'static str),
    End(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PressResult {
    Done,
    Refused,
    Gone,
}

fn apply<W: World>(world: &mut W, tickets: &mut Vec<Ticket>, step: Move) -> Option<PressResult> {
    match step {
        Move::Record(object, words) => {
            let act = world.act(object, words);
            tickets.push(world.store().record(act));
        }
        Move::Edit(object, words) => world.change(object, words),
        Move::Told(object, words) => {
            world.change(object, words);
            changed(world, W::store);
        }
        Move::Answered(object) => answered(world, W::store, |act| act.object() == object),
        Move::End(object) => world.store().end(&object),
        Move::Press(index) => {
            return Some(
                match press(world, W::store, &tickets[index], &(), |_, _| Ok(())) {
                    Undone::Done(..) => PressResult::Done,
                    Undone::Refused => PressResult::Refused,
                    Undone::Gone => PressResult::Gone,
                },
            );
        }
    }
    None
}

fn status(refused: bool) -> &'static str {
    if refused { "refused" } else { "open" }
}

fn shown<W: World>(world: &mut W, object: &'static str) -> &'static str {
    world
        .store()
        .get(&object)
        .map_or("ended", |act| status(act.refusal().is_some()))
}

/// Each move, then the state of the acts on `a` and `b`, and their words.
fn fixed_trace<W: World>(mut world: W) {
    use Move::*;
    use PressResult::*;
    let table = [
        (Record("a", "two"), None, "open ended", "two one"),
        (Record("b", "two"), None, "open open", "two two"),
        // A press also ends another act that no longer stands, and leaves its words.
        (Edit("b", "other"), None, "open open", "two other"),
        (Press(0), Some(Done), "ended ended", "one other"),
        (Record("a", "two"), None, "open ended", "two other"),
        (Edit("a", "hand"), None, "open ended", "hand other"),
        (Press(2), Some(Refused), "refused ended", "hand other"),
        // The answer outlives a change, and a stale ticket reaches nothing.
        (Told("b", "else"), None, "refused ended", "hand else"),
        (Press(0), Some(Gone), "refused ended", "hand else"),
        // The next act on the object ends the answer, and the act that no longer stands.
        (Answered("a"), None, "ended ended", "hand else"),
        (Record("a", "three"), None, "open ended", "three else"),
        // A change of another object leaves the act; a change of its own ends it.
        (Told("b", "other"), None, "open ended", "three other"),
        (Told("a", "hand"), None, "ended ended", "hand other"),
        (Record("a", "four"), None, "open ended", "four other"),
        // The next act of another kind ends the act: its ticket reaches nothing.
        (End("a"), None, "ended ended", "four other"),
        (Press(4), Some(Gone), "ended ended", "four other"),
        // The original ticket works again when the words return and the refusal ends.
        (Record("a", "two"), None, "open ended", "two other"),
        (Edit("a", "hand"), None, "open ended", "hand other"),
        (Press(5), Some(Refused), "refused ended", "hand other"),
        (Told("a", "two"), None, "refused ended", "two other"),
        (Answered("a"), None, "open ended", "two other"),
        (Press(5), Some(Done), "ended ended", "four other"),
        // Restoring earlier words cannot revive a replaced ticket.
        (Record("a", "three"), None, "open ended", "three other"),
        (Record("a", "one"), None, "open ended", "one other"),
        (Edit("a", "three"), None, "open ended", "three other"),
        (Press(6), Some(Gone), "open ended", "three other"),
        (Told("a", "one"), None, "open ended", "one other"),
        (Press(7), Some(Done), "ended ended", "three other"),
    ];
    let mut tickets = Vec::new();
    let mut last_ticket = [None; 2];
    for (step, result, states, words) in table {
        assert_eq!(apply(&mut world, &mut tickets, step), result, "{step:?}");
        if let Record(object, _) = step {
            last_ticket[at(object)] = Some(tickets.len() - 1);
        }
        let now = OBJECTS.map(|object| shown(&mut world, object)).join(" ");
        let said = OBJECTS.map(|object| world.words(object)).join(" ");
        assert_eq!((now.as_str(), said.as_str()), (states, words), "{step:?}");
        for (object, state) in OBJECTS.into_iter().zip(states.split_whitespace()) {
            if let Some(ticket) = last_ticket[at(object)] {
                let owner = world
                    .store()
                    .get_by(&tickets[ticket])
                    .map(|act| act.value().object());
                assert_eq!(owner, (state != "ended").then_some(object), "{step:?}");
            }
        }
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
        outside::write(self.0.path().join(of), words).unwrap();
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
    fixed_trace(Rows(
        vec![Row("a", one()), Row("b", one())],
        Undos::default(),
    ));
    let mut files = Files(tempfile::tempdir().unwrap(), Undos::default());
    files.change("a", "one");
    files.change("b", "one");
    fixed_trace(files);
    fixed_trace(Form([one(), one()], Undos::default()));
}
