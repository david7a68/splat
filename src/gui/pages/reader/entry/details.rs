//! The parts of an entry's text: facts, prose and headings, planned once and drawn in order.
use super::parts::{detail, fact, identity, item};
use super::stat_block::{Prose, Spells, draw_prose};
use super::{LibraryWidth, Out, prose_text};
use crate::design::reader::human_label;
use crate::gui::kit;
use crate::gui::theme::{S, Type, XS, colors};
use crate::library::presentation::{self, ReadingSection};
use crate::library::{class, creature, reader};
use gpui::{AnyElement, IntoElement, ParentElement, SharedString, Styled, div, px};
use pulldown_cmark::{Event, Options, Tag, TagEnd};
use serde_yaml_ng::Value;
use splat::content::{Entry, spell::is_description};
use splat_content::markdown_events::offset_events;
use std::sync::Arc;

pub(super) enum Part {
    NextColumn,
    Identity(SharedString),
    Facts(Vec<(String, String)>),
    Heading(SharedString),
    Prose(SharedString),
    Spell(reader::SpellDisplay),
    Sections(SharedString),
    Rules(Prose),
}

impl Part {
    fn prose(&self) -> Option<&str> {
        match self {
            Self::Prose(text) | Self::Sections(text) => Some(text),
            Self::Spell(spell) => Some(&spell.description),
            _ => None,
        }
    }
}

fn has_wide_table(words: &str) -> bool {
    words.contains('|')
        && offset_events(words, Options::ENABLE_TABLES).any(|(event, range)| {
            matches!(event, Event::Start(Tag::Table(columns))
                if columns.len() > 2 || words[range].lines().any(|line| line.len() > 60))
        })
}

pub(super) fn library_columns(parts: &mut Vec<Part>, three: bool) -> LibraryWidth {
    if parts.iter().filter_map(Part::prose).any(has_wide_table) {
        return LibraryWidth::Full;
    }
    let last = parts.iter().rposition(|part| part.prose().is_some());
    let Some((at, words)) = last.and_then(|at| Some((at, parts[at].prose()?))) else {
        return LibraryWidth::Pair;
    };
    if words.len() < 480 || words.contains("<!-- splat:") {
        return LibraryWidth::Pair;
    }
    let events = offset_events(words, Options::ENABLE_TABLES);
    if events.reference_definitions().iter().next().is_some() {
        return LibraryWidth::Pair;
    }
    let (mut depth, mut after_heading) = (0, false);
    let mut breaks = Vec::new();
    for (event, range) in events {
        match event {
            Event::Start(tag) => {
                let heading = matches!(tag, Tag::Heading { .. });
                if depth == 0 && !after_heading && (heading || matches!(tag, Tag::Paragraph)) {
                    let minor = !heading && !words[range.start..].starts_with("**");
                    breaks.push((minor, range.start));
                }
                depth += 1;
            }
            Event::End(tag) => {
                depth -= 1;
                if depth == 0 {
                    after_heading = matches!(tag, TagEnd::Heading(_));
                }
            }
            _ => {}
        }
    }
    let length = words.len();
    let near = |target: usize, margin: usize| {
        breaks
            .iter()
            .filter(|(_, at)| at.abs_diff(target) <= margin)
            .min_by_key(|(minor, at)| (*minor, at.abs_diff(target)))
            .map(|(_, at)| *at)
    };
    let margin = length / 6;
    let thirds = near(length / 3, margin)
        .zip(near(2 * length / 3, margin))
        .filter(|(left, right)| three && length >= 720 && *right >= left + margin);
    let (width, splits) = match (thirds, near(length / 2, length / 4)) {
        (Some((left, right)), _) => (LibraryWidth::Triple, vec![left, right]),
        (None, Some(half)) => (LibraryWidth::Pair, vec![half]),
        (None, None) => return LibraryWidth::Pair,
    };
    let mut columns = Vec::new();
    let mut from = 0;
    for to in splits.into_iter().chain([length]) {
        let text = words[from..to].trim_end().to_owned();
        columns.push(match &parts[at] {
            Part::Spell(spell) if from == 0 => Part::Spell(reader::SpellDisplay {
                description: text.into(),
                ..spell.clone()
            }),
            Part::Sections(_) => Part::Sections(text.into()),
            _ => Part::Prose(text.into()),
        });
        if to < length {
            columns.push(Part::NextColumn);
        }
        from = to;
    }
    parts.splice(at..=at, columns);
    width
}

