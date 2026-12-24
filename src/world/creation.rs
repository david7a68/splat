//! The new note that a value names. One plan says what Create does. The picker, the form for a type
//! and the write read it, so that they give one answer.
use super::*;

const PLACE_CHANGED: &str = "The place changed. Choose a place again.";

/// What Create does with a typed name in a value of a note.
#[derive(Clone, Debug, PartialEq)]
pub enum Creation {
    /// Makes the file at `path`. `link` goes into the value: at the end of a list, else in place of
    /// the link there. With no `link`, a link of the value finds no note now and finds the new one.
    /// Its words stay.
    Makes {
        path: String,
        link: Option<String>,
    },
    /// A note has the name already: as its name, as an alias or as the name of its file. It has it
    /// for each type of the new note.
    Taken(String),
    Refused(String),
}

impl Creation {
    pub fn of(index: &ContentIndex, note: Uuid, key: &str, new: &FieldCreation) -> Self {
        // The typed words can be a path. The new note has the last part as its name.
        let title = entry_title(&new.name);
        // A link also finds the name of the file, which has no `#`, `?` or `:`.
        let file = sessions::file_safe(title);
        let named = |name: &str| index.notes_named(name).first().copied();
        let taken = named(title).or_else(|| named(&file));
        if let Some(at) = taken.or_else(|| index.note_with_file(&file)) {
            let entry = &index.items[at].entry;
            return Self::Taken(format!(
                "{} has this name already. Choose “{}”, or change the name.",
                entry.path, entry.name
            ));
        }
        if let Some(path) = index.unread_with_file(&file) {
            return Self::Taken(format!(
                "{path} has this name already, and Splat cannot read it. Repair that file, or change the name."
            ));
        }
        Self::free(index, (note, key), title, new).unwrap_or_else(Self::Refused)
    }

    fn free(
        index: &ContentIndex,
        (note, key): (Uuid, &str),
        title: &str,
        new: &FieldCreation,
    ) -> Result<Self, String> {
        let FieldCreation { name, kind, place } = new;
        let asks_place = field_creation(key).is_some_and(|new| new.kind() == WorldType::LOCATION);
        if asks_place && !can_be_place(kind) {
            return Err(format!(
                "A note of type {} cannot be a place. Choose Location or one of your own types.",
                type_label(kind)
            ));
        }
        if let Some(place) = *place {
            if place_loops(index, (note, key), new, place) {
                return Err(PLACE_LOOP.into());
            }
            SuggestedPlace::picked(index, place).ok_or(PLACE_CHANGED)?;
        }
        let path = destination(index, name, kind)?;
        let at = index.position(note).ok_or(reader::NOT_SHOWN)?;
        let item = &index.items[at];
        if !edit::editable(item, index) {
            return Err(format!(
                "Splat cannot change {}. Check the file first.",
                item.entry.path
            ));
        }
        let new = note_entry(&path, title, String::new());
        let link = match finds(index, &item.entry, key, &new) {
            true => None,
            false => Some(new_note_link(index, title, &path)?),
        };
        Ok(Self::Makes { path, link })
    }

    /// The new file and the link to it, or why there is none.
    pub fn made(self) -> Result<(String, Option<String>), String> {
        match self {
            Self::Makes { path, link } => Ok((path, link)),
            Self::Taken(why) | Self::Refused(why) => Err(why),
        }
    }
}

pub(super) const PLACE_LOOP: &str = "This would create a place loop. Choose another place.";

/// The links that a value holds: those of its list, or its one link.
pub(super) fn held<'a>(entry: &'a Entry, key: &str) -> &'a [Value] {
    reader_field(entry, key).map_or(&[], |value| {
        let list = value.as_sequence().map(Vec::as_slice);
        list.unwrap_or(std::slice::from_ref(value))
    })
}

/// Whether a link of the value leads to the new note.
fn finds(index: &ContentIndex, entry: &Entry, key: &str, new: &Entry) -> bool {
    let mut links = held(entry, key).iter();
    links.any(|link| index.will_lead_to(link, new))
}

