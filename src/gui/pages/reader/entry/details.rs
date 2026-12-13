//! The common reading layout of entries that are not styled stat blocks: an item's summary, a spell's or an encounter's facts, the source
//! text's labelled facts and prose, each section under its heading; and a class's core traits
//! and features.
//!
//! [`plan`] works out what the layout shows once per revision of the entry (`text::EntryText`);
//! [`draw`] draws it on each frame. The plain sections that follow one another are one
//! Markdown document with their headings in it (`SectionLook::Entry`): one placement and one Tab
//! order for all of them, so a note of many sections builds only the rows near the view.
use super::Out;
use super::parts::{detail, facts, identity, item};
use super::stat_block::{self, Prose};
use crate::gui::kit;
use crate::gui::theme::{L, M, S, Type, XS, colors};
use crate::library::presentation::{self, ReadingSection};
use crate::library::view::Links;
use crate::library::{class, creature, reader};
use gpui::{IntoElement, ParentElement, SharedString, Styled, div, px};
use splat::content::Entry;

/// One part of the common layout, as worked out once (`plan`).
pub(super) enum Part {
    Gap(gpui::Pixels),
    Identity(SharedString),
    /// A table of facts (`parts::facts`).
    Facts(Vec<(String, String)>),
    /// One labelled detail row.
    Detail(String, SharedString),
    /// The source text's labelled facts, one row each, then `M`.
    SourceFacts(Vec<(String, String)>),
    /// A heading outside a document (where a typed jump lands by its mark).
    Heading(SharedString),
    /// Rules prose with its run-in titles (`Out::prose`).
    Prose(SharedString),
    /// One Markdown document (a class's equipment words, its table).
    Markdown(&'static str, SharedString),
    /// Plain sections that follow one another, with their headings: one document.
    Sections(SharedString),
    /// A hand-written stat block's rules text: its actions as tiles, the rest as prose.
    Rules(Prose),
}

/// What the common layout shows of `entry`, by its `sections` (the reader's, filtered). `after_stat_head`: a stat head is drawn just above. Its gap `S` comes before the first prose,
/// and a section heading takes none (the heading owns its space).
pub(super) fn plan(
    entry: Option<&Entry>,
    sections: &[ReadingSection<'_>],
    builtin: bool,
    has_summary: bool,
    after_stat_head: bool,
) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut after_stat_head = after_stat_head;
    let mut settle = |parts: &mut Vec<Part>, heading: bool| {
        if std::mem::take(&mut after_stat_head) && !heading {
            parts.push(Part::Gap(S));
        }
    };
    let table_stats = entry.is_some_and(|e| ["spell", "item"].contains(&e.kind.as_str()));
    // This reader also receives already-split sections. Restore their headings before
    // filtering, because table ownership is defined by the named section.
    let clean_body = entry.filter(|_| table_stats).map(|entry| {
        let body = sections
            .iter()
            .map(|section| {
                if section.title == "Overview" {
                    section.body.to_owned()
                } else {
                    format!("## {}\n\n{}", section.title, section.body)
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        splat::content::stat_blocks::reading_body(entry, &body)
    });
    let clean_sections;
    let sections = if let Some(body) = &clean_body {
        clean_sections = presentation::reading_sections(body, "");
        clean_sections.as_slice()
    } else {
        sections
    };
    if let Some(entry) = entry {
        let printed = sections
            .iter()
            .find(|section| section.title == "Source text")
            .filter(|_| builtin && !table_stats)
            .and_then(|section| {
                reader::source_facts(section.body)
                    .0
                    .into_iter()
                    .find(|(label, _)| label == "Identity")
                    .map(|(_, identity)| identity)
            });
        if let Some(summary) = reader::item_summary_parts(entry, printed.as_deref()) {
            if !summary.identity.is_empty() {
                parts.push(Part::Identity(summary.identity.into()));
            }
            parts.push(Part::Facts(summary.facts));
            for (label, value) in summary.details {
                parts.push(Part::Detail(label, value.into()));
            }
        }
        let (groups, completion) = reader::preparation_parts(
            entry,
            !table_stats && sections.iter().any(|s| s.title == "Source text"),
        );
        for group in groups {
            parts.push(Part::Facts(group));
        }
        if let Some(mode) = completion {
            parts.push(Part::Detail("Completion".to_owned(), mode.into()));
        }
    }
    // The plain sections read so far, as one document's words: each heading in them.
    let mut run = String::new();
    let flush = |parts: &mut Vec<Part>, run: &mut String| {
        if !run.is_empty() {
            parts.push(Part::Sections(std::mem::take(run).into()));
        }
    };
    for section in sections
        .iter()
        .filter(|section| presentation::visible_reading_section(section))
    {
        if section.title == "Source text" && has_summary {
            continue;
        }
        if section.body.contains("<!-- splat:") {
            continue;
        }
        let plain = !(section.title == "Source text"
            && (builtin || table_stats || entry.is_some_and(class::supports)))
            && !entry.is_some_and(creature::has_stats);
        if plain
            && !(section.title == "Source text"
                && entry.is_some_and(|e| reader::represented_item_source(e, section.body)))
        {
            settle(
                &mut parts,
                section.title != "Source text" && section.title != "Overview",
            );
            kit::markdown::push_section(&mut run, &section.title, section.body);
            continue;
        }
        flush(&mut parts, &mut run);
        settle(
            &mut parts,
            section.title != "Source text" && section.title != "Overview",
        );
        if section.title == "Source text"
            && let Some(entry) = entry.filter(|entry| class::supports(entry))
            && let Some(traits) = class::core_traits(section.body, &entry.name)
        {
            core_traits(&mut parts, traits);
            continue;
        }
        if section.title == "Source text"
            && entry.is_some_and(|e| reader::represented_item_source(e, section.body))
        {
            continue;
        }
        if section.title == "Source text" && (builtin || table_stats) {
            let (mut facts, prose) = reader::source_facts(section.body);
            if table_stats {
                facts.clear();
            }
            if let Some(index) = facts.iter().position(|(label, _)| label == "Identity") {
                let identity_line = facts.remove(index).1;
                // An item's is already its identity line, above.
                if !entry.is_some_and(|e| e.fields.contains_key("splat_item")) {
                    parts.push(Part::Identity(identity_line.into()));
                }
            }
            if !facts.is_empty() {
                parts.push(Part::SourceFacts(facts));
            }
            parts.push(Part::Prose(super::prose_text(
                &presentation::overview_markdown(&prose),
            )));
        } else {
            // An intro has no printed heading, so the reader adds none.
            if section.title != "Overview" {
                parts.push(Part::Heading(section.title.clone().into()));
            }
            // A hand-written stat block's actions read as the book's do.
            if let Some(entry) = entry.filter(|entry| creature::has_stats(entry)) {
                parts.push(Part::Rules(Prose::new(&entry.body, section.body, false)));
            } else {
                parts.push(Part::Markdown("section", section.body.to_owned().into()));
            }
        }
    }
    flush(&mut parts, &mut run);
    parts
}

/// A class's imported core traits: their facts, the starting equipment's options, then the
/// source after them under its own heading.
fn core_traits(parts: &mut Vec<Part>, traits: class::CoreTraits) {
    parts.push(Part::Heading("Core traits".into()));
    parts.push(Part::Facts(traits.facts));
    if let Some((words, options)) = traits.equipment {
        parts.push(Part::Heading("Starting equipment".into()));
        for part in words {
            parts.push(Part::Markdown("equipment", part.into()));
        }
        parts.push(Part::Facts(options));
    }
    if let Some((title, body)) = traits.rest {
        parts.push(Part::Heading(title.into()));
        parts.push(Part::Markdown("class-table", body.into()));
    }
}

/// Draw the layout's `parts`. `lead_gap`: the gap before the prose, when nothing above needs
/// none; `has_summary`: a reading's summary is above, which has its own.
pub(super) fn draw(out: &mut Out<'_>, parts: &[Part], has_summary: bool, lead_gap: bool) {
    if !has_summary && lead_gap {
        out.push(kit::gap(L));
    }
    for part in parts {
        match part {
            Part::Gap(gap) => out.push(kit::gap(*gap)),
            Part::Identity(words) => out.push(identity(words.clone())),
            Part::Facts(rows) => {
                if let Some(rows) = facts(rows, out.window) {
                    out.push(rows);
                }
            }
            Part::Detail(label, value) => {
                let row = detail(label, value.clone(), out.window);
                out.push(row);
            }
            Part::SourceFacts(rows) => {
                let mut column = kit::v_flex();
                for (label, value) in rows {
                    column = column.child(detail(label, value.clone(), out.window));
                }
                out.push(column);
                out.push(kit::gap(M));
            }
            Part::Heading(title) => out.heading(title.clone()),
            Part::Prose(text) => out.prose(text),
            Part::Markdown(name, text) => {
                let id = out.next_id(name);
                let markdown = out.markdown(id, text);
                out.push_prose(markdown);
            }
            Part::Sections(text) => out.sections(text),
            Part::Rules(prose) => stat_block::draw_prose(out, prose, None, None),
        }
    }
}

/// A class's or subclass's related tables and its features by level, each a link to its entry.
pub(super) fn class_features(out: &mut Out<'_>, entry: &Entry, links: &dyn Links) {
    let features = class::features(entry, links);
    let related = class::related(entry, links);
    let c = colors();
    if !related.is_empty() {
        out.heading("Related");
        for (at, (target, name)) in related.into_iter().enumerate() {
            let link = out.link(format!("related-{at}"), name, target);
            out.push(item(link));
        }
    }
    if features.is_empty() {
        return;
    }
    out.heading(if class::supports(entry) {
        "Class features"
    } else {
        "Subclass features"
    });
    for (at, feature) in features.into_iter().enumerate() {
        let level = feature
            .level
            .map_or("—".into(), |level| format!("Level {level}"));
        let words = match feature.target {
            Some(target) => out
                .link(format!("feature-{at}"), feature.name.clone(), target)
                .into_any_element(),
            None => kit::text(
                Type::Stat,
                c.muted,
                format!("{} (unavailable)", feature.name),
            )
            .into_any_element(),
        };
        out.push(item(
            kit::h_flex()
                .gap(XS)
                .child(
                    div()
                        .w(px(60.0))
                        .flex_none()
                        .child(kit::text(Type::Stat, c.muted, level)),
                )
                .child(words),
        ));
    }
}

/// An item's structured details, each under its label: nested values under section headings,
/// plain values as detail rows.
pub(super) fn item_details(out: &mut Out<'_>, entry: &Entry) -> Vec<gpui::AnyElement> {
    let mut sections = Vec::new();
    if let Some(item) = entry.fields.get("splat_item").and_then(|v| v.as_mapping()) {
        for (at, (key, value)) in item.iter().enumerate() {
            let mut value = std::borrow::Cow::Borrowed(value);
            if key.as_str() == Some("equipment")
                && value
                    .as_mapping()
                    .is_some_and(|fields| fields.contains_key("attunement"))
                && let Some(fields) = value.to_mut().as_mapping_mut()
            {
                fields.remove("attunement");
            }
            if (value.is_mapping() || value.is_sequence()) && !reader::blank(&value) {
                let mut body = Vec::new();
                structured_value(out, &value, &mut body);
                sections.push(
                    kit::QuietSection::new(
                        super::parts::child(&out.id, format!("item-detail-{at}")),
                        crate::design::reader::human_label(&reader::display_value(key)),
                    )
                    .children(body)
                    .into_any_element(),
                );
            }
        }
    }
    sections
}

fn structured_value(out: &Out<'_>, value: &serde_yaml_ng::Value, body: &mut Vec<gpui::AnyElement>) {
    if let Some(fields) = value.as_mapping() {
        for (key, value) in fields {
            let key = reader::display_value(key);
            if value.is_mapping() || value.is_sequence() {
                body.push(
                    out.layout
                        .heading(crate::design::reader::human_label(&key).into(), false)
                        .into_any_element(),
                );
                structured_value(out, value, body);
            } else {
                body.push(
                    detail(&key, reader::display_value(value), out.window).into_any_element(),
                );
            }
        }
    } else if let Some(values) = value.as_sequence() {
        for value in values {
            structured_value(out, value, body);
        }
    } else {
        body.push(item(kit::body_text(reader::display_value(value))).into_any_element());
    }
}
