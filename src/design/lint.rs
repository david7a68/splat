//! The UI and data rules that neither a type nor Clippy (`clippy.toml`) can hold. The tokens of
//! each shipped source file are matched against the rules below. A count in `lint_allowlist.txt`
//! is a decision: more fails, and fewer asks to lower it.
use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use std::{collections::BTreeMap, fs, ops::Range};

struct Rule {
    name: &'static str,
    within: &'static [&'static str],
    except: &'static [&'static str],
    find: Find,
    fix: &'static str,
    /// Lines that the rule must find, and must let through.
    bad: &'static [&'static str],
    good: &'static [&'static str],
}

enum Find {
    /// Token patterns (see [`matched`]).
    Any(&'static [&'static str]),
    By(fn(&[Token]) -> Vec<usize>),
}
use Find::{Any, By};

const CODE: &[&str] = &["src/", "crates/"];
const GUI: &[&str] = &["src/gui/"];
const PAGES: &[&str] = &["src/gui/pages/"];

const RULES: &[Rule] = &[
    Rule {
        name: "confirm-action",
        within: GUI,
        except: &["src/gui/kit/menu.rs"],
        find: Any(&[r#". heading ( "You cannot undo this.""#]),
        fix: "Use MenuButton::confirm or Message::confirm_action so Cancel comes first",
        bad: &[r#"fn f() { menu.heading("You cannot undo this."); }"#],
        good: &["fn f() { kit::MenuButton::confirm(button, item); }"],
    },
    // What a page looks like.
    Rule {
        name: "raw-colour",
        within: CODE,
        except: &["src/gui/theme.rs"],
        find: Any(&[
            "rgb (",
            "rgba (",
            "hsla (",
            "Rgba {",
            "Hsla {",
            "gpui :: red (",
            "gpui :: green (",
            "gpui :: blue (",
            "gpui :: yellow (",
            "gpui :: white (",
        ]),
        fix: "Take the colour from `theme::colors`",
        bad: &[
            "fn f() { div().bg(gpui::rgb(0x1B1815)); }",
            "fn f() { let c = Hsla { a: 0.5, ..colors().text }; }",
        ],
        good: &[
            "fn hp(state: HpState) -> Hsla { state.to_rgb() }",
            "fn f() { gpui::transparent_black(); } // rgb(0)",
        ],
    },
    Rule {
        name: "raw-size",
        within: CODE,
        except: &["src/gui/theme.rs"],
        find: Any(&[
            ". size ( #",
            ". text_size ( px ( #",
            ". line_height ( px ( #",
        ]),
        fix: "Take the size from a type role (`TypeExt::ty`)",
        bad: &["fn f() { div().text_size(px(17.0)); }"],
        good: &["fn f() { div().text_size(Type::Body.size_px()); }"],
    },
    Rule {
        name: "theme-size",
        within: &["src/gui/theme.rs"],
        except: &[],
        find: Any(&["px ( #", "=> #"]),
        fix: "Read the size from `design::tokens` through `token_sizes!`; only a size that the tokens do not have is a number in the theme",
        bad: &["pub const L: Pixels = px(16.0);"],
        good: &["fn f() { px(self.token().size()); }"],
    },
    Rule {
        name: "raw-symbol",
        within: CODE,
        except: &["src/gui/kit/markdown/parse.rs"],
        find: By(raw_symbol),
        fix: "Draw the icon with `kit::icon`",
        bad: &[r#"fn f() { Button::quiet("add", "⋯"); }"#],
        good: &[r#"fn f() { button.name("⋯"); }"#],
    },
    Rule {
        name: "font-by-hand",
        within: CODE,
        except: &["src/gui/theme.rs"],
        find: Any(&[
            ". font_family (",
            "Font {",
            "TextStyle {",
            "fallbacks : None",
        ]),
        fix: "Make the font with `theme::font` or `Type::font`: it has the fallbacks for symbols and icons",
        bad: &["fn f() { div().font_family(theme::family::UI); }"],
        good: &["pub fn font(self) -> gpui::Font { Type::Body.font() }"],
    },
    Rule {
        name: "selected-fill",
        within: GUI,
        except: &["src/gui/kit/", "src/gui/theme.rs"],
        find: Any(&["c . selected )", "colors ( ) . selected )"]),
        fix: "Give a selected row its look with `kit::Row::selected` or `kit::selected_look`: the fill and its mark",
        bad: &["fn f() { row.bg(c.selected); }"],
        good: &["fn f() { row.when(spec.selected); }"],
    },
    Rule {
        name: "tile-prose",
        within: &["src/gui/pages/screen/"],
        except: &[],
        find: Any(&[
            "Markdown",
            "NoteEditor",
            "EntryView",
            "ruled_heading",
            "Prose",
            "ProseCompact",
            "ProseStrong",
            "ProseItalic",
            "Heading :: Section",
            "markdown !::",
        ]),
        fix: "Use `kit::TileProse`, `kit::note_editor::tile` or the pinned reader on the DM screen",
        bad: &["use kit::NoteEditor as Editor;"],
        good: &["fn f() { kit::TileProse::new(id, words); kit::markdown::link_index_of(cx); }"],
    },
    Rule {
        name: "raised-layer",
        within: GUI,
        except: &["src/gui/kit/menu.rs"],
        find: Any(&[". shadow_lg ("]),
        fix: "Start a raised layer from `kit::menu::raised`: F6 waits under it",
        bad: &["fn f() { div().shadow_lg(); }"],
        good: &["fn f() { kit::menu::raised(); }"],
    },
    Rule {
        name: "bar-by-hand",
        within: GUI,
        except: &["src/gui/kit/scroll.rs"],
        find: Any(&[
            ". vertical_scrollbar (",
            ". horizontal_scrollbar (",
            ". overflow_scrollbar (",
            ". overflow_x_scrollbar (",
            ". overflow_y_scrollbar (",
            "Scrollbar ::",
        ]),
        fix: "Draw a scroll bar with `kit::scroll::barred`: the layout check reads it there",
        bad: &[
            "fn f() { div().vertical_scrollbar(&handle); }",
            "fn f() { div().overflow_y_scrollbar(); }",
            "fn f() { Scrollbar::vertical(&handle); }",
        ],
        good: &["fn f() { barred(div(), &id, &handle, Axis::Vertical); }"],
    },
    Rule {
        name: "measured-reveal",
        within: GUI,
        except: &["src/gui/kit/virtual_list.rs"],
        find: Any(&[". scroll_to_reveal_item (", ":: scroll_to_reveal_item ("]),
        fix: "Use `kit::virtual_list::reveal` to cross rows without a known height",
        bad: &[
            "fn f() { list.scroll_to_reveal_item(at); }",
            "fn f() { ListState::scroll_to_reveal_item(&list, at); }",
        ],
        good: &["fn f() { kit::virtual_list::reveal(&list, at); }"],
    },
    Rule {
        name: "visibility-by-intersection",
        within: GUI,
        except: &[],
        find: Any(&[
            ". intersect ( & _ . content_mask ( ) . bounds ) = =",
            ". intersect ( & _ . content_mask ( ) . bounds ) ! =",
            ". intersect ( & _ ) = =",
            ". intersect ( & _ ) ! =",
        ]),
        fix: "Use `kit::fully_visible` to check all four edges at any display scale",
        bad: &[
            "fn f() { b.intersect(&window.content_mask().bounds) == b }",
            "fn f() { b.intersect(&mask) != b }",
        ],
        good: &[
            "fn f() { kit::fully_visible(b, window) }",
            "fn f() { b.intersect(&mask).is_empty() }",
        ],
    },
    // Which part draws it.
    Rule {
        name: "password-toggle",
        within: GUI,
        except: &[],
        find: Any(&[". mask_toggle ("]),
        fix: "Use TextField::masked with the name of the paste so Tab reaches its own Show button",
        bad: &["fn f() { input.mask_toggle(); }"],
        good: &[r#"fn f() { field.masked("sign-in cookie"); }"#],
    },
    Rule {
        name: "page-widget",
        within: PAGES,
        except: &[],
        find: Any(&["gpui_component", "gpui_base"]),
        fix: "Build a page from `gui::kit`, and put a new widget there",
        bad: &["use gpui_component::button::Button as Other;"],
        good: &["use crate::gui::kit::Button;"],
    },
    Rule {
        name: "page-header",
        within: PAGES,
        except: &[],
        find: Any(&[
            "rule ( ) . mt ( LINE_GAP",
            "rule ( ) . mt ( theme :: LINE_GAP",
        ]),
        fix: "Use `kit::Header`",
        bad: &["fn f() { kit::rule().mt(LINE_GAP); }"],
        good: &["fn f() { kit::rule().mt(S); }"],
    },
    Rule {
        name: "empty-state",
        within: PAGES,
        except: &[],
        find: By(empty_state),
        fix: "Use `pages::page_empty` or `kit::empty_state` with its purpose",
        bad: &[
            r#"fn f() { kit::empty_state(icon, title, "", Some(link)); }"#,
            r#"fn f() { kit::text(Type::Title, c.text, format!("No entries in {name}")); }"#,
        ],
        good: &[r#"fn f() { kit::text(Type::Title, c.text, "Notes"); }"#],
    },
    Rule {
        name: "more-menu",
        within: GUI,
        except: &["src/gui/kit/menu.rs"],
        find: Any(&["EXPAND", "\"More actions for "]),
        fix: "Use `MenuButton::more` or `IconButton::more` for a row, and `IconButton::overflow` for a named group",
        bad: &[r#"fn f() { format!("More actions for {row}"); }"#],
        good: &["fn f() { kit::MenuButton::more(menu, id, title); }"],
    },
    Rule {
        name: "copy-feedback",
        within: GUI,
        except: &[],
        find: By(copy_feedback),
        fix: "Use `Button::copied`: it keeps the action’s name and the width",
        bad: &[r#"fn f() { Button::quiet(id, if done { "Copied" } else { label }); }"#],
        good: &[r#"fn f() { Button::quiet(id, "Copy").copied(done); }"#],
    },
    Rule {
        name: "button-row",
        within: PAGES,
        except: &[],
        find: By(button_row),
        fix: "Use `kit::button::line` or `kit::button::form_actions`: wrapped actions align and keep their spacing",
        bad: &[
            r#"fn f() { kit::wrapping_row().gap(S).child(kit::Button::quiet(a, "Back").fit()).child(Button::primary(b, "Save")); }"#,
        ],
        good: &[
            r#"fn f() { kit::wrapping_row().child(Button::primary(a, "Add")).child(status); }"#,
        ],
    },
    Rule {
        name: "undo-by-hand",
        within: GUI,
        except: &["src/gui/kit/button.rs"],
        find: Any(&["icons :: UNDO"]),
        fix: "Use `kit::acts` or `kit::undo_button` for Undo",
        bad: &["fn f() { button.icon(icons::UNDO); }"],
        good: &["fn f() { kit::undo_button(button, press); }"],
    },
    Rule {
        name: "hand-link",
        within: GUI,
        except: &["src/gui/kit/link.rs", "src/gui/kit/value.rs"],
        find: Any(&[". underline ( )"]),
        fix: "Draw underlined words that a press follows with `kit::Link`: it has the card, the ring and the Tab stop",
        bad: &["fn f() { words.hover(|style| style.underline()); }"],
        good: &["fn f() { kit::Link::object(id, name); }"],
    },
    Rule {
        name: "list-row-by-hand",
        within: PAGES,
        except: &[],
        find: By(list_row_by_hand),
        fix: "Make a page list with `kit::Keys` and `Row::bind`: the arrows, Enter, the row keys and the row menu come with it",
        bad: &[
            r#"fn f() { a(kit::Row::new("r", "R").selected(x).on_click(g)); }"#,
            "fn row() -> kit::Row { made() } fn f() { row().on_click(g); }",
            "fn f() { kit::uniform_column(i, s, n, r); }",
        ],
        good: &[
            r#"fn f() { Row::new("r", "R").bind(keys, at, view); Row::new("r", "R").selected(x); }"#,
        ],
    },
    Rule {
        name: "dropdown-from-data",
        within: GUI,
        except: &["src/gui/kit/"],
        find: By(dropdown_from_data),
        fix: "A list that grows with the campaign is a `kit::Picker`, which reads an index. A list that stays small is a decision: raise the count",
        bad: &[
            r#"fn f() { Dropdown::keyed("s", "Session", labels.clone(), None); }"#,
            r#"fn f() { kit::Dropdown::keyed("k", "Kind", KINDS.iter().filter(|k| used(k)), None); }"#,
        ],
        good: &[
            r#"fn f() { Dropdown::keyed("k", "Kind", ["A", "B"], None); }"#,
            r#"fn f() { Dropdown::keyed("k", "Kind", &Kind::ALL.map(|k| k.word().trim()).to_vec(), None); }"#,
        ],
    },
    // The keyboard.
    Rule {
        name: "page-focus",
        within: PAGES,
        except: &[],
        find: Any(&[
            "focus_handle ( )",
            ". track_focus (",
            ". tab_index (",
            ". tab_stop (",
        ]),
        fix: "The page area holds the keyboard, and a kit part has its own focus. A new focus place in a page is a decision: raise the count",
        bad: &["fn f() { div().track_focus(&focus); }"],
        good: &["fn f() { kit::Row::new(id, name).focus_handle(&focus); }"],
    },
    Rule {
        name: "ring-by-hand",
        within: GUI,
        except: &["src/gui/kit/focus.rs"],
        find: Any(&[". focus_visible (", ". focusable ( )"]),
        fix: "Make a Tab stop with `kit::focus::tab_stop`: it draws the ring and brings the control into view",
        bad: &["fn f() { div().id(id).focusable(); }"],
        good: &["fn f() { kit::focus::tab_stop(div(), &focus, ring, window, cx); }"],
    },
    Rule {
        name: "key-by-hand",
        within: GUI,
        except: &["src/gui/kit/key_table.rs"],
        find: Any(&["KeyBinding :: new (", "KeyBinding :: load ("]),
        fix: "A key is a row of a key table (`kit::key_table`), so the Keys panel names it",
        bad: &[r#"fn f() { KeyBinding::new("escape", Leave, None); }"#],
        good: &["fn f() { key_table::bindings(KEYS); }"],
    },
    Rule {
        name: "save-key",
        within: GUI,
        except: &["src/gui/keys.rs"],
        find: Any(&["Chord :: Ctrl ( \"s\"", "\"ctrl-s\""]),
        fix: "Ctrl+S has one owner, `gui::keys::APP_KEYS`. Give the page a `save_key` that `pages::save_key` calls",
        bad: &[r#"const KEYS: Chord = Chord::Ctrl("s");"#],
        good: &[r#"const KEYS: Chord = Chord::Ctrl("d");"#],
    },
    Rule {
        name: "note-by-hand",
        within: CODE,
        except: &[
            "crates/content/src/content/comments.rs",
            "crates/content/src/content/links.rs",
            "crates/content/src/content/written.rs",
        ],
        find: Any(&[
            "find ( \"[[",
            "rfind ( \"[[",
            "split ( \"[[",
            "split_once ( \"[[",
            "rsplit_once ( \"[[",
            "match_indices ( \"[[",
            "strip_prefix ( \"[[",
            "strip_prefix ( \"![[",
            "trim_start_matches ( \"[[",
            "trim_start_matches ( \"![[",
            "strip_suffix ( \"]]\"",
            "trim_end_matches ( \"]]\"",
            "rsplit ( '|'",
            "split ( [ '|' , '#'",
            "find ( \"](",
            "split_once ( \"](\"",
            "find ( \"%%\"",
            "split ( \"%%\"",
            "split_once ( \"%%\"",
            "find ( \"<!--\"",
            "rfind ( \"<!--\"",
            "split_once ( \"<!--\"",
            "starts_with ( \"```",
            "starts_with ( \"~~~",
        ]),
        fix: "Read the links, the comments and the code of a note with `content::written`, and the parts of one link with `links::Inside`",
        bad: &[
            r#"fn f() { raw.strip_prefix("[[")?; }"#,
            r#"fn f() { inner.rsplit('|').next(); }"#,
            r#"fn f() { text.split("%%").step_by(2); }"#,
            r#"fn f() { fence ^= line.starts_with("```"); }"#,
        ],
        good: &[
            r#"fn f() { Inside::whole(raw)?.target; words.contains("[["); }"#,
            r#"fn f() { line.strip_prefix("%% splat "); }"#,
        ],
    },
    // The words the DM reads.
    Rule {
        name: "straight-apostrophe",
        within: CODE,
        except: &[],
        find: By(straight_apostrophe),
        fix: "Use ’ in UI words",
        bad: &[r#"fn f() { format!("{name}'s sheet changed"); }"#],
        good: &[r#"fn f<'a>() { "splat_in: '[[Undercroft]]'"; } // the campaign's rule"#],
    },
    Rule {
        name: "reason-end-mark",
        within: GUI,
        except: &[],
        find: By(reason_end_mark),
        fix: "End a blocked reason with `.`, `?` or `!`",
        bad: &[r#"fn f() { x.blocked(Some("Stop recording first")); }"#],
        good: &[r#"fn f() { x.blocked((name == "").then_some("Name “it” first.")); }"#],
    },
    Rule {
        name: "arrow-label",
        within: GUI,
        except: &[],
        find: By(arrow_label),
        fix: "Give the control its word: a back control says where it goes",
        bad: &[
            r#"fn f() { Button::quiet("back", "←"); }"#,
            r#"fn f() { kit::IconButton::new("back", icons::HISTORY_BACK, "Back"); }"#,
        ],
        good: &[r#"fn f() { Button::quiet("back", "← Back").icon(icons::HISTORY_BACK); }"#],
    },
    Rule {
        name: "file-link",
        within: CODE,
        except: &["src/gui/kit/file.rs"],
        find: Any(&["Url :: from_file_path (", "\"obsidian:"]),
        fix: "Link to a file with `kit::file::obsidian_url` or `kit::file::file_url`",
        bad: &[
            r#"fn f() { format!("obsidian://open?path={path}"); }"#,
            "fn f() { url::Url::from_file_path(path); }",
        ],
        good: &["fn f() { cx.open_url(&kit::file::obsidian_url(path)); }"],
    },
    Rule {
        name: "save-words",
        within: CODE,
        except: &[],
        find: Any(&[
            "\"Saved\"",
            "\"Edited\"",
            "\"Unsaved\"",
            "\"Not saved\"",
            "\"Changed on disk\"",
            "\"Cannot save yet\"",
            "\"Notes saved\"",
            "\"Changes saved\"",
        ]),
        fix: "A draft’s state is `design::Save::word`, drawn by `kit::SaveBar`",
        bad: &[
            r#"const A: &str = "Notes saved";"#,
            r#"const A: &str = "Edited";"#,
        ],
        good: &[
            r#"const A: &str = "Saved when this run began.";"#,
            r#"const A: &str = "Edited in another app.";"#,
        ],
    },
    Rule {
        name: "xp-words",
        within: CODE,
        except: &["src/difficulty.rs"],
        find: Any(&["\"*XP {"]),
        fix: "Write an encounter’s XP with `difficulty::xp_words`",
        bad: &[r#"fn f() { format!("Worth XP {xp}"); }"#],
        good: &["fn f() { xp_words(xp); }"],
    },
    Rule {
        name: "hp-fraction",
        within: CODE,
        except: &[],
        find: By(hp_fraction),
        fix: "Write current and maximum HP with `design::fraction`",
        bad: &[
            r#"fn f() { format!("HP {}/{}", a, b); }"#,
            r#"fn f() { format!("{hp} / {max}"); }"#,
        ],
        good: &[r#"fn f() { format!("{folder}/{stem}.md"); }"#],
    },
    Rule {
        name: "fact-by-hand",
        within: CODE,
        except: &[],
        find: By(fact_by_hand),
        fix: "Write a label and its values with `design::fact::words`",
        bad: &[
            r#"fn f() { format!("{}: {}", "Senses", senses.join(" · ")); }"#,
            r#"fn f() { let all = senses.join(" · "); format!("{label}: {all}"); }"#,
        ],
        good: &[
            r#"fn f() { let all = parts.join(" · "); let all = all.len(); format!("{label}: {all}"); }"#,
        ],
    },
    Rule {
        name: "plain-name",
        within: &[
            "src/gui/pages/run/",
            "src/encounter_run/notice.rs",
            "src/gui/pages/screen/tiles/run.rs",
        ],
        except: &[],
        find: Any(&[
            "p . name !(",
            "participant . name !(",
            "other . name !(",
            "] . name !(",
        ]),
        fix: "Show a participant by `shown_name`, its name with its tag",
        bad: &["fn f() { words(&p.name); }"],
        good: &["fn f() { words(p.shown_name()); step.name(); }"],
    },
    // State and time.
    Rule {
        name: "window-state",
        within: GUI,
        except: &["src/gui/kit/layer.rs"],
        find: Any(&["Global for"]),
        fix: "Every window shares a GPUI global. Keep a window’s state in `kit::layer::of`",
        bad: &["impl gpui::Global for Menus {}"],
        good: &["impl Render for Menus {}"],
    },
    Rule {
        name: "frame-clock",
        within: CODE,
        except: &["src/frame_clock.rs"],
        find: Any(&["frame_clock :: now (", "frame_clock :: passed ("]),
        fix: "Read the clock only where an act starts a timer and where its owner’s update ends it: a view that reads it goes stale",
        bad: &["fn f() { crate::frame_clock::now(); }"],
        good: &["use splat_design::frame_clock;"],
    },
    Rule {
        name: "pointer-key",
        within: CODE,
        except: &[],
        find: Any(&["Arc :: as_ptr (", "Rc :: as_ptr (", "as * const"]),
        fix: "Key a cache by a `Revision` in a `design::memo::Memo`: an address can come back for another value",
        bad: &["fn f() { key = Arc::as_ptr(&list) as usize; }"],
        good: &["fn f() { Arc::ptr_eq(&kept, &now); }"],
    },
    Rule {
        name: "locked-revision",
        within: CODE,
        except: &[],
        find: Any(&[
            "Revised < Mutex",
            "Revised < RwLock",
            "Revised < std :: sync :: Mutex",
            "Revised < std :: sync :: RwLock",
            "Revised :: new ( Mutex",
            "Revised :: new ( RwLock",
            "Revised :: new ( std :: sync :: Mutex",
            "Revised :: new ( std :: sync :: RwLock",
        ]),
        fix: "A lock in a `Revised` changes the value with no new revision. Keep it in a plain field",
        bad: &["struct A(memo::Revised<std::sync::Mutex<Kept>>);"],
        good: &["struct A(Mutex<Revised<Kept>>);"],
    },
    // Files.
    Rule {
        name: "raw-write",
        within: CODE,
        except: &[],
        find: Any(&[
            "fs :: write (",
            "fs :: rename (",
            "fs :: remove_file (",
            "fs :: remove_dir_all (",
            "fs :: copy (",
            "fs :: hard_link (",
            "File :: create (",
            "File :: create_new (",
            "OpenOptions :: new (",
            "renameat (",
            "renameat2 (",
            "renameat_with (",
            "unlinkat (",
            "linkat (",
            "symlinkat (",
            "libc :: rename (",
            "libc :: unlink (",
            "libc :: open (",
            "libc :: truncate (",
            ". set_len (",
            ". persist ( path )",
            ". persist ( & path )",
            ". persist_noclobber (",
        ]),
        fix: "Write, move or remove a campaign file through `splat_campaign::file_batch` with the bytes Splat read. This counts also under an `allow` for another ban",
        bad: &[
            "#[allow(clippy::disallowed_methods)] fn f() { std::fs::write(p, b); }",
            "fn f() { temp.persist(path); }",
        ],
        good: &["fn f() { fs::read(p); file_batch::write(p, seen, b); }"],
    },
    Rule {
        name: "raw-io-error",
        within: CODE,
        except: &[],
        find: By(raw_io_error),
        fix: "Say a file or program fault with `splat_content::file_fault`: the system’s own words show `os error` numbers",
        bad: &[
            "fn f() { let t = fs::read(p).map_err(|e| e.to_string())?; }",
            r#"fn f() { command.spawn().map_err(|e| format!("Not started: {e}"))?; }"#,
            r#"fn f() { match fs::read(p) { Ok(b) => b, Err(e) => return Err(format!("{e}")) }; }"#,
        ],
        good: &[
            "fn f() { fs::read(p).map_err(on_read(p))?; parse(t).map_err(|e| e.to_string())?; }",
            "fn f() { match fs::read(p) { Ok(b) => b, Err(e) => return Err(cause(&e)) }; }",
        ],
    },
    Rule {
        name: "ban-allow",
        within: CODE,
        except: &[],
        find: By(|code| suppressions(code, false)),
        fix: "Call the part that `clippy.toml` names. A new suppression of a ban is a decision: raise the count",
        bad: &[
            r#"#[expect(clippy::disallowed_methods, reason = "x")] fn f() {}"#,
            "#[allow(clippy::disallowed_methods)] pub(crate) fn f() {}",
        ],
        good: &["#[allow(dead_code)] fn f() {}"],
    },
    Rule {
        name: "ban-allow-wide",
        within: CODE,
        except: &[],
        find: By(|code| suppressions(code, true)),
        fix: "Put the suppression on the one function that calls the banned path",
        bad: &[
            "#![allow(clippy::disallowed_methods)] fn f() {}",
            r#"#[allow(clippy::disallowed_methods)] #[path = "a"] pub(crate) mod page {}"#,
            "#[allow(clippy::all)] fn f() {}",
        ],
        good: &["#[deny(warnings)] fn f() {}"],
    },
];

/// One token: a name, a number, a mark (`::`, `->` and `=>` are one), an opening or closing
/// bracket, or a string as `"` + its value + `"`.
struct Token {
    text: String,
    line: usize,
    /// The other end of a bracket.
    pair: usize,
}

/// The tokens of the shipped code: no comments, and no item under `#[test]` or `#[cfg(test)]`.
fn tokens(text: &str) -> Vec<Token> {
    fn push(out: &mut Vec<Token>, text: String, span: proc_macro2::Span) {
        let (line, pair) = (span.start().line, 0);
        out.push(Token { text, line, pair });
    }
    fn skip_item(trees: &mut impl Iterator<Item = TokenTree>) {
        let mut item = false;
        for tree in trees {
            match tree {
                TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => return,
                TokenTree::Punct(mark) if mark.as_char() == ';' => return,
                TokenTree::Punct(mark) if mark.as_char() == ',' && !item => return,
                TokenTree::Ident(word) => {
                    item |= ["fn", "impl", "struct", "enum", "type"].contains(&&*word.to_string());
                }
                _ => {}
            }
        }
    }
    fn walk(stream: TokenStream, out: &mut Vec<Token>) {
        let mut trees = stream.into_iter();
        let mut joint = false;
        while let Some(tree) = trees.next() {
            let span = tree.span();
            let joined = std::mem::take(&mut joint);
            match tree {
                TokenTree::Group(group) => {
                    let words = group.stream().to_string();
                    let attribute = group.delimiter() == Delimiter::Bracket
                        && matches!(out.last(), Some(last) if last.text == "#" || last.text == "!");
                    if attribute && words.starts_with("doc =") {
                        continue;
                    }
                    if attribute
                        && (words == "test"
                            || words.starts_with("cfg (")
                            || words.starts_with("cfg("))
                        && words.contains("test")
                        && !words.contains("not")
                    {
                        skip_item(&mut trees);
                        continue;
                    }
                    let (open, close) = match group.delimiter() {
                        Delimiter::Parenthesis => ("(", ")"),
                        Delimiter::Brace => ("{", "}"),
                        Delimiter::Bracket => ("[", "]"),
                        Delimiter::None => ("", ""),
                    };
                    let at = out.len();
                    push(out, open.to_owned(), span);
                    walk(group.stream(), out);
                    out[at].pair = out.len();
                    push(out, close.to_owned(), group.span_close());
                    out.last_mut().expect("the bracket").pair = at;
                }
                TokenTree::Punct(mark) => {
                    let pair = out
                        .last()
                        .map(|last| format!("{}{}", last.text, mark.as_char()));
                    match pair {
                        Some(pair) if joined && ["::", "->", "=>"].contains(&&*pair) => {
                            out.last_mut().expect("the first mark").text = pair;
                        }
                        _ => push(out, mark.as_char().to_string(), span),
                    }
                    joint = mark.spacing() == Spacing::Joint;
                }
                TokenTree::Ident(word) => push(out, word.to_string(), span),
                TokenTree::Literal(value) => push(
                    out,
                    match syn::Lit::new(value.clone()) {
                        syn::Lit::Str(words) => format!("\"{}\"", words.value()),
                        _ => value.to_string(),
                    },
                    span,
                ),
            }
        }
    }
    let mut out = Vec::new();
    walk(text.parse().expect("the source parses"), &mut out);
    out
}

/// The last token of `pattern` when the code at `at` starts with it. Its words match one token
/// each: `_` any, `#` a number, `!x` anything but `x` (not taken), else the token itself. One
/// that starts with `"` goes to the pattern’s end: `"a"` is that string, `"a` one that starts
/// so, `"*a` one that holds it.
fn matched(code: &[Token], at: usize, pattern: &str) -> Option<usize> {
    let (words, string) = match pattern.split_once('"') {
        Some((words, string)) => (words, Some(string)),
        None => (pattern, None),
    };
    // A definition or a type (`fn font(`, `-> gpui::Font {`) is no use.
    let mut path = at;
    while path > 1 && code[path - 1].text == "::" {
        path -= 2;
    }
    let defined = path > 0 && ["fn", "->", "struct", "for"].contains(&&*code[path - 1].text);
    if defined && words.starts_with(char::is_alphabetic) {
        return None;
    }
    let mut next = at;
    for word in words.split_whitespace() {
        let text = code.get(next).map_or("", |token| &token.text);
        if let Some(other) = word.strip_prefix('!').filter(|other| !other.is_empty()) {
            if text == other {
                return None;
            }
            continue;
        }
        let fits = match word {
            "_" => true,
            "#" => text.starts_with(|c: char| c.is_ascii_digit()),
            _ => text == word,
        };
        if !fits {
            return None;
        }
        next += 1;
    }
    if let Some(string) = string {
        let value = code.get(next)?.text.strip_prefix('"')?;
        let fits = match string.strip_prefix('*') {
            Some(part) => value.contains(part),
            None if string.ends_with('"') => value == string,
            None => value.starts_with(string),
        };
        if !fits {
            return None;
        }
        next += 1;
    }
    Some(next - 1)
}

/// Where each match of a pattern ends: the opening bracket, for a pattern of a call.
fn all(code: &[Token], patterns: &[&str]) -> Vec<usize> {
    let ends = |at| patterns.iter().filter_map(move |p| matched(code, at, p));
    (0..code.len()).flat_map(ends).collect()
}

/// The arguments of the call that opens at `open`.
fn arguments(code: &[Token], open: usize) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let (mut start, mut at) = (open + 1, open + 1);
    while at < code[open].pair {
        match &*code[at].text {
            "," => {
                found.push(start..at);
                start = at + 1;
            }
            "(" | "[" | "{" => at = code[at].pair,
            _ => {}
        }
        at += 1;
    }
    found.push(start..at);
    found
}

/// The method calls after the call that opens at `open`: each name and its opening bracket.
fn chain(code: &[Token], open: usize) -> Vec<(&str, usize)> {
    let mut found = Vec::new();
    let mut at = code[open].pair + 1;
    while let Some(open) = matched(code, at, ". _ (") {
        found.push((&*code[open - 1].text, open));
        at = code[open].pair + 1;
    }
    found
}

fn strings(code: &[Token]) -> impl DoubleEndedIterator<Item = &str> {
    code.iter()
        .filter_map(|token| token.text.strip_prefix('"')?.strip_suffix('"'))
}

/// The tokens that hold a string which `test` accepts.
fn strings_where(code: &[Token], test: impl Fn(&str) -> bool) -> Vec<usize> {
    (0..code.len())
        .filter(|&at| strings(&code[at..=at]).any(&test))
        .collect()
}

fn raw_symbol(code: &[Token]) -> Vec<usize> {
    let mut found = strings_where(code, |words| words.contains(['⋯', '⚠', 'ⓘ', '▾', '▸', '✕']));
    found.retain(|&at| at < 2 || matched(code, at - 2, "name (").is_none());
    found
}

fn straight_apostrophe(code: &[Token]) -> Vec<usize> {
    strings_where(code, |words| {
        let chars: Vec<char> = words.chars().collect();
        chars.windows(3).any(|w| {
            w[1] == '\'' && (w[0].is_alphanumeric() || w[0] == '}') && w[2].is_alphabetic()
        })
    })
}

fn hp_fraction(code: &[Token]) -> Vec<usize> {
    strings_where(code, |words| {
        let Some((left, right)) = words.split_once('/') else {
            return false;
        };
        let current = left
            .trim_end()
            .strip_suffix('}')
            .and_then(|l| l.rsplit_once('{'));
        let maximum = right
            .trim_start()
            .strip_prefix('{')
            .and_then(|r| r.split_once('}'));
        match (current, maximum) {
            (Some((_, "")), Some(("", _))) => words.contains("HP") || words == "{} / {}",
            (Some((_, current)), Some((maximum, _))) => {
                ["hp", "current_hp", "current"].contains(&current)
                    || ["max", "max_hp", "maximum"].contains(&maximum)
            }
            _ => false,
        }
    })
}

/// A joined list after a label, written in the format or bound to a name just before it.
fn fact_by_hand(code: &[Token]) -> Vec<usize> {
    let joined = |code: &[Token]| !all(code, &["join ( \"*·"]).is_empty();
    let mut found = all(code, &["format ! ("]);
    found.retain(|&open| {
        let inside = &code[open + 1..code[open].pair];
        let Some(words) = strings(inside)
            .next()
            .filter(|words| words.contains("}: {"))
        else {
            return false;
        };
        let inline = words.split('{').filter_map(|rest| rest.split('}').next());
        let given = (0..inside.len()).filter(|&at| at == 0 || inside[at - 1].text != ".");
        let given = given.map(|at| &*inside[at].text);
        let start = code[..open]
            .iter()
            .rposition(|t| t.text == "fn")
            .unwrap_or(0);
        let bound = |name: &str| {
            let at = (start..open).rfind(|&at| {
                matched(code, at, "let _").is_some_and(|end| code[end].text == name)
            })?;
            let end = code[at..open].iter().position(|token| token.text == ";")?;
            Some(joined(&code[at..at + end]))
        };
        joined(inside) || inline.chain(given).any(|name| bound(name) == Some(true))
    });
    found
}

fn empty_state(code: &[Token]) -> Vec<usize> {
    let third = |open| strings(&code[arguments(code, open).get(2)?.clone()]).next();
    let mut found = all(code, &["empty_state ("]);
    found.retain(|&open| third(open) == Some(""));
    let mut titles = all(
        code,
        &["text ( Type :: Title ,", "text ( crate :: Type :: Title ,"],
    );
    titles.retain(|&at| {
        let open = code[..at].iter().rposition(|token| token.text == "(");
        open.and_then(third)
            .is_some_and(|words| words.starts_with("No "))
    });
    found.extend(titles);
    found
}

fn copy_feedback(code: &[Token]) -> Vec<usize> {
    let mut found = all(code, &["Button :: _ ("]);
    found.retain(|&open| {
        let mut arguments = arguments(code, open).into_iter();
        let choice = arguments.find(|words| code[words.start].text == "if");
        choice.is_some_and(|words| strings(&code[words]).any(|words| words == "Copied"))
    });
    found
}

fn button_row(code: &[Token]) -> Vec<usize> {
    let button = |open: &usize| {
        matched(code, open + 1, "Button ::").is_some()
            || matched(code, open + 1, "kit :: Button ::").is_some()
    };
    let mut found = all(code, &["wrapping_row (", "h_flex (", "flex_row (", "div ("]);
    found.retain(|&open| {
        let chain = chain(code, open);
        let has = |name: &str| chain.iter().any(|(method, _)| *method == name);
        let mut parts = chain.iter().filter(|(method, _)| *method == "child");
        (code[open - 1].text == "wrapping_row" || has("flex_wrap"))
            && !["children", "when", "when_some"].into_iter().any(has)
            && parts.clone().count() > 1
            && parts.all(|(_, open)| button(open))
    });
    found
}

fn list_row_by_hand(code: &[Token]) -> Vec<usize> {
    let makers = all(code, &["-> Row {", "-> kit :: Row {"])
        .into_iter()
        .filter_map(|at| {
            let at = code[..at].iter().rposition(|token| token.text == "fn")?;
            Some(format!("{} (", code[at + 1].text))
        });
    let makers: Vec<String> = ["Row :: new (", "two_line_row ("]
        .map(str::to_owned)
        .into_iter()
        .chain(makers)
        .collect();
    let makers: Vec<&str> = makers.iter().map(String::as_str).collect();
    let mut found = all(code, &makers);
    found.retain(|&open| {
        let chain = chain(code, open);
        let has = |name: &str| chain.iter().any(|(method, _)| *method == name);
        has("on_click") && !has("listed") && !has("bind")
    });
    found.extend(all(
        code,
        &[
            "Listed :: by_hand (",
            "uniform_column (",
            "measured_column (",
            "uniform_list (",
            "gpui :: list (",
        ],
    ));
    found
}

/// The choices are fixed when they are an array or a constant, and each method after it keeps
/// its size.
fn dropdown_from_data(code: &[Token]) -> Vec<usize> {
    const SIZE_KEEPING: [&str; 10] = [
        "map",
        "iter",
        "into_iter",
        "cloned",
        "copied",
        "collect",
        "to_vec",
        "to_owned",
        "clone",
        "into",
    ];
    let fixed = |choices: Range<usize>| {
        let (mut root, mut at) = (choices.end, choices.start);
        while at < choices.end {
            match &*code[at].text {
                "." if !SIZE_KEEPING.contains(&&*code[at + 1].text) => return false,
                "." => root = root.min(at),
                "(" | "[" | "{" => at = code[at].pair,
                "!" => return false,
                _ => {}
            }
            at += 1;
        }
        let constant = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
        code[root - 1].text == "]" || code[root - 1].text.chars().all(constant)
    };
    let mut found = all(code, &["Dropdown :: keyed ("]);
    found.retain(|&open| !fixed(arguments(code, open)[2].clone()));
    found
}

fn reason_end_mark(code: &[Token]) -> Vec<usize> {
    let mut found = all(code, &[". blocked (", "blocked_if (", "blocked_reason ("]);
    found.retain(|&open| {
        let last = strings(&code[open..code[open].pair]).rfind(|words| !words.is_empty());
        last.is_some_and(|words| {
            !words
                .trim_end_matches(['”', '’', ')'])
                .ends_with(['.', '?', '!'])
        })
    });
    found
}

fn arrow_label(code: &[Token]) -> Vec<usize> {
    let arrow = |c: char| matches!(c, '\u{2190}'..='\u{21FF}' | '\u{27F0}'..='\u{27FF}' | '\u{2900}'..='\u{297F}' | '\u{2B00}'..='\u{2BFF}' | '<' | '>' | '‹' | '›' | '«' | '»');
    let bare = |label: &[Token]| match strings(label).next() {
        Some(words) => {
            label.len() == 1
                && !words.trim().is_empty()
                && words.chars().all(|c| c == ' ' || arrow(c))
        }
        None => label.last().is_some_and(|name| {
            name.text == "HISTORY_BACK"
                || name.text.starts_with("ARROW_")
                || name.text.starts_with("CARET_")
        }),
    };
    let mut found = all(
        code,
        &["Button :: _ (", "Link :: new (", "IconButton :: new ("],
    );
    found.retain(|&open| {
        let label = arguments(code, open).get(1).cloned();
        label.is_some_and(|label| bare(&code[label]))
    });
    found
}

/// A system error written into words: in the closure of a `map_err` on a file or process call,
/// or in the `Err` arm of a `match` on one.
fn raw_io_error(code: &[Token]) -> Vec<usize> {
    const CALLS: [&str; 25] = [
        "fs :: _ (",
        "File :: _ (",
        "tempfile :: _",
        "NamedTempFile :: _ (",
        ". read_dir (",
        ". metadata (",
        ". canonicalize (",
        ". spawn (",
        ". wait (",
        ". try_wait (",
        ". reopen (",
        ". try_clone (",
        ". symlink_metadata (",
        ". open (",
        ". seek (",
        ". read_exact (",
        ". read_to_end (",
        ". read_to_string (",
        ". write_all (",
        ". sync_all (",
        ". sync_data (",
        ". flush (",
        ". file_type (",
        ". tempfile_in (",
        ". try_exists (",
    ];
    let system = |code: &[Token]| !all(code, &CALLS).is_empty();
    let written = |body: &[Token], name: &str| {
        let (plain, format) = (format!("{{{name}}}"), format!("{{{name}:"));
        !all(body, &[&format!("{name} . to_string (")]).is_empty()
            || strings(body).any(|words| words.contains(&plain) || words.contains(&format))
            || !all(body, &["format ! ("]).is_empty()
                && !all(body, &[&format!(", {name} )")]).is_empty()
    };
    let mut found = all(code, &[". map_err ("]);
    found.retain(|&open| {
        let body = &code[open + 1..=code[open].pair];
        let words = if body[0].text == "|" {
            written(body, &body[1].text)
        } else {
            body[body.len() - 2].text == "to_string"
        };
        let mut start = open - 2;
        while start > 0 {
            let before = &code[start - 1];
            start = match &*before.text {
                ")" | "]" => before.pair,
                "." | "?" | "::" | "&" => start - 1,
                text if text.starts_with(|c: char| c.is_alphanumeric() || c == '_') => start - 1,
                _ => break,
            };
        }
        words && system(&code[start..open])
    });
    for at in all(code, &["match"]) {
        let open = (at..code.len()).find(|&at| code[at].text == "{");
        let Some(open) = open.filter(|&open| system(&code[at..open])) else {
            continue;
        };
        let mut arm = None;
        let mut next = open + 1;
        while next < code[open].pair {
            match (&*code[next].text, arm) {
                ("Err", _) if matched(code, next, "Err ( _ ) =>").is_some() => arm = Some(next + 2),
                ("=>", Some(name)) if next > name + 2 => arm = None,
                _ => {}
            }
            let end = code[next].pair.max(next);
            if let Some(name) = arm.filter(|name| next > name + 2)
                && written(&code[name + 3..=end], &code[name].text)
            {
                found.push(name);
                arm = None;
            }
            next = end + 1;
        }
    }
    found
}

/// Suppressions of the Clippy bans: `wide` ones stand on a file, a module, an `impl` or a trait,
/// or free every lint.
fn suppressions(code: &[Token], wide: bool) -> Vec<usize> {
    let mut found = all(code, &["allow (", "expect ("]);
    found.retain(|&open| {
        let inside = &code[open..code[open].pair];
        let everything = !all(inside, &["clippy :: all", "warnings"]).is_empty();
        let ban = !all(inside, &["disallowed_methods"]).is_empty();
        let Some(mark) = code[..open].iter().rposition(|token| token.text == "#") else {
            return false;
        };
        let inner = code[mark + 1].text == "!";
        let bracket = mark + 1 + usize::from(inner);
        if code[bracket].text != "[" || code[bracket].pair < open {
            return false;
        }
        let mut item = code[bracket].pair + 1;
        while let Some(token) = code.get(item) {
            item = match &*token.text {
                "#" => code[item + 1].pair + 1,
                "(" => token.pair + 1,
                "pub" | "unsafe" => item + 1,
                _ => break,
            };
        }
        let scope = code
            .get(item)
            .is_some_and(|t| ["mod", "impl", "trait"].contains(&&*t.text));
        everything && wide || ban && !everything && wide == (inner || scope)
    });
    found
}

fn findings(rule: &Rule, path: &str, code: &[Token]) -> Vec<usize> {
    let covers = |paths: &[&str]| paths.iter().any(|prefix| path.starts_with(prefix));
    if !covers(rule.within) || covers(rule.except) {
        return Vec::new();
    }
    let found = match rule.find {
        Any(patterns) => all(code, patterns),
        By(find) => find(code),
    };
    found.into_iter().map(|at| code[at].line).collect()
}

/// Tests, their harness and fixtures do not ship, and the design system owns the raw values.
fn read(path: &str) -> bool {
    let test = ["test", "harness", "fixtures", "captures", "build.rs"];
    !path.starts_with("src/design/") && !test.iter().any(|word| path.contains(word))
}

#[test]
fn the_shipped_code_keeps_the_design_rules() {
    let mut allowed: BTreeMap<String, usize> = include_str!("lint_allowlist.txt")
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let (key, count) = line.rsplit_once(' ').expect("`path rule count`");
            (key.to_owned(), count.parse().expect("a count"))
        })
        .collect();
    let mut problems = Vec::new();
    let mut stores = 0;
    crate::rust_sources(&["src", "crates"], |path, text| {
        if !read(path) {
            return;
        }
        let code = tokens(text);
        stores += code
            .windows(3)
            .filter(|w| {
                matches!(w[0].text.as_str(), ":" | "::") && w[1].text == "Acts" && w[2].text == "<"
            })
            .count();
        for rule in RULES {
            let lines = findings(rule, path, &code);
            let limit = allowed
                .remove(&format!("{path} {}", rule.name))
                .unwrap_or(0);
            let (name, count) = (rule.name, lines.len());
            if count > limit {
                let fix = rule.fix;
                problems.push(format!(
                    "{path} {name} {count} (allowed {limit}), lines {lines:?}. {fix}."
                ));
            } else if count < limit {
                problems.push(format!("{path} {name}: lower the allowlist to {count}."));
            }
        }
    });
    // The three Reader instances share one field declaration.
    // A run's added result shares the run step's ticket and route.
    let table = include_str!("../gui/kit/undo_key.rs");
    let routes = table.matches("q.visit(").count()
        + table.matches("q.fight(").count()
        + table.matches("q.rows(").count();
    if stores + 2 != routes {
        problems.push(format!(
            "Undo table has {routes} routes for {stores} stores and two more readers."
        ));
    }
    problems.extend(
        allowed
            .keys()
            .map(|key| format!("{key}: no such file or rule.")),
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn each_rule_finds_its_fault_and_no_more() {
    for rule in RULES {
        let path = rule.within[0].trim_end_matches(".rs").to_owned() + "a.rs";
        let path = if rule.within[0].ends_with(".rs") {
            rule.within[0]
        } else {
            &path
        };
        for (lines, faults) in [(rule.bad, 1), (rule.good, 0)] {
            for line in lines {
                let found = findings(rule, path, &tokens(line)).len();
                assert_eq!(found, faults, "{}: {line}", rule.name);
            }
        }
    }
    let hidden = "#[cfg(test)]\nmod tests { fn f() { fs::write(p, b); } }\n#[test] fn t() { fs::write(p, b); }";
    assert!(
        all(&tokens(hidden), &["fs :: write ("]).is_empty(),
        "tests do not ship"
    );
}

/// No Clippy level frees the bans outside the source, where no count sees it.
#[test]
fn no_setting_frees_the_clippy_bans() {
    let root = crate::workspace();
    let folders =
        ["src", "crates"].map(|folder| fs::read_dir(root.join(folder)).expect("a folder"));
    let manifests = folders
        .into_iter()
        .flatten()
        .map(|item| item.expect("an item").path());
    for folder in manifests.chain([root.to_owned()]) {
        let text = fs::read_to_string(folder.join("Cargo.toml")).unwrap_or_default();
        assert!(!text.contains("disallowed_methods"), "{}", folder.display());
    }
    let devenv = fs::read_to_string(root.join("devenv.nix")).expect("devenv.nix");
    let check = devenv
        .lines()
        .find(|line| line.contains("scripts.check.exec"));
    let check = check.expect("the check script");
    assert!(
        check.contains("-D warnings") && !check.contains("-A "),
        "{check}"
    );
}