/// Whether the new note would be in itself, when it goes into `place`. `note` goes into it for the
/// value `in`, and so does each note with a link that will lead to it.
pub fn place_loops(
    index: &ContentIndex,
    (note, key): (Uuid, &str),
    new: &FieldCreation,
    place: Uuid,
) -> bool {
    let path = new_entry_path(Some(index), &new.name, &new.kind);
    let new = note_entry(&path, entry_title(&new.name), String::new());
    let mut above = index.position(place);
    while let Some(at) = above {
        let entry = &index.items[at].entry;
        if (key == "in" && entry.id == note)
            || index.in_place_loop(entry.id)
            || finds(index, entry, "in", &new)
        {
            return true;
        }
        above = index.place_of(entry.id);
    }
    false
}

/// Whether a note of this type can be the place of another: a location, or a note of the campaign's
/// own type, such as a region. The lists and the new notes ask this.
pub fn can_be_place(kind: &WorldType) -> bool {
    let own = !kind.is_none() && kind.definition().is_none() && !is_group(kind);
    own || *kind == WorldType::LOCATION
}

/// The link to a new note: its name when that finds it, else its path.
fn new_note_link(index: &ContentIndex, name: &str, relative: &str) -> Result<String, String> {
    let stem = sessions::file_safe(name);
    let taken =
        index.has_file_named(&stem) || !matches!(index.resolve_link(name, None), Go::Missing(_));
    if stem == name && !taken && !name.contains(['#', '|', '[', ']', '^']) {
        return Ok(format!("[[{name}]]"));
    }
    let path = relative.trim_end_matches(".md");
    if path.contains(['#', '|', '[', ']', '^']) {
        return Err(format!(
            "A link cannot name {relative}, because its path has #, |, [, ] or ^."
        ));
    }
    if index.has_file_named(path) {
        return Err(format!(
            "A link cannot tell {relative} from another file of that name. Change the name, then try again."
        ));
    }
    let shown: String = name
        .chars()
        .filter(|c| !matches!(c, '|' | '[' | ']'))
        .collect();
    Ok(format!("[[{path}|{shown}]]"))
}

/// A note that the write of a value makes, after the checks of the disk.
pub(super) struct PlannedNote {
    id: Uuid,
    relative: String,
    name: String,
    kind: WorldType,
    text: String,
    /// The name of that place.
    within: Option<String>,
}

impl PlannedNote {
    /// The new note and the link to it, when the value gets one.
    pub(super) fn of(
        campaign: &Campaign,
        index: &ContentIndex,
        (note, key): (Uuid, &str),
        new: FieldCreation,
    ) -> Result<(Option<String>, Self), String> {
        let (_, link) = Creation::of(index, note, key, &new).made()?;
        let relative = planned_entry(campaign, Some(index), &new.name, &new.kind)?;
        let place = |id| SuggestedPlace::picked(index, id)?.checked_link(campaign, index);
        let place = new.place.map(|id| place(id).ok_or(PLACE_CHANGED));
        let place = place.transpose()?.map(|place| ("in", place));
        let within = new.place.and_then(|id| SuggestedPlace::picked(index, id));
        let id = crate::hermetic::new_uuid();
        let text = new_text(campaign, id, place, &new.name, &new.kind, "")?;
        // The template can give the note another name that the value has.
        let made = Entry::parse(&relative, &text).ok();
        let entry = index.position(note).map(|at| &index.items[at].entry);
        let found = made.zip(entry);
        let found = found.is_some_and(|(made, entry)| finds(index, entry, key, &made));
        let link = link.filter(|_| !found);
        let planned = Self {
            id,
            within: within.map(|place| place.name),
            relative,
            name: new.name,
            kind: new.kind,
            text,
        };
        Ok((link, planned))
    }

    pub(super) fn within(&self) -> Option<&str> {
        self.within.as_deref()
    }

    /// What the result says of the new note. The DM sees where it went.
    pub(super) fn words(&self) -> Option<String> {
        let place = self.within.as_ref()?;
        Some(format!("Made “{}” in {place}.", entry_title(&self.name)))
    }

    pub(super) fn make(
        self,
        texts: &texts::Texts,
        campaign: &Campaign,
    ) -> Result<MadeNote, String> {
        let made = create_at(
            campaign,
            self.id,
            self.relative,
            &self.name,
            &self.kind,
            self.text,
        )?;
        texts.file_written(&campaign.path.join(&made.relative));
        Ok(made)
    }
}
