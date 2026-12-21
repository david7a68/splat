use crate::gui::SplatRoot;
use crate::gui::kit::{self, Button, Checkbox, Link, Message, Section, TextField, Tone};
use crate::gui::theme::{Density, L, READER_MEASURE, S, Type, XS, colors};
use crate::settings::Account;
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
        super::open_connect(root);
    }
    let settings = &root.app.settings;
    use Account::*;
    let c = colors();
    let account = settings.account();
    let focus_cookie = root.pages.settings.reveal == Some(super::Reveal::Connect);
    let busy = account == Busy;
    let open = root.pages.settings.account_open
        || account != NotConnected
        || settings.sign_in_again
        || !settings.cookie().is_empty();
    let mut status = kit::wrapping_row()
        .min_h(Density::Read.control())
        .gap(S)
        .child(kit::status(&kit::Status::of(&settings.connection_status())));
    if !open || settings.sign_in_open() && !busy || account == Restoring {
        let label = if open { "Cancel" } else { "Connect…" };
        let toggle = if open {
            close_sign_in
        } else {
            super::open_connect
        };
        let button = Button::quiet("account-connect-open", label)
            .name(if open { "Cancel sign-in" } else { label })
            .density(Density::Read)
            .on_click(kit::clicked(cx, toggle));
        status = status.child(button);
    }
    if settings.can_forget() && account != RemovalFailed {
        let disconnect = Button::quiet("account-disconnect", "Disconnect")
            .density(Density::Read)
            .on_click(kit::clicked(cx, |r| {
                r.pages.settings.account_question = Some(Question::Disconnect)
            }));
        status = status.child(disconnect);
    }
    let mut column = kit::v_flex()
        .key_context(super::super::save::scope(
            super::super::save::Single::Account,
        ))
        .max_w(READER_MEASURE)
        .pl(S)
        .gap(XS)
        .when(!first, |c| c.pt(L))
        .child(kit::group_heading("D&D Beyond account", 0, true))
        .child(status);
    let help = match account {
        Connected if settings.remembered() => Some("Splat signs in again when it starts."),
        Connected => Some("Splat stays signed in while it is open."),
        RefreshFailing => Some("Splat keeps trying. Sync works for about one more minute."),
        NotConnected | Failed | Busy => {
            Some("Optional. Connect to import campaigns and read characters.")
        }
        _ => None,
    };
    column = column
        .children(help.map(kit::help))
        .children(settings.session_ended().map(kit::help));
    let retry =
        Button::secondary("account-retry", "Try again").on_click(kit::clicked(cx, move |r| {
            match account {
                RemovalWarning | RemovalFailed => r.app.settings.retry_removal(&r.ctx),
                _ => r.app.settings.focus_sign_in(),
            }
        }));
    column=match account{
RemovalFailed=>column.child(Message::new(Tone::Error,settings.removal_failure().unwrap().to_owned()).action(retry)),
RemovalWarning=>column.child(Message::new(Tone::Warning,"Splat could not remove an earlier sign-in. That account may return the next time Splat starts. Unlock your password manager and try again.").action(retry)),
KeyringWarning=>column.child(Message::new(Tone::Warning,"This computer did not save your sign-in. Unlock your password manager, then connect again.").action(retry)),
RefreshFailing=>column.child(retry),
_=>column.children(settings.warning().filter(|s|!s.is_empty()).map(|s|Message::new(Tone::Warning,s.to_owned()))),
};
    if open && settings.sign_in_open() {
        column = column.child(
            Link::new("account-sign-in-link", "Open D&D Beyond sign-in")
                .on_click(|_, _, cx| cx.open_url(SIGN_IN_URL)),
        );
        let help_open = root.pages.settings.cookie_help_open;
        let mut help = Section::new(
            "account-cookie-help",
            "How to get your sign-in cookie",
            help_open,
        )
        .on_toggle(kit::on_edit(cx, |root, open: &bool| {
            root.pages.settings.cookie_help_open = *open;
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
        let field = TextField::new("session_cookie", settings.cookie().to_owned())
            .placeholder("Paste sign-in cookie")
            .name("Paste sign-in cookie")
            .masked()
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
        let reason = settings.connect_reason();
        let failure = settings.connect_failure().filter(|_| reason.is_none());
        let shown = reason.map(str::to_owned).or(failure.map(str::to_owned));
        let connect = if busy {
            Button::secondary("account-cancel", "Cancel")
                .name("Cancel sign-in")
                .on_click(kit::clicked(cx, close_sign_in))
        } else {
            Button::primary_when(settings.connect_ready(), "account-connect", "Connect")
                .blocked(reason)
                .on_click(kit::clicked(cx, connect))
        };
        let hint = shown.map(|words| {
            kit::text(
                Type::Small,
                if failure.is_some() {
                    c.result.error
                } else {
                    c.muted
                },
                words,
            )
            .flex_1()
            .min_w_0()
            .text_right()
        });
        column = column.child(
            kit::h_flex()
                .justify_end()
                .w_full()
                .gap(S)
                .children(hint)
                .child(connect),
        );
    }
    if matches!(
        account,
        Connected | KeyringWarning | RefreshFailing | RemovalWarning
    ) {
        column = column.child(kit::help(if settings.remembered() {
            "Disconnect removes Splat’s saved D&D Beyond sign-in. It does not sign your browser out of D&D Beyond."
        } else {
            "Disconnect signs Splat out. It does not sign your browser out of D&D Beyond."
        }));
    }
    super::revealed(root, super::Reveal::Connect, column.into_any_element())
}

fn close_sign_in(root: &mut SplatRoot) {
    root.app.settings.cancel_sign_in();
    root.pages.settings.account_open = false;
    root.pages.settings.cookie_help_open = false;
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Question {
    Disconnect,
    Replace,
    Remove,
}

fn change(root: &SplatRoot) -> Option<Question> {
    root.app.settings.saved_change().map(|save| {
        if save {
            Question::Replace
        } else {
            Question::Remove
        }
    })
}

fn connect(root: &mut SplatRoot) {
    if !root.app.settings.connect_ready() {
        return;
    }
    if let Some(question) = change(root) {
        root.pages.settings.account_question = Some(question);
    } else {
        root.app.settings.connect(&root.ctx);
    }
}

pub(super) fn dialog(
    root: &SplatRoot,
    window: &Window,
    cx: &mut Context<SplatRoot>,
) -> Option<AnyElement> {
    let question = root.pages.settings.account_question?;
    let (title, help, action) = match question {
        Question::Disconnect => (
            "Disconnect from D&D Beyond?",
            "Splat signs out and removes its saved sign-in from this computer. Your browser stays signed in.",
            "Disconnect",
        ),
        Question::Replace => (
            "Replace the saved sign-in?",
            "If you connect, Splat replaces any saved D&D Beyond sign-in on this computer with this one.",
            "Replace and connect",
        ),
        Question::Remove => (
            "Remove the saved sign-in?",
            "If you connect, Splat removes any saved D&D Beyond sign-in from this computer. This sign-in lasts until you close Splat.",
            "Remove and connect",
        ),
    };
    let keep =
        if question == Question::Disconnect && root.app.settings.campaign_session().1.is_some() {
            super::Keep::Connection
        } else {
            super::Keep::SignIn
        };
    let cancel = |r: &mut SplatRoot| r.pages.settings.account_question = None;
    let yes =
        Button::destructive("disconnect-confirm", action).on_click(kit::clicked(cx, move |r| {
            if r.pages.settings.account_question.take() != Some(question) {
                return;
            }
            if question == Question::Disconnect {
                close_sign_in(r);
                r.app.settings.disconnect(&r.ctx);
            } else if change(r) == Some(question) && r.app.settings.connect_ready() {
                r.app.settings.connect(&r.ctx);
            }
        }));
    let no = keep
        .button("disconnect-cancel")
        .on_click(kit::clicked(cx, cancel));
    Some(
        kit::Dialog::new("disconnect-account", title)
            .child(kit::body_text(help))
            .action(no)
            .action(yes)
            .on_escape(kit::on_act(cx, cancel))
            .present(window, cx),
    )
}
