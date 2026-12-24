//! `Compare`: the numbers and words of all members, in the place of the sheet.
use super::{SplatRoot, kit};
use crate::gui::theme::{LIST_MEASURE, S, XS};
use gpui::{AnyElement, IntoElement, ParentElement, Styled};

pub(super) fn pane(root: &SplatRoot) -> AnyElement {
    let state = &root.pages.party;
    let make = || splat_party_page::compare(&root.app.party, &super::glances(root)).into();
    let mut kept = state.compared.borrow_mut();
    let words: gpui::SharedString = kept.get_or(super::stamp(root), make).clone();
    let tables = kit::markdown("party-compare", words).one_width(LIST_MEASURE);
    let help =
        kit::help("The best number of a column is bold. A sheet’s values are from its last read.");
    let body = kit::v_flex()
        .pt(XS)
        .pr(S)
        .pb(S)
        .gap(S)
        .child(help)
        .child(tables);
    let pane = kit::Pane::form("party-compare-pane").child(body);
    kit::target(pane, "Party comparison").into_any_element()
}

/// Shows the comparison, or goes back to the sheet.
pub(super) fn toggle(root: &mut SplatRoot) {
    let open = !root.pages.party.comparing;
    super::uncover(root);
    root.app.party.reader.inventory.close();
    root.pages.party.comparing = open;
}
