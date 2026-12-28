use crate::gui::SplatRoot;
use crate::gui::kit::{self, Button, Checkbox, Link, Message, Section, TextField, Tone};
use crate::gui::theme::{Density, L, READER_MEASURE, S, Type, TypeFace as _, XS};
use crate::settings::Account::*;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled,
    Window, prelude::*,
};
const SIGN_IN_URL: &str = "https://www.dndbeyond.com/sign-in";

pub(super) fn render(
    root: &mut SplatRoot,
    first: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    if root.app.settings.take_focus_cookie() {
        root.pages.settings.reveal = Some(super::Reveal::Connect);
    }
    let settings = &root.app.settings;
    let account = settings.account();
    let focus_cookie = root.pages.settings.reveal == Some(super::Reveal::Connect);
    let busy = account == Connecting;
    let open = settings.form_open();
    let mut status = kit::wrapping_row()
        .min_h(Density::Read.control())
        .gap(S)
        .child(kit::status(&kit::Status::of(&settings.status())));
    if account == Restoring {
        let cancel = Button::quiet("account-connect-open", "Cancel")
            .name("Cancel sign-in")
            .density(Density::Read)
            .on_click(kit::clicked(cx, close_sign_in));
        status = status.child(cancel);
    } else if account == NotConnected && !open {
        let connect = Button::quiet("account-connect-open", "Connect…")
            .density(Density::Read)
            .on_click(kit::clicked(cx, |r| r.app.settings.focus_sign_in()));
        status = status.child(connect);
    }
    if settings.can_forget() && account != RemovalFailed {
        let disconnect = Button::quiet("account-disconnect", "Disconnect")
            .density(Density::Read)
            .on_click(kit::clicked(cx, |r| {
                r.pages.settings.account_question = Some(Question::Disconnect)
            }));
        status = status.child(disconnect);
    }
    let help = match account {
        Connected if settings.remembered() => Some("Splat signs in again when it starts."),
        Connected => Some("Splat stays signed in while it is open."),
        Renewing => Some("Splat is waiting for D&D Beyond to renew your sign-in."),
        RefreshFailing => Some("Splat keeps trying. Sync works for about one more minute."),
        NotConnected | Failed | Connecting => {
            Some("Optional. Connect to import campaigns and read characters.")
        }
        _ => None,
    };
    let retry = || {
        let retry = Button::secondary("account-retry", "Try again");
        retry.on_click(kit::clicked(cx, |r| r.app.settings.retry(&r.ctx)))
    };
    let problem = settings.problem().map(|words| words.to_owned());
    let problem = match (account, problem) {
        (RefreshFailing, _) => Some(kit::button::flush_line([retry()]).into_any_element()),
        (SignedOut, Some(words)) => Some(kit::help(words).into_any_element()),
        (KeyringRefused, Some(words)) => Some(
            Message::new(Tone::Warning, words)
                .action(retry())
                .into_any_element(),
        ),
        (RemovalFailed, Some(words)) => Some(
            Message::new(Tone::Error, words)
                .action(retry())
                .into_any_element(),
        ),
        (_, words) => words.map(|words| Message::new(Tone::Error, words).into_any_element()),
    };
    let scope = super::super::save::scope(super::super::save::Single::Account);
    let mut column = if open {
        kit::pane_step::form(scope, kit::on_act(cx, close_sign_in))
    } else {
        kit::v_flex().key_context(scope)
    }
    .max_w(READER_MEASURE)
    .gap(XS)
    .when(!first, |c| c.pt(L))
    .child(kit::group_heading("D&D Beyond account", 0, true))
    .child(status)
    .children(help.map(kit::help))
    .children(problem);
    if open {
        column = column.child(
            Link::new("account-sign-in-link", "Open D&D Beyond sign-in")
                .on_click(|_, _, cx| cx.open_url(SIGN_IN_URL)),
        );
        // A DM with no saved sign-in needs the steps before the field.
        let help_open = root.pages.settings.cookie_help_open;
        let help_open = help_open.unwrap_or(!settings.can_forget());
        let mut help = Section::new(
            "account-cookie-help",
            "How to get your sign-in cookie",
            help_open,
        )
        .on_toggle(kit::on_edit(cx, |root, open: &bool| {
            root.pages.settings.cookie_help_open = Some(*open);
        }));
        if help_open {
            help = help
                .child(kit::body_text("1. Sign in to D&D Beyond in your browser."))
                .child(kit::body_text(
                    "2. Open developer tools (F12), then Application or Storage → Cookies.",
                ))
                .child(kit::body_text(
                    "3. Select dndbeyond.com and copy the value of CobaltSession.",
                ))
                .child(kit::body_text(
                    "4. Paste only the value below and select Connect.",
                ));
        }
        column = column.child(help).child(kit::help(
            "Keep your cookie private. Splat sends it only to D&D Beyond. Sign in for this session or select Remember to save the cookie in your password manager.",
        ));
        let (paste, hint) = match settings.pasted_cookie() {
            Some(paste) => (paste, "Paste sign-in cookie"),
            None => ("", "Paste a new cookie to replace it"),
        };
        let field = TextField::new("session_cookie", paste.to_owned())
            .placeholder(hint)
            .name("Paste sign-in cookie")
            .masked("sign-in cookie")
            .disabled(busy)
            .focus(focus_cookie && !busy)
            .on_enter(kit::on_act(cx, connect))
            .on_change(kit::on_edit(cx, |root, words: &str| {
                root.app.settings.set_cookie(words);
            }))
            .render(window, cx);
        column = column.child(kit::field("Sign-in cookie", None, None, field).pb_0());
        column = column.child(
            Checkbox::new(
                "account-remember",
                "Remember my D&D Beyond sign-in on this computer",
                settings.remember,
            )
            .blocked(busy.then_some("Wait for sign-in to finish."))
            .on_click(kit::clicked(cx, |r| {
                r.app.settings.remember = !r.app.settings.remember
            })),
        );
        let reason = settings.connect_reason().filter(|_| !busy);
        let actions = if busy {
            kit::button::line([Button::secondary("account-cancel", "Cancel")
                .name("Cancel sign-in")
                .on_click(kit::clicked(cx, close_sign_in))])
        } else {
            let cancel = Button::quiet("account-connect-open", "Cancel")
                .name("Cancel sign-in")
                .on_click(kit::clicked(cx, close_sign_in));
            let connect =
                Button::primary_when(settings.connect_ready(), "account-connect", "Connect")
                    .blocked(reason)
                    .on_click(kit::clicked(cx, connect));
            // The column has no gutter for a button that stands out at the left.
            kit::button::inline_form_actions(cancel.flush(), connect)
        };
        // The line keeps its room without words, so no button moves under a press.
        let reason = kit::v_flex()
            .min_h(Type::Small.line_px())
            .children(reason.map(kit::secondary_text));
        column = column.child(reason).child(actions);
    }
    super::revealed(root, super::Reveal::Connect, column.into_any_element())
}

