use crate::gui::{icons, kit, theme};
use gpui::{
    AnyElement, ElementId, IntoElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder as _,
};

pub(crate) type OnEnter = Box<dyn Fn(&mut Window, &mut gpui::App) + 'static>;

pub(crate) const UNDO_REROLL: &str = "Undo reroll";

fn name_problem(path: &Result<String, String>) -> Option<&str> {
    path.as_ref()
        .err()
        .map(String::as_str)
        .filter(|why| crate::world::entry_name_error(why))
}

fn destination(path: &Result<String, String>) -> AnyElement {
    let c = theme::colors();
    let (words, color) = match path {
        Ok(path) => (format!("Will save {path}"), c.muted),
        Err(words) => (words.clone(), c.result.warning),
    };
    // Keep the controls within reach even with a long folder or file name.
    kit::text::lines(theme::Type::Small, color, words, 2).into_any_element()
}

pub(crate) fn controls(
    path: &Result<String, String>,
    actions: gpui::Div,
    names: Option<AnyElement>,
) -> gpui::Div {
    kit::v_flex()
        .gap(theme::XS)
        .when(name_problem(path).is_none(), |column| {
            column.child(destination(path))
        })
        .child(actions)
        .children(names.map(|action| {
            kit::wrapping_row()
                .gap(theme::S)
                .child(kit::secondary_text(crate::lookup::BUILT_IN_NAMES))
                .child(action)
        }))
}

pub(crate) fn table_warning(
    problem: &splat_content_ui::npc_generator::TableProblem,
) -> kit::Message {
    kit::Message::new(kit::Tone::Warning, problem.message.clone())
}

pub(crate) fn sources(
    (link_id, problem_id): (&'static str, &'static str),
    sources: &[String],
    problems: &[splat_content_ui::npc_generator::TableProblem],
    cx: &gpui::Context<crate::gui::SplatRoot>,
    open: fn(&mut crate::gui::SplatRoot, &str),
) -> Vec<AnyElement> {
    source_rows((link_id, problem_id), sources, problems, |path| {
        let path = path.to_owned();
        kit::clicked(cx, move |root| open(root, &path))
    })
}

pub(crate) fn source_rows<F>(
    (link_id, problem_id): (&'static str, &'static str),
    sources: &[String],
    problems: &[splat_content_ui::npc_generator::TableProblem],
    opens: impl Fn(&str) -> F,
) -> Vec<AnyElement>
where
    F: Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
{
    let mut rows = Vec::new();
    for (at, source) in sources.iter().enumerate() {
        let (label, path) = match source.split_once(": ") {
            None | Some(("npc-name", _)) => {
                ("Names".to_owned(), source.trim_start_matches("npc-name: "))
            }
            Some((kind, path)) => (crate::design::reader::human_label(kind), path),
        };
        let link = kit::Link::object((link_id, at), path.to_owned(), None).wrap();
        let row = kit::wrapping_row().gap(theme::XS);
        let row = row.child(kit::secondary_text(format!("{label} from")));
        rows.push(row.child(link.on_click(opens(path))).into_any_element());
    }
    for (at, problem) in problems.iter().enumerate() {
        let note = kit::Button::secondary((problem_id, at), "Open note")
            .name(format!("Open {}", problem.path))
            .density(theme::Density::Read)
            .hint(problem.marker.clone())
            .on_click(opens(&problem.path));
        let message = table_warning(problem).action(note);
        let row = div().max_w(theme::READER_MEASURE).child(message);
        rows.push(row.into_any_element());
    }
    rows
}

pub(crate) enum SaveKey {
    Note,
    Card,
    Hidden,
}

impl SaveKey {
    pub(crate) fn on_card(active: bool) -> Self {
        if active { Self::Card } else { Self::Hidden }
    }
}

pub(crate) fn actions(
    [save_id, again_id, discard_id, undo_id]: [ElementId; 4],
    path: &Result<String, String>,
    shortcut: SaveKey,
    save: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    again_act: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    discard: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    undo: Option<impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static>,
) -> gpui::Div {
    let button = kit::Button::primary(save_id, "Save NPC");
    let save = match shortcut {
        SaveKey::Note => button.key("Enter"),
        SaveKey::Card => button.key("Ctrl+S"),
        SaveKey::Hidden => button.key_when("Ctrl+S", false),
    }
    .blocked(path.as_ref().err().cloned())
    .on_click(save);
    let again = kit::Button::secondary(again_id, "Reroll all").icon(icons::DICE);
    let discard = kit::Button::quiet(discard_id, "Discard").on_click(discard);
    let undo = undo.map(|undo| kit::Button::quiet(undo_id, UNDO_REROLL).on_click(undo));
    let line = [discard, save, again.on_click(again_act)]
        .into_iter()
        .chain(undo);
    kit::button::line(line.map(|button| button.density(theme::Density::Read)))
}

pub(crate) fn npc_parts(
    (name_id, reroll_id, focus_name): (ElementId, ElementId, bool),
    npc: &splat_content_ui::npc_generator::Generated,
    path: &Result<String, String>,
    on_name: impl Fn(&str, &mut Window, &mut gpui::App) + 'static,
    on_enter: OnEnter,
    mut on_attribute: impl FnMut(usize) -> Box<dyn Fn(&str, &mut Window, &mut gpui::App) + 'static>,
    mut on_reroll: impl FnMut(
        splat_content_ui::npc_generator::Part,
    )
        -> Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static>,
) -> Vec<AnyElement> {
    use splat_content_ui::npc_generator::Part;
    let child = |name: gpui::SharedString| ElementId::from((reroll_id.clone(), name));
    let mut row = |at: usize, part: Part, field: AnyElement| {
        let action = kit::Button::quiet(child(at.to_string().into()), "Reroll")
            .icon(icons::DICE)
            .density(theme::Density::Read)
            .name(format!("Reroll {}", part.label().to_lowercase()))
            .on_click(on_reroll(part));
        let label = super::h_flex().h(theme::Density::Read.control());
        super::v_flex()
            .max_w(theme::FORM_WIDTH)
            .gap(theme::XS)
            .relative()
            .child(label.child(kit::secondary_text(part.label())))
            .child(field)
            .child(div().absolute().top_0().right_0().child(action))
            .into_any_element()
    };
    let enter: super::OnAct = on_enter.into();
    let save = enter.clone();
    let problem = name_problem(path).map(|why| why.to_owned().into());
    let name = kit::TextField::new(name_id, npc.name.clone())
        .name("NPC name")
        .focus_selected(focus_name)
        .warning(problem.clone())
        .on_change(on_name)
        .on_enter(move |window, cx| save(window, cx));
    let mut rows = vec![row(0, Part::Name, name.into_any_element())];
    rows.extend(problem.map(|_| destination(path)));
    for (at, part) in Part::ALL.into_iter().enumerate().skip(1) {
        let label = part.label();
        let words = kit::TextEditor::new(child(label.into()), npc.part(part).to_owned())
            .name(format!("NPC {}", label.to_lowercase()))
            .wrapped_line(enter.clone())
            .on_change(on_attribute(at - 1));
        rows.push(row(at, part, words.into_any_element()));
    }
    rows
}
