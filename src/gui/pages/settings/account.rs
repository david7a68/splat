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
    let open = root.pages.settings.account_open;
    let optional = account == Account::NotConnected
        && !settings.signing_in_again()
        && settings.cookie().is_empty()
        && !settings.can_forget();
    let status = kit::h_flex()
        .gap(S)
        .child(kit::status(&kit::Status::of(&settings.connection_status())))
        .when(optional, |line| {
            // One button keeps the keyboard when Cancel closes the empty form.
            line.child(
                Button::quiet(
                    "account-connect-open",
                    if open { "Cancel" } else { "Connect…" },
                )
                .density(Density::Read)
                .on_click(kit::clicked(cx, move |root| {
                    if open {
                        root.pages.settings.account_open = false;
                        root.pages.settings.cookie_help_open = false;
                    } else {
                        super::open_connect(root);
                    }
                })),
            )
        });
    let mut column = kit::v_flex()
        .key_context(super::super::save::scope("account"))
        .max_w(READER_MEASURE)
        .when(!first, |column| column.pt(L))
        .child(
            kit::h_flex()
                .min_h(Density::Read.control())
                .child(kit::group_heading("D&D Beyond account", 0, true)),
        )
        .child(status);
    if matches!(account, Account::NotConnected | Account::Failed) {
        column = column.child(kit::help(
            "Optional. Connect to import campaigns and read characters.",
        ));
    }
    if account == Account::Connected && !settings.signing_in_again() {
        let mut section = Section::new("compact-sign-in-details", "Sign-in details", open)
            .on_toggle(kit::on_edit(cx, |root, open: &bool| {
                root.pages.settings.account_open = *open;
            }));
        if open {
            section = section.child(body(root, window, cx));
        }
        column = column.child(section);
    } else if !optional || open {
        column = column.child(body(root, window, cx));
    }
    super::revealed(root, super::Reveal::Connect, column.into_any_element())
}

/// The account's help, warning, sign-in form and Disconnect.
fn body(root: &SplatRoot, window: &mut Window, cx: &mut Context<SplatRoot>) -> AnyElement {
    let c = colors();
    let focus_cookie = root.pages.settings.reveal == Some(super::Reveal::Connect);
    let campaign_form_open = root.app.campaigns.form_open();
    let settings = &root.app.settings;
    let account = settings.account_now();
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
    if let Some(warning) = settings.warning() {
        let message = if account == Account::KeyringWarning {
            Some(
                Message::new(
                    Tone::Warning,
                    "This computer did not save your sign-in. Unlock your password manager, then connect again.",
                )
                .action(Button::secondary("account-keyring-again", "Connect again").on_click(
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
            Button::secondary("account-connect-again", "Connect again").on_click(kit::clicked(
                cx,
                |root| {
                    root.app.settings.focus_sign_in();
                },
            )),
        );
    }
    if settings.sign_in_open() {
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
        column = column.child(help);
        // Build this input at page level so changing panes keeps its caret and Undo history.
        let field = TextField::new("session_cookie", settings.cookie().to_owned())
            .placeholder("Paste sign-in cookie")
            .name("Paste sign-in cookie")
            .masked()
            .focus(focus_cookie)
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
            .on_click(kit::clicked(cx, |root| {
                let remember = !root.app.settings.remember();
                root.app.settings.set_remember(remember);
            })),
        );
        let reason = settings.connect_reason();
        let failure = settings.connect_failure().filter(|_| reason.is_none());
        let shown = reason.map(str::to_owned).or(failure.map(str::to_owned));
        let connect = Button::primary_when(
            reason.is_none() && account != Account::Connected && !campaign_form_open,
            "account-connect",
            "Connect",
        )
        .blocked(reason)
        .on_click(kit::clicked(cx, |root| {
            let SplatRoot { app, ctx, .. } = root;
            app.settings.connect(ctx);
        }));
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
        column = column.child(kit::help(
            "Keep your cookie private. Splat sends it only to D&D Beyond. If you select Remember, Splat signs in again when it starts.",
        ));
    }
    if matches!(
        account,
        Account::Connected | Account::KeyringWarning | Account::RefreshFailing
    ) {
        column = column.child(kit::help(if settings.remembered() {
            "Disconnect removes Splat’s saved D&D Beyond sign-in. It does not sign your browser out of D&D Beyond."
        } else {
            "Disconnect signs Splat out. It does not sign your browser out of D&D Beyond."
        }));
    }
    if settings.can_forget() {
        column = column.child(
            Button::quiet(
                "account-disconnect",
                if account == Account::Busy {
                    "Cancel"
                } else {
                    "Disconnect"
                },
            )
            .line_start()
            .density(Density::Read)
            .on_click(kit::clicked(cx, |root| {
                let SplatRoot { app, ctx, .. } = root;
                app.settings.forget(ctx);
                root.pages.settings.account_open = false;
            })),
        );
    }
    column.into_any_element()
}
