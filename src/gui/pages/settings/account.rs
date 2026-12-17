//! The same account group beside the campaign list or stacked with it.
use crate::gui::SplatRoot;
use crate::gui::kit::{self, Button, Checkbox, Link, Message, Section, TextField, Tone};
use crate::gui::theme::{Density, L, READER_MEASURE, S, Type, XS, colors};
use crate::settings::Account;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled,
    Window, prelude::*,
};

/// The sign-in page of D&D Beyond.
const SIGN_IN_URL: &str = "https://www.dndbeyond.com/sign-in";

/// An idle account offers Connect. A pending request, failure or warning always shows its
/// actions, even when the DM never opened the form here.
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
    let account = settings.account_now();
    let optional = account == Account::NotConnected
        && !settings.signing_in_again()
        && settings.cookie().is_empty();
    let open = root.pages.settings.account_open || !optional;
    let status = kit::wrapping_row()
        .min_h(Density::Read.control())
        .gap(S)
        .child(kit::status(&kit::Status::of(&settings.connection_status())))
        .when(
            !open
                || settings.sign_in_open() && account != Account::Busy
                || account == Account::Restoring,
            |line| {
                let label = if !open { "Connect…" } else { "Cancel" };
                line.child(
                    Button::quiet("account-connect-open", label)
                        .name(if open { "Cancel sign-in" } else { label })
                        .density(Density::Read)
                        .on_click(kit::clicked(cx, move |root| {
                            if open {
                                close_sign_in(root);
                            } else {
                                super::open_connect(root);
                            }
                        })),
                )
            },
        )
        .when(
            settings.can_forget() && account != Account::RemovalFailed,
            |line| {
                line.child(
                    Button::quiet("account-disconnect", "Disconnect")
                        .density(Density::Read)
                        .on_click(kit::clicked(cx, |root| {
                            root.pages.settings.account_question = Some(Question::Disconnect);
                        })),
                )
            },
        );
    let mut column = kit::v_flex()
        .key_context(super::super::save::scope(
            super::super::save::Single::Account,
        ))
        .max_w(READER_MEASURE)
        .pl(S)
        .when(!first, |column| column.pt(L))
        .child(
            kit::h_flex()
                .min_h(Density::Read.control())
                .child(kit::group_heading("D&D Beyond account", 0, true)),
        )
        .child(status);
    if matches!(
        account,
        Account::NotConnected | Account::Failed | Account::Busy
    ) {
        column = column.child(kit::help(
            "Optional. Connect to import campaigns and read characters.",
        ));
    }
    if open || settings.can_forget() {
        column = column.child(body(root, open, window, cx));
    }
    super::revealed(root, super::Reveal::Connect, column.into_any_element())
}