pub(super) fn creature_parts(entry: &Entry, sections: &[ReadingSection<'_>]) -> Vec<Part> {
    let mut parts = Vec::new();
    for section in sections {
        let body = creature::section_prose(entry, section);
        if body.trim().is_empty() {
            continue;
        }
        if !["Source text", "Overview"].contains(&&*section.title) {
            parts.push(Part::Heading(section.title.clone().into()));
        }
        parts.push(Part::Rules(Prose::new(&entry.body, &body)));
    }
    parts
}

pub(super) fn plan(
    entry: Option<&Entry>,
    sections: &[ReadingSection<'_>],
    builtin: bool,
    has_reading: bool,
) -> Vec<Part> {
    let mut parts = Vec::new();
    let table_stats = entry.filter(|e| ["spell", "item"].contains(&e.kind.as_str()));
    let clean_body = table_stats.map(|entry| {
        let mut body = String::new();
        for section in sections {
            kit::markdown::push_section(&mut body, &section.title, section.body);
        }
        splat::content::stat_blocks::reading_body(entry, &body)
    });
    let clean = clean_body
        .as_deref()
        .map(|body| presentation::reading_sections(body, ""));
    let sections = clean.as_deref().unwrap_or(sections);
    if let Some(entry) = entry {
        if let Some(summary) = reader::item_summary_parts(entry, None) {
            if !summary.identity.is_empty() {
                parts.push(Part::Identity(summary.identity.into()));
            }
            parts.push(Part::Facts(summary.facts));
            parts.push(Part::Facts(summary.details));
        }
        let (groups, completion) = reader::preparation_parts(entry);
        parts.extend(groups.into_iter().map(Part::Facts));
        parts.extend(completion.map(|mode| Part::Facts(vec![("Completion".into(), mode)])));
    }
    let mut spell = entry
        .and_then(Entry::spell)
        .map(|spell| Part::Spell(reader::SpellDisplay::new(&spell, builtin)));
    if !sections.iter().any(|s| is_description(&s.title)) {
        parts.extend(spell.take());
    }
    let mut run = String::new();
    let flush = |parts: &mut Vec<Part>, run: &mut String| {
        if !run.is_empty() {
            parts.push(Part::Sections(std::mem::take(run).into()));
        }
    };
    for section in sections {
        if is_description(&section.title)
            && let Some(display) = spell.take()
        {
            flush(&mut parts, &mut run);
            parts.push(display);
            continue;
        }
        let source = section.title == "Source text";
        if !presentation::visible_reading_section(section)
            || section.body.contains("<!-- splat:")
            || source
                && (has_reading
                    || entry.is_some_and(|e| reader::represented_item_source(e, section.body)))
        {
            continue;
        }
        let traits = entry
            .filter(|entry| source && class::supports(entry))
            .and_then(|entry| class::core_traits(section.body, &entry.name));
        if let Some(traits) = traits {
            flush(&mut parts, &mut run);
            core_traits(&mut parts, traits);
        } else if source && (builtin || table_stats.is_some()) {
            flush(&mut parts, &mut run);
            let (mut facts, prose) = reader::source_facts(section.body);
            if table_stats.is_none() {
                if let Some(index) = facts.iter().position(|(label, _)| label == "Identity") {
                    parts.push(Part::Identity(facts.remove(index).1.into()));
                }
                parts.push(Part::Facts(facts));
            }
            let prose = presentation::overview_markdown(&prose);
            parts.push(Part::Prose(prose_text(&prose)));
        } else {
            kit::markdown::push_section(&mut run, &section.title, section.body);
        }
    }
    flush(&mut parts, &mut run);
    parts
}

fn core_traits(parts: &mut Vec<Part>, traits: class::CoreTraits) {
    parts.push(Part::Heading("Core traits".into()));
    parts.push(Part::Facts(traits.facts));
    if let Some((words, options)) = traits.equipment {
        parts.push(Part::Heading("Starting equipment".into()));
        parts.extend(words.into_iter().map(|words| Part::Prose(words.into())));
        parts.push(Part::Facts(options));
    }
    if let Some((title, body)) = traits.rest {
        parts.push(Part::Heading(title.into()));
        parts.push(Part::Prose(body.into()));
    }
}

pub(super) fn draw(
    out: &mut Out<'_>,
    parts: &[Part],
    resolved: Arc<crate::library::spells::Resolved>,
) {
    let start = out.items.len();
    let at_top = !out.text.stat_head && out.text.summary.is_none();
    let mut splits = Vec::new();
    let mut spells = Spells::new(resolved);
    for part in parts {
        match part {
            Part::NextColumn => splits.push(out.items.len()),
            Part::Identity(words) => out.push(identity(words.clone())),
            Part::Facts(rows) if rows.is_empty() => {}
            Part::Facts(rows) => {
                let rows: Vec<_> = rows
                    .iter()
                    .map(|(label, value)| fact(out, label, value.clone()))
                    .collect();
                out.push(kit::v_flex().pb(S).children(rows));
            }
            Part::Heading(title) => {
                super::combat::section(out, title);
                out.section_heading(title.clone(), at_top && out.items.len() == start);
            }
            Part::Prose(text) => out.prose(text),
            Part::Spell(spell) => {
                let id = out.next_id("spell");
                let (facts, document) =
                    kit::spell::parts(id, spell, |words| out.fact_mark(|| words.to_owned()));
                if !spell.facts.is_empty() {
                    out.push(facts.pb(S));
                }
                if !spell.description.is_empty() {
                    out.items.push(out.document_of(document));
                }
            }
            Part::Sections(text) => out.sections(text),
            Part::Rules(prose) => draw_prose(out, prose, &mut spells),
        }
    }
    if !splits.is_empty() {
        out.columns(start, &splits);
    }
}

pub(super) fn class_features(out: &mut Out<'_>, entry: &Entry) {
    let related = class::related(entry, out.links);
    if !related.is_empty() {
        out.heading("Related");
    }
    for (at, (target, name)) in related.into_iter().enumerate() {
        out.push(item(out.link(format!("related-{at}"), name, target)));
    }
    let features = class::features(entry, out.links);
    if features.is_empty() {
        return;
    }
    out.heading(if class::supports(entry) {
        "Class features"
    } else {
        "Subclass features"
    });
    let muted = |words: String| kit::text(Type::Stat, colors().muted, words);
    for (at, feature) in features.into_iter().enumerate() {
        let level = feature.level.map_or("—".into(), |n| format!("Level {n}"));
        let words = match feature.target {
            Some(target) => out
                .link(format!("feature-{at}"), feature.name, target)
                .into_any_element(),
            None => muted(format!("{} (unavailable)", feature.name)).into_any_element(),
        };
        let level = div().w(px(60.0)).flex_none().child(muted(level));
        out.push(item(kit::h_flex().gap(XS).child(level).child(words)));
    }
}

pub(super) fn item_details(out: &mut Out<'_>, entry: &Entry) -> Vec<AnyElement> {
    let mut sections = Vec::new();
    let fields = entry.fields.get("splat_item").and_then(Value::as_mapping);
    for (at, (key, value)) in fields.into_iter().flatten().enumerate() {
        let mut value = value.clone();
        if key.as_str() == Some("equipment")
            && let Some(fields) = value.as_mapping_mut()
        {
            fields.remove("attunement");
        }
        if (value.is_mapping() || value.is_sequence()) && !reader::blank(&value) {
            let mut body = Vec::new();
            structured_value(out, &value, &mut body);
            let title = human_label(&reader::display_value(key));
            let id = out.child(format!("item-detail-{at}"));
            let section = kit::QuietSection::new(id, title).children(body);
            sections.push(section.into_any_element());
        }
    }
    sections
}

fn structured_value(out: &Out<'_>, value: &Value, body: &mut Vec<AnyElement>) {
    if let Some(fields) = value.as_mapping() {
        for (key, value) in fields {
            let key = reader::display_value(key);
            if value.is_mapping() || value.is_sequence() {
                body.push(
                    out.ruled(human_label(&key).into(), false)
                        .into_any_element(),
                );
                structured_value(out, value, body);
            } else {
                let row = detail(&key, reader::display_value(value), out.window);
                body.push(row.into_any_element());
            }
        }
    } else if let Some(values) = value.as_sequence() {
        for value in values {
            structured_value(out, value, body);
        }
    } else {
        body.push(super::body_line(reader::display_value(value)));
    }
}