fn close_sign_in(root: &mut SplatRoot) {
    root.app.settings.cancel_sign_in();
    root.pages.settings.cookie_help_open = None;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Question {
    Disconnect,
    /// Connect replaces the saved sign-in, or removes it.
    Connect {
        replace: bool,
    },
}

fn question(root: &SplatRoot) -> Option<Question> {
    let change = root.app.settings.saved_change();
    change.map(|replace| Question::Connect { replace })
}

fn connect(root: &mut SplatRoot) {
    if root.app.settings.connect_ready() {
        root.pages.settings.account_question = question(root);
        if root.pages.settings.account_question.is_none() {
            root.app.settings.connect(&root.ctx);
        }
    }
}

pub(super) fn dialog(
    root: &SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let asked = root.pages.settings.account_question?;
    let (title, help, keep, action) = match asked {
        Question::Disconnect => (
            "Disconnect from D&D Beyond?",
            "Splat signs out and removes its saved sign-in from this computer. Your browser stays signed in.",
            "Keep the connection",
            "Disconnect",
        ),
        Question::Connect { replace: true } => (
            "Replace the saved sign-in?",
            "If you connect, Splat replaces any saved D&D Beyond sign-in on this computer with this one.",
            "Keep the sign-in",
            "Replace and connect",
        ),
        Question::Connect { replace: false } => (
            "Remove the saved sign-in?",
            "If you connect, Splat removes any saved D&D Beyond sign-in from this computer. This sign-in lasts until you close Splat.",
            "Keep the sign-in",
            "Remove and connect",
        ),
    };
    let cancel = |r: &mut SplatRoot| r.pages.settings.account_question = None;
    let yes =
        Button::destructive("disconnect-confirm", action).on_click(kit::clicked(cx, move |r| {
            if r.pages.settings.account_question.take() != Some(asked) {
                return;
            }
            if asked == Question::Disconnect {
                r.pages.settings.cookie_help_open = None;
                r.app.settings.disconnect(&r.ctx);
            } else if question(r) == Some(asked) {
                r.app.settings.connect(&r.ctx);
            }
        }));
    let no = Button::secondary("disconnect-cancel", keep).on_click(kit::clicked(cx, cancel));
    Some(
        kit::Dialog::new("disconnect-account", title)
            .child(kit::body_text(help))
            .action(no)
            .action(yes)
            .on_escape(kit::on_act(cx, cancel))
            .present(window, cx),
    )
}
