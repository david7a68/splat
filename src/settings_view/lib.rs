//! The Account and Recording views of Settings. The desktop holds their data.
use gpui::{AnyElement, App, ClickEvent, Context, IntoElement, Window};
use splat_design::{design, state_context::StateContext};
use splat_gui_kit::gui::{self, kit};
use splat_services::{credentials, processing, settings};
use std::rc::Rc;

#[path = "../gui/pages/settings/account.rs"]
pub mod account;
#[path = "../gui/pages/settings/recording.rs"]
pub mod recording;

/// What the two views read and change.
pub struct Page<'a> {
    pub account: &'a mut account::State,
    pub recording: &'a mut recording::State,
    pub reveal: &'a mut Option<Reveal>,
    pub settings: &'a mut settings::Settings,
    pub processing: &'a mut processing::settings::ProcessingSettings,
    pub ctx: &'a StateContext,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reveal {
    Import,
    Connect,
    CampaignResults,
    Instructions,
    SavedKeys,
}

pub fn revealed(
    asked: &mut Option<Reveal>,
    which: Reveal,
    element: impl IntoElement,
) -> AnyElement {
    match asked.take_if(|asked| *asked == which) {
        Some(_) => kit::reveal::revealed(element, Some(kit::reveal::Align::Least)),
        None => element.into_any_element(),
    }
}

type Change<'a> = &'a dyn Fn(&mut Page);
type Update = dyn Fn(Change, &mut App);

/// The way from a control back to the page, which another view may own.
#[derive(Clone)]
pub struct Host(Rc<Update>);

impl Host {
    pub fn new<V: 'static>(cx: &Context<V>, page: fn(&mut V) -> Page<'_>) -> Self {
        let view = cx.weak_entity();
        Self(Rc::new(move |change, cx| {
            view.update(cx, |view, cx| {
                change(&mut page(view));
                cx.notify();
            })
            .ok();
        }))
    }

    fn clicked(
        &self,
        change: impl Fn(&mut Page) + 'static,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        self.on_edit(move |page, _| change(page))
    }

    fn on_edit<E: ?Sized>(
        &self,
        change: impl Fn(&mut Page, &E) + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let host = self.clone();
        move |event, _, cx| (host.0)(&|page| change(page, event), cx)
    }

    fn on_act(
        &self,
        change: impl Fn(&mut Page) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let host = self.clone();
        move |_, cx| (host.0)(&change, cx)
    }
}
