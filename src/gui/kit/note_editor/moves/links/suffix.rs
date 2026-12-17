//! A link has three parts. Search for its file, complete its heading or block
//! within that file, and keep the label exactly as the DM wrote it.
use super::{BEST, Detail, Found, LinkKey, LinkView, NoteKey, NoteLinks, PickerRow};
use splat::content::links::LinkText;

pub(super) fn destination(
    source: &str,
    at: usize,
    from: Option<&crate::lookup::NoteFile>,
    links: Option<&NoteLinks>,
) -> Option<(String, Option<String>)> {
    use crate::markdown_view::LinkTarget;
    let written = crate::gui::kit::markdown_source::written_target(source, at)?;
    let target = match written {
        LinkTarget::Note(target) => target,
        LinkTarget::Relative(path) => {
            let path = splat::content::links::RelativePath::of(&path)?;
            format!("{}{}", path.path, path.section)
        }
        _ => return None,
    };
    let link = query(&target, links);
    if link.name.is_empty() && link.heading.is_some() {
        return Some((target, None));
    }
    Some((
        crate::world::repair_name(link.name, from),
        link.heading.map(str::to_owned),
    ))
}

pub(super) fn query<'a>(words: &'a str, links: Option<&NoteLinks>) -> LinkText<'a> {
    links.map_or_else(|| LinkText::of(words), |links| links.link_text(words))
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Section {
    pub(super) file: Option<NoteKey>,
    pub(super) anchor: String,
    repeated: bool,
}

impl Section {
    pub(super) fn row(&self) -> PickerRow<LinkKey> {
        let detail = match &self.file {
            _ if self.repeated => Detail::Words("First match. Use a block ID for others.".into()),
            Some(NoteKey::File { path, .. }) => Detail::Path(path.clone()),
            _ => Detail::Words("This note".into()),
        };
        PickerRow {
            words: format!("#{}", self.anchor).into(),
            detail: Some(detail),
            key: LinkKey::Section(self.clone()),
        }
    }
}

/// The search field folds case for matching. Pick the original heading or block
/// spelling. Keep the file picker for an ambiguous title or a missing note.
pub(super) fn sections(view: &LinkView, typed: LinkText<'_>) -> Option<Found> {
    let part = typed.heading?;
    let other;
    let (file, anchors) = if typed.name.is_empty() {
        (None, view.local.as_ref()?)
    } else {
        let (key, found) = view.links.as_ref()?.sections(typed.name)?;
        other = found;
        (Some(key), &other)
    };
    use splat_content_ui::note_draft::headings::LinkHeading;
    let mut seen = std::collections::HashMap::new();
    for anchor in anchors {
        seen.entry(LinkHeading::of_link(anchor))
            .and_modify(|repeated| *repeated = true)
            .or_insert(false);
    }
    let mut candidates: Vec<_> = anchors
        .iter()
        .filter_map(|anchor| {
            let repeated = seen.remove(&LinkHeading::of_link(anchor))?;
            let lower = anchor.to_lowercase();
            lower.contains(part).then_some((
                (lower != part, !lower.starts_with(part)),
                (anchor, repeated),
            ))
        })
        .collect();
    candidates.sort_by_key(|(rank, _)| *rank);
    let total = candidates.len();
    view.found.set((total.min(BEST), total));
    Some(Found::Sections(
        candidates
            .into_iter()
            .take(BEST)
            .map(|(_, (anchor, repeated))| Section {
                repeated,
                file: file.clone(),
                anchor: anchor.clone(),
            })
            .collect(),
    ))
}