/// The account's help, warning, sign-in form and Disconnect.
fn body(
    root: &SplatRoot,
    open: bool,
    window: &mut Window,
    cx: &mut Context<SplatRoot>,
) -> AnyElement {
    let c = colors();
    let focus_cookie = root.pages.settings.reveal == Some(super::Reveal::Connect);
    let settings = &root.app.settings;
    let account = settings.account_now();
    let busy = account == Account::Busy;
    let mut column = kit::v_flex().gap(XS).pt(XS);
    match account {
        Account::Connected if settings.remembered() => {
            column = column.child(kit::help("Splat signs in again when it starts."));
        }
        Account::Connected => {
            column = column.child(kit::help("Splat stays signed in while it is open."));
        }
        Account::RefreshFailing => {
            column = column.child(kit::help(
                "Splat keeps trying. Sync works for about one more minute.",
            ));
        }
        _ => {}
    }
    if let Some(words) = settings.session_ended() {
        column = column.child(kit::help(words));
    }
    if let Some(words) = settings.removal_failure() {
        column = column.child(
            Message::new(Tone::Error, words.to_owned()).action(
                Button::secondary("account-forget-retry", "Try again")
                    .on_click(kit::clicked(cx, |root| {
                        root.app.settings.retry_removal(&root.ctx)
                    })),
            ),
        );
    }
    if let Some(warning) = settings.warning() {
        let message = if account == Account::RemovalWarning {
            Some(Message::new(Tone::Warning,
                "Splat could not remove an earlier sign-in. That account may return the next time Splat starts. Unlock your password manager and try again.")
                .action(Button::secondary("account-keyring-remove", "Try again")
                    .on_click(kit::clicked(cx, |root| root.app.settings.retry_removal(&root.ctx)))))
        } else if account == Account::KeyringWarning {
            Some(
                Message::new(
                    Tone::Warning,
                    "This computer did not save your sign-in. Unlock your password manager, then connect again.",
                )
                .action(Button::secondary("account-keyring-again", "Try again").on_click(
                    kit::clicked(cx, |root| {
                        root.app.settings.focus_sign_in();
                    }),
                )),
            )
        } else if warning.trim().is_empty() {
            None
        } else {
            Some(Message::new(Tone::Warning, warning.to_owned()))
        };
        column = column.children(message);
    }
    if account == Account::RefreshFailing {
        column = column.child(
            Button::secondary("account-connect-again", "Try again").on_click(kit::clicked(
                cx,
                |root| {
                    root.app.settings.focus_sign_in();
                },
            )),
        );
    }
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
        .on_toggle(crate::gui::kit::on_edit(cx, |root, open: &bool| {
            root.pages.settings.cookie_help_open = *open;
        }));
        if help_open {
            help = help
                .child(kit::body_text("1. Sign in to D&D Beyond in your browser."))
                .child(kit::body_text(
                    "2. Open developer tools (F12), then Application or Storage → Cookies.",
                ))
                .child(
                    kit::flex_row()
                        .flex_wrap()
                        .items_baseline()
                        .child(kit::body_text(
                            "3. Select dndbeyond.com and copy the value of ",
                        ))
                        .child(kit::text(Type::Mono, c.text, "CobaltSession"))
                        .child(kit::body_text(".")),
                )
                .child(kit::body_text(
                    "4. Paste only the value below and select Connect.",
                ));
        }
        column = column.child(help).child(kit::help(
            "Keep your cookie private. Splat sends it only to D&D Beyond. Sign in for this session or select Remember to save the cookie in your password manager.",
        ));
        // Build this input at page level so changing panes keeps its caret and Undo history.
        let field = TextField::new("session_cookie", settings.cookie().to_owned())
            .placeholder("Paste sign-in cookie")
            .name("Paste sign-in cookie")
            .masked()
            .disabled(busy)
            .focus(focus_cookie && !busy)
            .on_enter(super::act(cx, |root, _, cx| {
                connect(root);
                cx.notify();
            }))
            .on_change(crate::gui::kit::on_edit(cx, |root, words: &str| {
                root.app.settings.set_cookie(words);
            }))
            .render(window, cx);
        column = column.child(kit::field("Sign-in cookie", None, None, field).pb_0());
        column = column.child(
            Checkbox::new(
                "account-remember",
                "Remember my D&D Beyond sign-in on this computer",
                settings.remember(),
            )
            .blocked(busy.then_some("Wait for sign-in to finish."))
            .on_click(kit::clicked(cx, |root| {
                let remember = !root.app.settings.remember();
                root.app.settings.set_remember(remember);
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
        column = column.child(
            kit::h_flex()
                .justify_end()
                .gap(S)
                .w_full()
                .children(shown.map(|words| {
                    kit::text(
                        Type::Small,
                        if failure.is_some() && reason.is_none() {
                            c.result.error
                        } else {
                            c.muted
                        },
                        words,
                    )
                    .flex_1()
                    .min_w_0()
                    .text_right()
                }))
                .child(connect),
        );
    }
    if matches!(
        account,
        Account::Connected
            | Account::KeyringWarning
            | Account::RefreshFailing
            | Account::RemovalWarning
    ) {
        column = column.child(kit::help(if settings.remembered() {
            "Disconnect removes Splat’s saved D&D Beyond sign-in. It does not sign your browser out of D&D Beyond."
        } else {
            "Disconnect signs Splat out. It does not sign your browser out of D&D Beyond."
        }));
    }
    column.into_any_element()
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
    Some(
        kit::Dialog::new("disconnect-account", title)
            .child(kit::body_text(help))
            .action(
                keep.button("disconnect-cancel")
                    .on_click(kit::clicked(cx, |root| {
                        root.pages.settings.account_question = None
                    })),
            )
            .action(
                Button::destructive("disconnect-confirm", action).on_click(kit::clicked(
                    cx,
                    move |root| {
                        if root.pages.settings.account_question.take() != Some(question) {
                            return;
                        }
                        if question == Question::Disconnect {
                            close_sign_in(root);
                            root.app.settings.forget(&root.ctx);
                        } else if change(root) == Some(question)
                            && root.app.settings.connect_ready()
                        {
                            root.app.settings.connect(&root.ctx);
                        }
                    },
                )),
            )
            .on_escape(super::act(cx, |root, _, cx| {
                root.pages.settings.account_question = None;
                cx.notify();
            }))
            .present(window, cx),
    )
}
