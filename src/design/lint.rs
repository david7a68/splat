//! No raw colours or text sizes outside the design system, and no straight apostrophe in UI
//! words; phrases and facts have one owner. The scan reads every Rust file of the app and the
//! logic crates, the GPUI pages (`src/gui/`) too. The allowlist can only shrink: a count above
//! it fails, and a count below it asks you to lower it.
mod kit;

use std::{collections::BTreeMap, fs};

const ALLOWLIST: &str = include_str!("lint_allowlist.txt");
/// GPUI's ways to make a colour from numbers or by its name. Only the tokens (`design::tokens`)
/// and the GPUI theme (`gui::theme`) make colours.
const RAW_COLOURS: [&str; 12] = [
    "rgb(",
    "rgba(",
    "hsla(",
    "Rgba {",
    "Hsla {",
    "Color::from_rgb(",
    "gpui::red()",
    "gpui::green()",
    "gpui::blue()",
    "gpui::yellow()",
    "gpui::white()",
    "opaque_grey(",
];

fn followed_by_number(text: &str) -> bool {
    text.trim_start()
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || c == '-')
}

/// The words inside each string literal that opens and closes on this line of code.
fn string_literals(code: &str) -> Vec<&str> {
    // A `'"'` character literal would turn the line inside out, so such a line has none.
    if code.contains("'\"'") {
        return Vec::new();
    }
    let mut literals = Vec::new();
    let mut start = None;
    let mut escaped = false;
    for (at, c) in code.char_indices() {
        match (start, c) {
            (Some(_), '\\') if !escaped => escaped = true,
            (Some(from), '"') if !escaped => {
                literals.push(&code[from..at]);
                start = None;
            }
            (None, '"') => start = Some(at + 1),
            _ => escaped = false,
        }
    }
    literals
}

/// A straight apostrophe inside a word (`campaign's`, `{name}'s`). UI words use `’`.
fn straight_apostrophe(words: &str) -> bool {
    let chars: Vec<char> = words.chars().collect();
    chars
        .windows(3)
        .any(|w| w[1] == '\'' && (w[0].is_alphanumeric() || w[0] == '}') && w[2].is_alphabetic())
}

/// A font made by hand on one line of code: it has no fallbacks, so its symbols (`× ½`) and
/// icons shape apart from the drawn text's. Every font comes from `theme::font`, through
/// `Type::font`, `Type::icons` or `TypeExt` (docs/design-system.md, Type: Fallback); only that
/// owner function writes a `gpui::Font`.
fn font_by_hand(line: &str) -> bool {
    let code = line.split("//").next().unwrap_or("");
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    // A family set on its own keeps the fallbacks of the parent, or has none at a root (a hover
    // tip, a drag preview).
    let family = code.contains(".font_family(");
    // A literal of a font or a text style; a return type (`-> gpui::Font {`) makes none.
    let literal = ["Font {", "TextStyle {"].iter().any(|pattern| {
        code.match_indices(pattern)
            .any(|(at, _)| !code[..at].ends_with(ident) && !code[..at].contains("->"))
    });
    // `gpui::font`, or a bare `font(` (a `use` of it); not a method, a definition or the
    // theme's own function (`theme::font`, `self::font` inside the theme).
    let call = code.match_indices("font(").any(|(at, _)| {
        let before = &code[..at];
        !before.ends_with(|c: char| ident(c) || c == '.')
            && !before.ends_with("fn ")
            && !before.ends_with("theme::")
            && !before.ends_with("self::")
    });
    let empty = ["fallbacks: None", "fallbacks: Default"]
        .iter()
        .any(|pattern| code.contains(pattern));
    family || literal || call || empty
}

/// The lines of the one function that writes a `gpui::Font` (`theme::font`), from its signature
/// to its closing brace; no lines in another file.
fn font_owner(key: &str, code: &str) -> std::ops::Range<usize> {
    let lines: Vec<&str> = code.lines().collect();
    let start = (key == "src/gui/theme.rs")
        .then(|| {
            lines
                .iter()
                .position(|line| line.starts_with("pub fn font(family: &'static str"))
        })
        .flatten();
    match start {
        Some(start) => {
            let end = lines[start..]
                .iter()
                .position(|line| *line == "}")
                .map_or(start, |end| start + end);
            start..end + 1
        }
        None => 0..0,
    }
}

/// Every raw visual value on one line of code, by the rule it breaks.
fn violations(line: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    let code = line.split("//").next().unwrap_or("");
    // UI words use curly marks (docs/design-system.md, Widgets). File content, such as YAML or
    // a prompt for a model, keeps straight ones and is counted in the allowlist.
    if string_literals(code).into_iter().any(straight_apostrophe) {
        found.push("straight-apostrophe");
    }
    if RAW_COLOURS.iter().any(|pattern| {
        code.match_indices(pattern).any(|(at, _)| {
            let before = &code[..at];
            // A name that ends in the pattern (`to_rgb(`) is another function, and a return
            // type (`-> Hsla {`) makes no colour.
            !before.ends_with(|c: char| c.is_alphanumeric() || c == '_')
                && !before.trim_end().ends_with("->")
        })
    }) {
        found.push("raw-colour");
    }
    for symbol in ['⋯', '⚠', 'ⓘ', '▾', '▸', '✕'] {
        if code.contains(symbol) && !code.contains(".name(") {
            found.push("raw-symbol");
        }
    }
    for pattern in [".size(", ".text_size(px(", ".line_height(px("] {
        if code
            .match_indices(pattern)
            .any(|(at, _)| followed_by_number(&code[at + pattern.len()..]))
        {
            found.push("raw-size");
        }
    }
    found
}

/// Blocked reasons without an end mark, read by `syn`: the last non-empty string literal in the
/// arguments of a `.blocked(…)` or `.blocked_if(…)` method call or a `blocked_reason(…)` call,
/// on lines up to `last_line`.
fn reasons_without_end_mark(file: &syn::File, last_line: usize) -> usize {
    use syn::visit::{self, Visit};
    struct Literals(Vec<String>);
    impl<'ast> Visit<'ast> for Literals {
        fn visit_lit_str(&mut self, literal: &'ast syn::LitStr) {
            self.0.push(literal.value());
        }
    }
    struct Reasons {
        last_line: usize,
        bad: usize,
    }
    impl Reasons {
        fn check<'a>(&mut self, line: usize, args: impl Iterator<Item = &'a syn::Expr>) {
            if line > self.last_line {
                return;
            }
            let mut literals = Literals(Vec::new());
            for arg in args {
                literals.visit_expr(arg);
            }
            if literals
                .0
                .iter()
                .rfind(|words| !words.is_empty())
                .is_some_and(|words| {
                    !words
                        .trim_end_matches(['”', '’', ')'])
                        .ends_with(['.', '?', '!'])
                })
            {
                self.bad += 1;
            }
        }
    }
    impl<'ast> Visit<'ast> for Reasons {
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            if call.method == "blocked" || call.method == "blocked_if" {
                self.check(call.method.span().start().line, call.args.iter());
            }
            visit::visit_expr_method_call(self, call);
        }
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(path) = &*call.func
                && path
                    .path
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "blocked_reason")
            {
                use syn::spanned::Spanned;
                self.check(call.span().start().line, call.args.iter());
            }
            visit::visit_expr_call(self, call);
        }
    }
    let mut reasons = Reasons { last_line, bad: 0 };
    reasons.visit_file(file);
    reasons.bad
}

/// Whether a label is only arrows (and spaces): a bare back or forward arrow with no word.
fn arrow_only(label: &str) -> bool {
    use super::icons::phosphor;
    let glyphs = [
        phosphor::ARROW_LEFT,
        phosphor::ARROW_RIGHT,
        phosphor::ARROW_UP,
        phosphor::ARROW_DOWN,
        phosphor::ARROW_U_UP_LEFT,
        phosphor::ARROW_BEND_UP_LEFT,
        phosphor::ARROW_ARC_LEFT,
        phosphor::ARROW_CIRCLE_LEFT,
        phosphor::ARROW_ELBOW_UP_LEFT,
        phosphor::ARROW_FAT_LEFT,
        phosphor::CARET_LEFT,
        phosphor::CARET_RIGHT,
        phosphor::CARET_UP,
        phosphor::CARET_DOWN,
    ];
    let arrow = |c: char| {
        matches!(c as u32, 0x2190..=0x21FF | 0x27F0..=0x27FF | 0x2900..=0x297F | 0x2B00..=0x2BFF)
            || "<>‹›«»".contains(c)
            || glyphs.iter().any(|glyph| glyph.starts_with(c))
    };
    let label = label.trim();
    !label.is_empty() && label.chars().filter(|c| !c.is_whitespace()).all(arrow)
}

/// Whether a path's last segment names an arrow glyph: the reader's back arrow, or any of
/// Phosphor's `ARROW_…` and `CARET_…` families (`design::icons::phosphor::ARROW_LEFT`).
fn arrow_name(name: &str) -> bool {
    name == "HISTORY_BACK" || name.starts_with("ARROW_") || name.starts_with("CARET_")
}

/// Whether a label argument is an arrow alone: a string literal of arrows, or a path whose last
/// segment names an arrow ([`arrow_name`]), also inside parentheses or a reference.
fn arrow_argument(argument: Option<&syn::Expr>) -> bool {
    match argument {
        Some(syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(label),
            ..
        })) => arrow_only(&label.value()),
        Some(syn::Expr::Path(path)) => path
            .path
            .segments
            .last()
            .is_some_and(|segment| arrow_name(&segment.ident.to_string())),
        Some(syn::Expr::Reference(reference)) => arrow_argument(Some(&reference.expr)),
        Some(syn::Expr::Paren(inner)) => arrow_argument(Some(&inner.expr)),
        Some(syn::Expr::Group(inner)) => arrow_argument(Some(&inner.expr)),
        _ => false,
    }
}

/// Kit controls whose label is only an arrow, read by `syn`, on lines up to `last_line`: the
/// label (the second argument) of `Button::primary`, `secondary`, `quiet` or `destructive`, of
/// `Link::new` and `link`, and the icon of `IconButton::new(id, icon, name)`, when it is a
/// literal of arrows alone or names an arrow glyph (`icons::phosphor::ARROW_LEFT`). Limit: an
/// arrow behind another name (a local `const` or binding) passes.
fn arrow_labels(file: &syn::File, last_line: usize) -> usize {
    use syn::{
        spanned::Spanned,
        visit::{self, Visit},
    };
    struct Labels {
        last_line: usize,
        bad: usize,
    }
    impl<'ast> Visit<'ast> for Labels {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(path) = &*call.func {
                let names: Vec<String> = path
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect();
                let last = names.last().map_or("", String::as_str);
                let owner = names
                    .len()
                    .checked_sub(2)
                    .map_or("", |at| names[at].as_str());
                let labelled = owner == "Button"
                    && ["quiet", "secondary", "primary", "destructive"].contains(&last)
                    || ["Link", "IconButton"].contains(&owner) && last == "new"
                    || owner == "kit" && last == "link";
                if labelled
                    && call.span().start().line <= self.last_line
                    && arrow_argument(call.args.iter().nth(1))
                {
                    self.bad += 1;
                }
            }
            visit::visit_expr_call(self, call);
        }
    }
    let mut labels = Labels { last_line, bad: 0 };
    labels.visit_file(file);
    labels.bad
}

/// Whether a drop-down's choices are a fixed set: an array literal, a constant (a path whose
/// last segment is in capitals: `KINDS`, `Kind::ALL`), or one of those through methods that keep
/// its size (`.map(…)`, `.iter()`, `.collect()`: `SIZE_KEEPING`), also behind a reference or
/// parentheses. Any other method counts, even on a fixed set: `["All"].into_iter().chain(labels)`
/// and `KINDS.iter().filter(…)` are not known to stay small.
fn fixed_choices(choices: &syn::Expr) -> bool {
    /// The methods that give as many items as they take.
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
    match choices {
        syn::Expr::Array(_) => true,
        syn::Expr::Path(path) => path.path.segments.last().is_some_and(|segment| {
            let name = segment.ident.to_string();
            name.chars().any(char::is_alphabetic)
                && name
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        }),
        syn::Expr::MethodCall(call) => {
            SIZE_KEEPING.contains(&call.method.to_string().as_str())
                && fixed_choices(&call.receiver)
        }
        syn::Expr::Reference(inner) => fixed_choices(&inner.expr),
        syn::Expr::Paren(inner) => fixed_choices(&inner.expr),
        syn::Expr::Group(inner) => fixed_choices(&inner.expr),
        _ => false,
    }
}

/// Drop-downs whose choices are not a fixed set, read by `syn`, on lines up to `last_line`:
/// `Dropdown::new(id, name, choices, chosen)` and `Dropdown::keyed(…)` whose `choices` (the third
/// argument) is not [`fixed_choices`]. A list that grows with the campaign is a `kit::Picker`;
/// a list built from data that stays small (a campaign's settings, a recording's parts, the
/// machine's devices) is a count in the allowlist, which a reviewer reads. Limit: a fixed set
/// behind a local binding counts, and a growing list behind a constant's name passes.
fn dropdowns_from_data(file: &syn::File, last_line: usize) -> usize {
    use syn::{
        spanned::Spanned,
        visit::{self, Visit},
    };
    struct Dropdowns {
        last_line: usize,
        found: usize,
    }
    impl<'ast> Visit<'ast> for Dropdowns {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(path) = &*call.func {
                let names: Vec<String> = path
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect();
                let dropdown = names.len() >= 2
                    && names[names.len() - 2] == "Dropdown"
                    && ["new", "keyed"].contains(&names[names.len() - 1].as_str());
                if dropdown
                    && call.span().start().line <= self.last_line
                    && call
                        .args
                        .iter()
                        .nth(2)
                        .is_some_and(|choices| !fixed_choices(choices))
                {
                    self.found += 1;
                }
            }
            visit::visit_expr_call(self, call);
        }
    }
    let mut dropdowns = Dropdowns {
        last_line,
        found: 0,
    };
    dropdowns.visit_file(file);
    dropdowns.found
}

/// Phrases with one owner file: the one function that writes that form. A literal outside its
/// owner fails (round 27 family F4: one fact in two forms).
fn phrase_owner(path: &str, words: &str) -> bool {
    let owned = [
        // The XP of an encounter or a reward.
        (words.contains("XP {"), "src/difficulty.rs"),
        // A fault's place: `fault_words`.
        (words.contains("· line {"), "src/design/outcome.rs"),
        // A count of chosen things: `chosen_count`.
        (
            words.contains("} of {") && words.ends_with("chosen"),
            "src/design/outcome.rs",
        ),
        // A message's close icon (N6): `MessageChoice::Dismiss` names and places it.
        (
            words.starts_with("Dismiss this ") || words.starts_with("Dismiss the "),
            "src/design/outcome.rs",
        ),
        // A save state's word: `SaveWord::words`, and the local forms it replaced.
        (
            matches!(
                words,
                "Saved"
                    | "Saving…"
                    | "Unsaved"
                    | "Not saved"
                    | "Changed on disk"
                    | "Notes saved"
                    | "Changes saved"
            ),
            "src/design/save_row.rs",
        ),
    ];
    owned
        .iter()
        .any(|(found, owner)| *found && !path.ends_with(owner))
}

/// The message rules of one file (package M, round 28), on its code before an inline test
/// module (`code`, the first `last_line` lines of `text`). Calls are read by `syn`, never matched
/// as text. Each rule here is a count per file in the allowlist. "Shrink only" holds for a count
/// alone: a change that raises a count and its allowance together passes this test, so a
/// reviewer reads every raised line (AGENTS.md).
///
/// - `reason-end-mark`: a blocked reason without `.`, `?` or `!`.
/// - `phrase-owner`: a phrase in a string literal outside its owner file.
/// - `arrow-label`: a control whose label is only an arrow, as a literal or by the glyph's name
///   (`Button::quiet(id, "←")`, `IconButton::new(id, icons::phosphor::ARROW_LEFT, name)`; see
///   `arrow_labels`). A back control always shows its word (K4b, R38).
/// - `dropdown-from-data`: a `Dropdown` whose choices are not a fixed set (`dropdowns_from_data`).
///   A list that grows with the campaign is a `kit::Picker` (audit T3).
fn message_rules(path: &str, text: &str, file: &syn::File, last_line: usize) -> Vec<&'static str> {
    let mut found = Vec::new();
    for line in text.lines().take(last_line) {
        let line = line.split("//").next().unwrap_or("");
        if string_literals(line)
            .into_iter()
            .any(|words| phrase_owner(path, words))
        {
            found.push("phrase-owner");
        }
    }
    found.extend((0..reasons_without_end_mark(file, last_line)).map(|_| "reason-end-mark"));
    found.extend((0..arrow_labels(file, last_line)).map(|_| "arrow-label"));
    found.extend((0..dropdowns_from_data(file, last_line)).map(|_| "dropdown-from-data"));
    found
}

/// Format strings are Rust literals, so read them through `syn`, including raw and multiline
/// literals. The formatter owns HP fractions; sheet facts go through the separator-free part.
///
/// `fact-owner` (ruling M5): a sheet fact is drawn only by `design::fact`. Outside
/// `src/design/fact.rs`, read by `syn` per function (a method too), following each value to
/// where it is used, it counts a local copy of the part:
/// - a fact format: a format string with `{…}: {…}` whose value is joined by the middle dot,
///   given as an argument (`values.join(" · ")`) or read through a name bound to such a join
///   (`{values}`), whatever the helper is called;
/// - a tile label with no colon: a format string of placeholders and spaces only (`{}{} {}`,
///   raw or not) given as the label of a stat tile (`stat_tile`, `roll_tile`, `metric`,
///   `roll_metric`), directly or through a name bound to it; the part's form is
///   `fact::tile_label`;
/// - a rolling tile: `rolls::link(…, Type::NumeralLarge, …)`; the part is `fact::roll_tile`.
///
/// A name is bound to a value by a `let` of it or of another such name, typed or not, also
/// through a chain (`let b = a.clone(); let c: &str = &b;`: `clone`, `to_owned`, `to_string`,
/// `as_str`, `into`, a reference); a new binding of the name ends it. The named legacy exceptions are counts in
/// the allowlist.
///
/// Named limits (ruling of the PR 470 review): the rule reads one function at a time. It does
/// not find a join made in another function and returned (`fn joined() -> String`), nor a
/// label made in a closure and passed through another function (`label()`) into `stat_tile`.
/// Review finds those; `docs/design-system.md` (Party) names them too.
fn format_rules(path: &str, file: &syn::File, last_line: usize) -> Vec<&'static str> {
    use syn::spanned::Spanned;
    use syn::visit::Visit;
    /// The stat tile calls whose second argument is the tile's label.
    const TILES: [&str; 4] = ["stat_tile", "roll_tile", "metric", "roll_metric"];
    /// What one function does that a fact's part owns.
    #[derive(Default, Clone)]
    struct Fact {
        /// The names bound to values joined by the middle dot.
        dot_names: std::collections::BTreeSet<String>,
        /// The names bound to a format of placeholders and spaces only, each with its format
        /// site: a name bound to another name has that name's site.
        bare_names: std::collections::BTreeMap<String, usize>,
        /// The format sites of `bare_names` so far, and those already counted (one count per
        /// format site, however often and under however many names it is used).
        sites: usize,
        counted: std::collections::BTreeSet<usize>,
        /// The local copies found.
        copies: usize,
    }
    /// A format string of placeholders and spaces only, two placeholders or more and a space.
    fn bare(words: &str) -> bool {
        if words.contains("{{") || words.contains("}}") {
            return false;
        }
        let (mut places, mut rest, mut inside) = (0, String::new(), false);
        for c in words.chars() {
            match (inside, c) {
                (false, '{') => inside = true,
                (true, '}') => {
                    inside = false;
                    places += 1;
                }
                (true, _) => {}
                (false, c) => rest.push(c),
            }
        }
        places >= 2 && !rest.is_empty() && rest.chars().all(|c| c == ' ')
    }
    /// A macro's arguments, when they parse as expressions.
    fn macro_args(mac: &syn::Macro) -> Option<Vec<syn::Expr>> {
        mac.parse_body_with(
            syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated,
        )
        .ok()
        .map(|args| args.into_iter().collect())
    }
    /// The format string of a macro call (`format!("…", …)`), raw or not.
    fn template(expr: &syn::Expr) -> Option<String> {
        let syn::Expr::Macro(call) = expr else {
            return None;
        };
        match macro_args(&call.mac)?.first()? {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(words),
                ..
            }) => Some(words.value()),
            _ => None,
        }
    }
    /// `expr` without the references around it (`&label`).
    fn unref(expr: &syn::Expr) -> &syn::Expr {
        match expr {
            syn::Expr::Reference(reference) => unref(&reference.expr),
            other => other,
        }
    }
    /// The name whose value `expr` is (`a`, `&a`, `a.clone()`, `(a).to_string()`), if any.
    fn alias(expr: &syn::Expr) -> Option<String> {
        match unref(expr) {
            syn::Expr::Paren(inner) => alias(&inner.expr),
            syn::Expr::MethodCall(call)
                if call.args.is_empty()
                    && ["clone", "to_owned", "to_string", "as_str", "into"]
                        .iter()
                        .any(|method| call.method == method) =>
            {
                alias(&call.receiver)
            }
            other => ident(other),
        }
    }
    /// The one name `expr` is (`label`), if it is a plain name.
    fn ident(expr: &syn::Expr) -> Option<String> {
        match unref(expr) {
            syn::Expr::Path(path) => path.path.get_ident().map(ToString::to_string),
            _ => None,
        }
    }
    /// The names a pattern binds (`label`, `(label, key)`).
    fn bound(pattern: &syn::Pat) -> Vec<String> {
        struct Names(Vec<String>);
        impl<'ast> Visit<'ast> for Names {
            fn visit_pat_ident(&mut self, name: &'ast syn::PatIdent) {
                self.0.push(name.ident.to_string());
                syn::visit::visit_pat_ident(self, name);
            }
        }
        let mut names = Names(Vec::new());
        names.visit_pat(pattern);
        names.0
    }
    /// Whether `expr` joins values with the middle dot (`.join(" · ")`).
    fn dot_join(expr: &syn::Expr) -> bool {
        struct Join(bool);
        impl<'ast> Visit<'ast> for Join {
            fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
                if call.method == "join"
                    && let Some(syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(separator),
                        ..
                    })) = call.args.first()
                    && separator.value().contains('·')
                {
                    self.0 = true;
                }
                syn::visit::visit_expr_method_call(self, call);
            }
        }
        let mut join = Join(false);
        join.visit_expr(expr);
        join.0
    }
    /// The names a format string reads inline: `{values}`, `{values:>8}`.
    fn inline_names(words: &str) -> Vec<String> {
        words
            .split('{')
            .skip(1)
            .filter_map(|rest| rest.split('}').next())
            .map(|inside| inside.split(':').next().unwrap_or("").trim().to_owned())
            .filter(|name| {
                !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
            })
            .collect()
    }
    struct Formats<'a> {
        path: &'a str,
        function: String,
        last_line: usize,
        found: Vec<&'static str>,
        fact: Fact,
    }
    impl Formats<'_> {
        /// Visits one function's body with its own fact state, then counts its copies.
        fn function(&mut self, name: String, visit: impl FnOnce(&mut Self)) {
            let previous = std::mem::replace(&mut self.function, name);
            let outer = std::mem::take(&mut self.fact);
            visit(self);
            if !self.path.ends_with("src/design/fact.rs") {
                self.found
                    .extend((0..self.fact.copies).map(|_| "fact-owner"));
            }
            self.fact = outer;
            self.function = previous;
        }
        fn counts(&self, span: proc_macro2::Span) -> bool {
            span.start().line <= self.last_line
        }
    }
    impl<'ast> Visit<'ast> for Formats<'_> {
        fn visit_local(&mut self, local: &'ast syn::Local) {
            // What the value is, read before the binding ends what its names held: a join, a
            // bare format, or another name's value (`let b = a.clone();`).
            let init = local.init.as_ref().map(|init| &*init.expr);
            let source = init.and_then(alias);
            let dots = init.is_some_and(dot_join)
                || source
                    .as_ref()
                    .is_some_and(|source| self.fact.dot_names.contains(source));
            let site = if init.and_then(template).is_some_and(|words| bare(&words)) {
                self.fact.sites += 1;
                Some(self.fact.sites)
            } else {
                source.and_then(|source| self.fact.bare_names.get(&source).copied())
            };
            // A new binding ends what the name held before.
            for name in bound(&local.pat) {
                self.fact.dot_names.remove(&name);
                self.fact.bare_names.remove(&name);
            }
            // A typed binding (`let shown: String = …`) binds its inner name the same way.
            let pattern = match &local.pat {
                syn::Pat::Type(typed) => &*typed.pat,
                other => other,
            };
            if let syn::Pat::Ident(name) = pattern {
                let name = name.ident.to_string();
                if dots {
                    self.fact.dot_names.insert(name.clone());
                }
                if let Some(site) = site {
                    self.fact.bare_names.insert(name, site);
                }
            }
            syn::visit::visit_local(self, local);
        }
        fn visit_expr_for_loop(&mut self, looped: &'ast syn::ExprForLoop) {
            for name in bound(&looped.pat) {
                self.fact.dot_names.remove(&name);
                self.fact.bare_names.remove(&name);
            }
            syn::visit::visit_expr_for_loop(self, looped);
        }
        fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
            self.function(item.sig.ident.to_string(), |this| {
                syn::visit::visit_item_fn(this, item);
            });
        }
        fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
            self.function(item.sig.ident.to_string(), |this| {
                syn::visit::visit_impl_item_fn(this, item);
            });
        }
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(function) = &*call.func
                && self.counts(function.path.span())
            {
                let names: Vec<String> = function
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect();
                let last = names.last().map_or("", String::as_str);
                // A tile's label with no colon, given here or through a name.
                if TILES.contains(&last)
                    && let Some(label) = call.args.iter().nth(1)
                {
                    if template(unref(label)).is_some_and(|words| bare(&words)) {
                        self.fact.copies += 1;
                    } else if let Some(site) =
                        alias(label).and_then(|name| self.fact.bare_names.get(&name).copied())
                        && self.fact.counted.insert(site)
                    {
                        self.fact.copies += 1;
                    }
                }
                // A rolling tile by hand.
                let numeral = call.args.iter().any(|argument| {
                    matches!(argument, syn::Expr::Path(path)
                        if path.path.segments.last().is_some_and(|segment| segment.ident == "NumeralLarge"))
                });
                if names.ends_with(&["rolls".to_owned(), "link".to_owned()]) && numeral {
                    self.fact.copies += 1;
                }
            }
            syn::visit::visit_expr_call(self, call);
        }
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            // Macro tokens are not expressions in syn's default visitor. Parse expression
            // arguments here, so nested format calls and literal labels are checked too.
            if let Ok(args) = mac.parse_body_with(
                syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated,
            ) {
                // A fact format: `{…}: {…}` whose value is joined by the middle dot, given as an
                // argument or read inline through a name bound to such a join.
                if let Some(syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(words),
                    ..
                })) = args.first()
                    && self.counts(words.span())
                    && words.value().contains("}: {")
                {
                    let names = &self.fact.dot_names;
                    let inline = inline_names(&words.value())
                        .iter()
                        .any(|name| names.contains(name));
                    let given = args.iter().skip(1).any(|argument| {
                        dot_join(argument)
                            || alias(argument).is_some_and(|name| names.contains(&name))
                    });
                    if inline || given {
                        self.fact.copies += 1;
                    }
                }
                let mut nested = Formats {
                    path: self.path,
                    function: self.function.clone(),
                    last_line: self.last_line,
                    found: Vec::new(),
                    fact: Fact {
                        copies: 0,
                        ..self.fact.clone()
                    },
                };
                for argument in &args {
                    nested.visit_expr(argument);
                }
                self.found.extend(nested.found);
                self.fact.copies += nested.fact.copies;
                self.fact.counted = nested.fact.counted;
                self.fact.sites = nested.fact.sites;
            }
        }
        fn visit_path(&mut self, path: &'ast syn::Path) {
            if path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "CHOICES_ROLE")
                && path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident.span().start().line <= self.last_line)
                && !self.path.ends_with("src/design/popups.rs")
            {
                self.found.push("popup-marker-owner");
            }
            syn::visit::visit_path(self, path);
        }
        fn visit_lit_str(&mut self, literal: &'ast syn::LitStr) {
            if literal.span().start().line > self.last_line {
                return;
            }
            let words = literal.value();
            if words == ["Dropdown", "choices"].join(" ")
                && !self.path.ends_with("src/design/popups.rs")
            {
                self.found.push("popup-marker-owner");
            }

            let fraction = words.split_once('/').is_some_and(|(left, right)| {
                let left = left.trim_end();
                let right = right.trim_start();
                if !left.ends_with('}') || !right.starts_with('{') {
                    return false;
                }
                let current = left
                    .rsplit_once('{')
                    .map_or("", |(_, tail)| tail.trim_end_matches('}'));
                let maximum = right[1..].split('}').next().unwrap_or("");
                ["hp", "current_hp", "current"].contains(&current)
                    || ["max", "max_hp", "maximum"].contains(&maximum)
                    || (current.is_empty()
                        && maximum.is_empty()
                        && (words.contains("HP") || words == "{} / {}"))
            });
            if fraction {
                self.found.push("hp-fraction-owner");
            }
            if ["src/party.rs", "src/party_support/sheets.rs"]
                .iter()
                .any(|path| self.path.ends_with(path))
                && ["overview", "detail_intro", "background", "details"]
                    .contains(&self.function.as_str())
                && (["{label}: ", "{label} · ", "{}: ", "{} · {}"]
                    .iter()
                    .any(|prefix| words.starts_with(prefix))
                    || [
                        "Coins",
                        "Resistance",
                        "Immunity",
                        "Vulnerability",
                        "Darkvision",
                        "Feature",
                        "Feats",
                    ]
                    .iter()
                    .any(|label| {
                        words.starts_with(&format!("{label}: "))
                            || words.starts_with(&format!("{label} · "))
                    }))
            {
                self.found.push("sheet-label-owner");
            }
        }
    }
    let mut formats = Formats {
        path,
        function: String::new(),
        last_line,
        found: Vec::new(),
        fact: Fact::default(),
    };
    formats.visit_file(file);
    formats.found
}

/// GPUI's ways to put a focusable element in the tree (`gpui::elements::div`): a new handle, a
/// handle on an element, an element that makes its own handle (`focusable`, `tab_index`), and a
/// Tab stop on a handle or an element.
const FOCUS_MAKERS: [&str; 5] = [
    "focus_handle()",
    "track_focus(",
    ".focusable()",
    ".tab_index(",
    ".tab_stop(",
];

/// The focusable elements a page makes on one line of code (`page-focus`). A page draws only its
/// content into the shell's page area, the one element that holds the keyboard while no control
/// has it (`gui::SplatRoot::page_area`): a focusable element around a page's content would take
/// the keyboard at a press on blank page room, and the Notes panel would not know it. Each page
/// file's count is reviewed in the allowlist (a field's, a list's, a menu's or a tile's own place
/// of the keyboard); the kit's parts are outside `src/gui/pages/`.
fn page_focus(path: &str, line: &str) -> usize {
    if !path.starts_with("src/gui/pages/") {
        return 0;
    }
    let code = line.split("//").next().unwrap_or("");
    FOCUS_MAKERS
        .iter()
        .map(|maker| code.matches(maker).count())
        .sum()
}

/// A focus ring, or an element that makes its own focus, on one line of GPUI code outside the
/// one Tab-stop place (`ring-by-hand`): `kit::focus::tab_stop` tracks the handle, draws the ring
/// and brings the control into view when a key gives it the keyboard. A Tab stop made by hand
/// gets the ring at most, and the scroll column around it never shows it.
fn ring_by_hand(path: &str, line: &str) -> usize {
    if !path.starts_with("src/gui/") || path == "src/gui/kit/focus.rs" {
        return 0;
    }
    let code = line.split("//").next().unwrap_or("");
    [".focus_visible(", ".focusable()"]
        .iter()
        .map(|maker| code.matches(maker).count())
        .sum()
}

/// The Undo icon on one line of code outside the one Undo control (`undo-by-hand`): an Undo
/// button built by hand is not in any scope, so Ctrl+Z never presses it and its label never
/// shows (`gui::kit::undo_key`). Every Undo is a `kit::Undo`, or a kept result's line drawn by
/// `kit::messages`, which makes one.
fn undo_by_hand(path: &str, line: &str) -> usize {
    if !path.starts_with("src/gui/") || path == "src/gui/kit/undo_key.rs" {
        return 0;
    }
    let code = line.split("//").next().unwrap_or("");
    code.matches("icons::UNDO").count()
}

/// An underline drawn by hand on one line of code (`hand-link`): underlined words that a press
/// follows are a link, and a link is a `kit::Link` (`Link::object` for one to an object, which
/// has its card, `kit::link_card`), so no page draws a clickable name with no card, no focus
/// ring and no Tab stop. The link part is outside the rule; underlined words that are no link
/// (a run row's act, a status word) are in the allowlist.
fn hand_link(path: &str, line: &str) -> usize {
    if !path.starts_with("src/gui/") || path == "src/gui/kit/link.rs" {
        return 0;
    }
    let code = line.split("//").next().unwrap_or("");
    code.matches(".underline()").count()
}

/// A kit button made by hand in a Reader entry part (`reader-button`): Tab to a button in a
/// long stat block must scroll it into view, so each one is made with its keyboard
/// (`Keyboard::quiet` in `gui::pages::reader::entry`, the rule's one owner). The armed
/// action's buttons under a tile row are in the allowlist.
fn reader_button(path: &str, line: &str) -> usize {
    if !path.starts_with("src/gui/pages/reader/entry/")
        || path == "src/gui/pages/reader/entry/mod.rs"
    {
        return 0;
    }
    let code = line.split("//").next().unwrap_or("");
    code.matches("Button::").count()
}

/// A participant's plain name read on one line of the run's display code (`plain-name`):
/// the run shows a participant by `Participant::shown_name`, its name with its tag, so a
/// row matched to a miniature reads the same in the heading, the Log, the panel and the
/// reminders. The rule finds `p.name`, `participant.name`, `other.name` and
/// `participants[…].name`. Its counts are staged: each file's left uses (accessible names
/// that tests find a row's controls by, a hash, the arrivals' members) only shrink.
fn plain_name(path: &str, line: &str) -> usize {
    let run_display = (path.starts_with("src/gui/pages/run/") && !path.ends_with("captures.rs"))
        || path == "src/encounter_run/notice.rs"
        || path == "src/gui/pages/screen/tiles/run.rs";
    if !run_display {
        return 0;
    }
    let code = line.split("//").next().unwrap_or("");
    code.match_indices(".name")
        .filter(|(at, _)| {
            let after = code[at + ".name".len()..].chars().next();
            if after.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '(') {
                return false;
            }
            let before = &code[..*at];
            if before.ends_with(']') {
                return before.contains("participants[");
            }
            let word = before
                .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
                .unwrap_or("");
            matches!(word, "p" | "participant" | "other")
                && !before[..before.len() - word.len()].ends_with('.')
        })
        .count()
}

/// The selected fill written by hand on one line of code (`selected-fill`). A selected list row
/// takes its look from the kit (`kit::Row`, `kit::selected_look`: the fill and its mark), so no
/// page can draw the fill and leave the mark out. The kit's parts are outside the rule; a page's
/// fill that is not a row's selection (an open row with its chevron, a panel) is in the allowlist.
fn selected_fill(path: &str, line: &str) -> usize {
    if path.starts_with("src/gui/kit/") {
        return 0;
    }
    let code = line.split("//").next().unwrap_or("");
    ["c.selected)", "colors().selected)"]
        .iter()
        .map(|pattern| {
            code.match_indices(pattern)
                .filter(|(at, _)| !code[..*at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
                .count()
        })
        .sum()
}

/// The names of the design tokens' sizes (`pub const NAME: f32` in `src/design/tokens.rs`).
fn token_sizes(tokens: &str) -> Vec<&str> {
    tokens
        .lines()
        .filter_map(|line| {
            line.strip_prefix("pub const ")?
                .split_once(": f32 =")?
                .0
                .into()
        })
        .collect()
}

/// A size the GPUI theme writes as a number, or a token it reads by hand (`theme-copies-token`).
/// The tokens own every size: the theme reads them, each under its own name (`token_sizes!`,
/// `token_roles!`, `px(self.token().size())`), so a changed token cannot leave a GPUI copy behind.
/// A number in `px(..)` or as a match arm (a size table by role or by density) is a copy. A token
/// named by hand (`px(tokens::M)`, `tokens::Type::Small`) can be the wrong one (`L` reading `M`,
/// `Body` reading `Small`): only the macros name one. Only a `pub const` that the tokens do not
/// have (`MARK_WIDTH`) is a number in the theme; `px(0.0)` is no size.
fn theme_copies_token(path: &str, line: &str, tokens: &[&str]) -> usize {
    if path != "src/gui/theme.rs" {
        return 0;
    }
    let code = line.split("//").next().unwrap_or("");
    let by_hand = ["px(tokens::", "tokens::Type::", "tokens::Density::"]
        .iter()
        .flat_map(|read| code.match_indices(read).map(move |(at, _)| at + read.len()))
        .filter(|&after| code[after..].starts_with(|c: char| c.is_ascii_uppercase()))
        .count();
    let theme_only = code
        .strip_prefix("pub const ")
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(name, _)| !tokens.contains(&name));
    if theme_only {
        return by_hand;
    }
    let sizes = code
        .match_indices("px(")
        .filter(|(at, _)| {
            let inside = &code[at + 3..];
            followed_by_number(inside) && !inside.starts_with("0.0)")
        })
        .count();
    let arms = code
        .match_indices("=>")
        .filter(|(at, _)| followed_by_number(&code[at + 2..]))
        .count();
    sizes + arms + by_hand
}

/// The design system owns raw drawing values.
fn design_or_capture(path: &str) -> bool {
    path.starts_with("src/design/")
}

/// Suppressions of the Clippy bans in `clippy.toml`, read by `syn`, on lines up to `last_line`.
/// The bans are owner rules (an Undo or a late revision by owner, UI words outside their part),
/// so a suppression is a reviewed call and its count only shrinks.
///
/// - `ban-allow`: an `allow` or `expect` of `clippy::disallowed_methods` on one function or on
///   something inside one. The allowlist counts each file's.
/// - `ban-allow-wide`: one on a file, a module, an `impl` or a trait, or one of `clippy::all`
///   or `warnings` anywhere. It frees calls that no one reviewed, so none is allowed.
///
/// The scan does not read an attribute that a macro makes.
fn allow_rules(file: &syn::File, last_line: usize) -> Vec<&'static str> {
    use syn::spanned::Spanned;
    use syn::visit::Visit;

    #[derive(PartialEq)]
    enum Frees {
        Bans,
        All,
    }

    fn idents(tokens: proc_macro2::TokenStream, names: &mut Vec<String>) {
        for token in tokens {
            match token {
                proc_macro2::TokenTree::Ident(name) => names.push(name.to_string()),
                proc_macro2::TokenTree::Group(group) => idents(group.stream(), names),
                proc_macro2::TokenTree::Punct(_) | proc_macro2::TokenTree::Literal(_) => {}
            }
        }
    }

    fn frees(attribute: &syn::Attribute) -> Option<Frees> {
        let path = attribute.path();
        let conditional = path.is_ident("cfg_attr");
        if !(conditional || path.is_ident("allow") || path.is_ident("expect")) {
            return None;
        }
        let syn::Meta::List(list) = &attribute.meta else {
            return None;
        };
        let mut names = Vec::new();
        idents(list.tokens.clone(), &mut names);
        if conditional && !names.iter().any(|name| name == "allow" || name == "expect") {
            return None;
        }
        if names.iter().any(|name| name == "warnings")
            || names
                .windows(2)
                .any(|pair| pair[0] == "clippy" && pair[1] == "all")
        {
            Some(Frees::All)
        } else if names.iter().any(|name| name == "disallowed_methods") {
            Some(Frees::Bans)
        } else {
            None
        }
    }

    struct Allows {
        last_line: usize,
        bans: usize,
        wide: usize,
    }
    impl Allows {
        fn counts(&self, attribute: &syn::Attribute) -> bool {
            attribute.span().start().line <= self.last_line
        }

        /// A file, a module, an `impl` or a trait: its suppression of the bans is wide.
        fn scope(&mut self, attributes: &[syn::Attribute]) {
            for attribute in attributes {
                if self.counts(attribute) && frees(attribute) == Some(Frees::Bans) {
                    self.bans -= 1;
                    self.wide += 1;
                }
            }
        }
    }
    impl<'ast> Visit<'ast> for Allows {
        fn visit_attribute(&mut self, attribute: &'ast syn::Attribute) {
            if !self.counts(attribute) {
                return;
            }
            match frees(attribute) {
                Some(Frees::Bans) => self.bans += 1,
                Some(Frees::All) => self.wide += 1,
                None => {}
            }
        }

        // Each scope's attributes are visited first (`visit_attribute` counts them as `bans`),
        // then moved to `wide`.
        fn visit_file(&mut self, file: &'ast syn::File) {
            syn::visit::visit_file(self, file);
            self.scope(&file.attrs);
        }

        fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
            syn::visit::visit_item_mod(self, item);
            self.scope(&item.attrs);
        }

        fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
            syn::visit::visit_item_impl(self, item);
            self.scope(&item.attrs);
        }

        fn visit_item_trait(&mut self, item: &'ast syn::ItemTrait) {
            syn::visit::visit_item_trait(self, item);
            self.scope(&item.attrs);
        }
    }

    let mut allows = Allows {
        last_line,
        bans: 0,
        wide: 0,
    };
    allows.visit_file(file);
    let mut found = vec!["ban-allow"; allows.bans];
    found.extend(vec!["ban-allow-wide"; allows.wide]);
    found
}

/// Raw file writes in shipped code, by their spelling, read by `syn` on lines up to `last_line`
/// (`raw-write`): a write, rename, link or removal of a file, and an import that would hide one
/// under a short name. Splat writes a campaign file only through `splat_campaign::file_batch`
/// (`AGENTS.md`, Data integrity), so only its files and the writers outside every campaign folder
/// have an allowance. The rule does not look at an `allow` of the Clippy bans: a raw write under
/// a function's `allow` for another ban counts here all the same.
/// A system error turned straight into words (`raw-io-error`), so the DM would read `Permission
/// denied (os error 13)`: a `map_err` on a file, folder, temporary-file or process call whose
/// closure formats the error (`|e| e.to_string()`, `|e| format!("… {e}")`), or a `match` on such
/// a call whose `Err(e)` arm formats it. Its words come from `splat_content::file_fault`
/// (`on_read`, `on_write`, `on_make_folder`, `FileFault`, `Failed`, `program_fault`, `cause`).
/// The lint reads the syntax only: an error that left its call (a returned `io::Error` formatted
/// by a caller) is not found.
fn raw_io_error_rules(file: &syn::File, last_line: usize) -> Vec<&'static str> {
    use quote::ToTokens;
    use syn::spanned::Spanned;
    use syn::visit::Visit;

    /// Methods of a file, a folder or a child process whose error is a system error.
    const METHODS: [&str; 21] = [
        "read_dir",
        "metadata",
        "canonicalize",
        "spawn",
        "wait",
        "try_wait",
        "reopen",
        "try_clone",
        "symlink_metadata",
        "open",
        "seek",
        "read_exact",
        "read_to_end",
        "read_to_string",
        "write_all",
        "sync_all",
        "sync_data",
        "flush",
        "file_type",
        "tempfile_in",
        "try_exists",
    ];
    /// Whether the chain under a `map_err` holds a file or process call.
    fn system_call(expr: &syn::Expr) -> bool {
        match expr {
            syn::Expr::Call(call) => {
                let named = matches!(&*call.func, syn::Expr::Path(path) if {
                    let names: Vec<String> =
                        path.path.segments.iter().map(|s| s.ident.to_string()).collect();
                    let before = names.len().checked_sub(2).map(|at| names[at].as_str());
                    before == Some("fs")
                        || before == Some("File")
                        || names.iter().any(|n| n == "tempfile" || n == "NamedTempFile")
                });
                named || call.args.iter().any(system_call)
            }
            syn::Expr::MethodCall(call) => {
                METHODS.contains(&call.method.to_string().as_str()) || system_call(&call.receiver)
            }
            syn::Expr::Try(inner) => system_call(&inner.expr),
            syn::Expr::Paren(inner) => system_call(&inner.expr),
            syn::Expr::Reference(inner) => system_call(&inner.expr),
            _ => false,
        }
    }
    /// Whether the `map_err` argument writes the error itself into words.
    fn formats_error(argument: &syn::Expr) -> bool {
        match argument {
            syn::Expr::Path(path) => path
                .path
                .segments
                .last()
                .is_some_and(|last| last.ident == "to_string"),
            syn::Expr::Closure(closure) => {
                let Some(syn::Pat::Ident(name)) = closure.inputs.first() else {
                    return false;
                };
                formats(&closure.body, &name.ident.to_string())
            }
            _ => false,
        }
    }
    /// Whether `body` writes the value named `name` into words.
    fn formats(body: &syn::Expr, name: &str) -> bool {
        let body = body.to_token_stream().to_string();
        body.contains(&format!("{name} . to_string ()"))
            || body.contains(&format!("{{{name}}}"))
            || body.contains(&format!("{{{name}:"))
            || body.contains(&format!(", {name})"))
            || body.contains(&format!(", {name} )"))
    }
    /// The name an `Err(name)` arm binds.
    fn err_binding(pattern: &syn::Pat) -> Option<String> {
        let syn::Pat::TupleStruct(pattern) = pattern else {
            return None;
        };
        if !pattern.path.is_ident("Err") {
            return None;
        }
        match pattern.elems.first() {
            Some(syn::Pat::Ident(name)) => Some(name.ident.to_string()),
            _ => None,
        }
    }
    struct Raw {
        last_line: usize,
        found: usize,
    }
    impl<'ast> Visit<'ast> for Raw {
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            if call.method == "map_err"
                && call.span().start().line <= self.last_line
                && call.args.first().is_some_and(formats_error)
                && system_call(&call.receiver)
            {
                self.found += 1;
            }
            syn::visit::visit_expr_method_call(self, call);
        }
        fn visit_expr_match(&mut self, matched: &'ast syn::ExprMatch) {
            if matched.span().start().line <= self.last_line && system_call(&matched.expr) {
                self.found += matched
                    .arms
                    .iter()
                    .filter(|arm| {
                        err_binding(&arm.pat).is_some_and(|name| formats(&arm.body, &name))
                    })
                    .count();
            }
            syn::visit::visit_expr_match(self, matched);
        }
    }
    let mut raw = Raw {
        last_line,
        found: 0,
    };
    raw.visit_file(file);
    vec!["raw-io-error"; raw.found]
}

fn raw_write_rules(file: &syn::File, last_line: usize) -> Vec<&'static str> {
    use syn::spanned::Spanned;
    use syn::visit::Visit;

    /// `std::fs`'s calls that change a file.
    const FS: [&str; 6] = [
        "write",
        "rename",
        "remove_file",
        "remove_dir_all",
        "copy",
        "hard_link",
    ];
    /// The system calls (`libc`, `rustix`, `nix`) that change a file or open one to write.
    const SYSTEM: [&str; 17] = [
        "rename",
        "renameat",
        "renameat2",
        "renameat_with",
        "unlink",
        "unlinkat",
        "link",
        "linkat",
        "symlink",
        "symlinkat",
        "open",
        "openat",
        "creat",
        "truncate",
        "ftruncate",
        "remove",
        "copy_file_range",
    ];
    /// Names that mean a raw write wherever they stand, as a call of one word.
    const ALONE: [&str; 9] = [
        "renameat",
        "renameat2",
        "renameat_with",
        "unlinkat",
        "linkat",
        "symlinkat",
        "hard_link",
        "remove_file",
        "remove_dir_all",
    ];
    fn raw_path(names: &[String]) -> bool {
        let has = |name: &str| names.iter().any(|n| n == name);
        let last = names.last().map_or("", String::as_str);
        let before = names.len().checked_sub(2).map(|at| names[at].as_str());
        (before == Some("fs") && FS.contains(&last))
            || (before == Some("File") && matches!(last, "create" | "create_new"))
            || (before == Some("OpenOptions") && last == "new")
            || ((has("libc") || has("rustix") || has("nix")) && SYSTEM.contains(&last))
            || (names.len() == 1 && ALONE.contains(&last))
    }
    fn uses(tree: &syn::UseTree, path: &mut Vec<String>, found: &mut usize) {
        match tree {
            syn::UseTree::Path(step) => {
                path.push(step.ident.to_string());
                uses(&step.tree, path, found);
                path.pop();
            }
            syn::UseTree::Name(name) => {
                path.push(name.ident.to_string());
                *found += usize::from(raw_path(path) || name.ident == "OpenOptions");
                path.pop();
            }
            syn::UseTree::Rename(rename) => {
                path.push(rename.ident.to_string());
                *found += usize::from(raw_path(path) || rename.ident == "OpenOptions");
                path.pop();
            }
            syn::UseTree::Glob(_) => {
                let last = path.last().map_or("", String::as_str);
                *found +=
                    usize::from(last == "fs" || path.iter().any(|n| n == "libc" || n == "nix"));
            }
            syn::UseTree::Group(group) => {
                for tree in &group.items {
                    uses(tree, path, found);
                }
            }
        }
    }
    struct Raw {
        last_line: usize,
        found: usize,
    }
    impl Raw {
        fn counts(&self, span: proc_macro2::Span) -> bool {
            span.start().line <= self.last_line
        }
    }
    impl<'ast> Visit<'ast> for Raw {
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(called) = &*call.func {
                let names: Vec<String> = called
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect();
                if self.counts(call.span()) && raw_path(&names) {
                    self.found += 1;
                }
            }
            syn::visit::visit_expr_call(self, call);
        }
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            let own =
                matches!(&*call.receiver, syn::Expr::Path(path) if path.path.is_ident("self"));
            let method = call.method.to_string();
            let raw = match method.as_str() {
                // `tempfile`'s rename into place; a type's own `persist` is called on `self`.
                "persist" | "persist_noclobber" => !own,
                "set_len" => true,
                _ => false,
            };
            if raw && self.counts(call.span()) {
                self.found += 1;
            }
            syn::visit::visit_expr_method_call(self, call);
        }
        fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
            if self.counts(item.span()) {
                uses(&item.tree, &mut Vec::new(), &mut self.found);
            }
        }
    }
    let mut raw = Raw {
        last_line,
        found: 0,
    };
    raw.visit_file(file);
    vec!["raw-write"; raw.found]
}

/// A page's list row built by hand (`list-row-by-hand`): a kit `Row::new(…)`,
/// `two_line_row(…)` or a call to a function of the same file that returns a `Row` (a row
/// helper), that a press acts on (`.on_click`) and that is not a key list's row (`.listed(…)`).
/// Such a row is a Tab stop of its own, so its list has no arrows, no row command keys and no
/// row menu. A page list is a `kit::Keys` list, whose rows are `listed` with the mark only it
/// gives (`Keys::listed`). The ways around it count too: the mark made by hand
/// (`Listed::by_hand`), and a page's own column of rows (`uniform_column`, `measured_column`,
/// `uniform_list`, `list`) in place of the key list's.
fn list_row_rules(key: &str, file: &syn::File, last_line: usize) -> Vec<&'static str> {
    use syn::spanned::Spanned as _;
    use syn::visit::Visit;
    if !key.starts_with("src/gui/pages/") {
        return Vec::new();
    }
    struct Rows {
        last_line: usize,
        found: usize,
        /// The file's functions that return a kit `Row`: a call to one makes a row.
        helpers: Vec<String>,
    }
    /// True when `ty` is a kit `Row` (`Row`, `kit::Row`).
    fn row_type(ty: &syn::ReturnType) -> bool {
        let syn::ReturnType::Type(_, ty) = ty else {
            return false;
        };
        let syn::Type::Path(path) = &**ty else {
            return false;
        };
        path.path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "Row")
    }
    fn kit_row(root: &syn::Expr, helpers: &[String]) -> bool {
        let syn::Expr::Call(call) = root else {
            return false;
        };
        let syn::Expr::Path(called) = &*call.func else {
            return false;
        };
        let names: Vec<String> = called
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        matches!(names.as_slice(), [.., row, new] if row == "Row" && new == "new")
            || names
                .last()
                .is_some_and(|name| name == "two_line_row" || helpers.contains(name))
    }
    impl<'ast> Visit<'ast> for Rows {
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            // The whole chain at once: its methods, then what is under it.
            let mut methods = Vec::new();
            let mut args = Vec::new();
            let mut at = call;
            let root = loop {
                methods.push(at.method.to_string());
                args.extend(at.args.iter());
                match &*at.receiver {
                    syn::Expr::MethodCall(inner) => at = inner,
                    other => break other,
                }
            };
            if kit_row(root, &self.helpers)
                && methods.iter().any(|method| method == "on_click")
                && !methods.iter().any(|method| method == "listed")
                && call.span().start().line <= self.last_line
            {
                self.found += 1;
            }
            self.visit_expr(root);
            for arg in args {
                self.visit_expr(arg);
            }
        }

        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            if let syn::Expr::Path(called) = &*call.func {
                let names: Vec<String> = called
                    .path
                    .segments
                    .iter()
                    .map(|segment| segment.ident.to_string())
                    .collect();
                let around = match names.as_slice() {
                    [.., listed, by_hand] => {
                        listed == "Listed" && by_hand == "by_hand"
                            || matches!(
                                by_hand.as_str(),
                                "uniform_column" | "measured_column" | "uniform_list"
                            )
                            || listed == "gpui" && by_hand == "list"
                    }
                    [only] => matches!(
                        only.as_str(),
                        "uniform_column" | "measured_column" | "uniform_list"
                    ),
                    [] => false,
                };
                if around && call.span().start().line <= self.last_line {
                    self.found += 1;
                }
            }
            syn::visit::visit_expr_call(self, call);
        }
    }
    let helpers = file
        .items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Fn(function) if row_type(&function.sig.output) => {
                Some(function.sig.ident.to_string())
            }
            _ => None,
        })
        .collect();
    let mut rows = Rows {
        last_line,
        found: 0,
        helpers,
    };
    rows.visit_file(file);
    vec!["list-row-by-hand"; rows.found]
}

/// An old entry point of the kept-results store (`old-undo-path`): a call of `undo_by`,
/// `undo_with_ticket`, `undo_or_refuse(_kept)`, `record_held`, `sweep_files`, `sweep_slot`,
/// `sweep_marked` or the store's `undo_in` (a scope, a ticket and a run; the menu's takes a
/// scope), and an `impl FileResult`. An act with Undo goes through `design::results::undo`: one
/// `stands` for the reload and the press, and one press. Each count goes when its last caller
/// moves.
fn old_undo_rules(file: &syn::File, last_line: usize) -> Vec<&'static str> {
    use syn::spanned::Spanned as _;
    use syn::visit::Visit;
    const OLD: [&str; 8] = [
        "undo_by",
        "undo_with_ticket",
        "undo_or_refuse",
        "undo_or_refuse_kept",
        "record_held",
        "sweep_files",
        "sweep_slot",
        "sweep_marked",
    ];
    fn old(name: &syn::Ident, args: usize) -> bool {
        OLD.iter().any(|old| name == old) || (name == "undo_in" && args == 3)
    }
    struct Old {
        last_line: usize,
        found: usize,
    }
    impl Old {
        fn count(&mut self, found: bool, span: proc_macro2::Span) {
            self.found += usize::from(found && span.start().line <= self.last_line);
        }
    }
    impl<'ast> Visit<'ast> for Old {
        fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
            self.count(old(&call.method, call.args.len()), call.span());
            syn::visit::visit_expr_method_call(self, call);
        }
        fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
            // `Results::undo_by(&mut store, …)`: the store is the first argument.
            if let syn::Expr::Path(called) = &*call.func
                && let Some(last) = called.path.segments.last()
            {
                let args = call.args.len().saturating_sub(1);
                self.count(
                    called.path.segments.len() > 1 && old(&last.ident, args),
                    call.span(),
                );
            }
            syn::visit::visit_expr_call(self, call);
        }
        fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
            let file_result = item.trait_.as_ref().is_some_and(|(_, path, _)| {
                path.segments
                    .last()
                    .is_some_and(|segment| segment.ident == "FileResult")
            });
            self.count(file_result, item.span());
            syn::visit::visit_item_impl(self, item);
        }
        /// A macro's arguments are tokens (`matches!(kept.undo_by(t, run), Ok(_))`): a call is
        /// `.name(…)` or `::name(…)`, with an argument for each comma at its top.
        fn visit_macro(&mut self, mac: &'ast syn::Macro) {
            fn calls(tokens: proc_macro2::TokenStream, rule: &mut Old) {
                use proc_macro2::TokenTree as Tree;
                let tokens: Vec<Tree> = tokens.into_iter().collect();
                for (at, token) in tokens.iter().enumerate() {
                    if let Tree::Group(group) = token {
                        calls(group.stream(), rule);
                    }
                    let before = at.checked_sub(1).map(|at| &tokens[at]);
                    let (Tree::Ident(name), Some(Tree::Punct(before)), Some(Tree::Group(args))) =
                        (token, before, tokens.get(at + 1))
                    else {
                        continue;
                    };
                    let comma =
                        |token: &Tree| matches!(token, Tree::Punct(p) if p.as_char() == ',');
                    let args = args.stream().into_iter().filter(comma).count() + 1;
                    let path = before.as_char() == ':';
                    let call = path || before.as_char() == '.';
                    rule.count(call && old(name, args - usize::from(path)), name.span());
                }
            }
            calls(mac.tokens.clone(), self);
        }
    }
    let mut old = Old {
        last_line,
        found: 0,
    };
    old.visit_file(file);
    vec!["old-undo-path"; old.found]
}

/// A tile takes its prose from TileProse or the pinned readers. Reject the general
/// constructors even when a tile imports one under another name.
fn tile_prose_rules(key: &str, file: &syn::File) -> Vec<&'static str> {
    use proc_macro2::{TokenStream, TokenTree};
    use quote::ToTokens;
    if !key.starts_with("src/gui/pages/screen/") {
        return Vec::new();
    }
    // Walk groups too. A constructor in vec![…] is opaque to a syntax visitor.
    fn count(tokens: TokenStream) -> usize {
        let mut tokens = tokens.into_iter().peekable();
        let mut found = 0;
        let mut owner = String::new();
        while let Some(token) = tokens.next() {
            match token {
                TokenTree::Group(group) => found += count(group.stream()),
                TokenTree::Ident(ident) => {
                    let name = ident.to_string();
                    let banned = match name.as_str() {
                        "Markdown" | "NoteEditor" | "NoteSections" | "EntryView"
                        | "SectionLook" | "source_prose" | "ruled_heading" | "section_heading"
                        | "Prose" | "ProseCompact" | "ProseStrong" | "ProseItalic" => true,
                        // Keep the two owners visible so a renamed import cannot hide Section.
                        "Section" | "as" => matches!(owner.as_str(), "Type" | "Heading"),
                        // kit::markdown(...) also constructs a document. Keep access to
                        // the module’s helpers, such as markdown::link_index_of.
                        "markdown" => {
                            !matches!(tokens.peek(), Some(TokenTree::Punct(p)) if p.as_char() == ':')
                        }
                        _ => false,
                    };
                    found += usize::from(banned);
                    owner = name;
                    continue;
                }
                TokenTree::Punct(p) if p.as_char() == ':' => continue,
                _ => {}
            }
            owner.clear();
        }
        found
    }
    vec!["tile-prose"; count(file.to_token_stream())]
}

fn scan(key: &str, text: &str, counts: &mut BTreeMap<String, usize>) {
    // A file of unit tests, such as `formats_tests.rs`, does not ship either.
    if key.ends_with("tests.rs") {
        return;
    }
    // Unit tests may name colours and sizes. They do not ship.
    // `mod tests;` near the top names a file of its own, so only an inline module ends it.
    let code = text.split("#[cfg(test)]\nmod tests {").next().unwrap_or("");
    let last_line = code.lines().count();
    let file =
        syn::parse_file(text).unwrap_or_else(|error| panic!("{key} does not parse: {error}"));
    let mut count = |rule, amount| {
        if amount > 0 {
            *counts.entry(format!("{key} {rule}")).or_default() += amount;
        }
    };
    // Design code owns raw drawing values. The popup marker belongs to its own part.
    if design_or_capture(key) {
        let markers = format_rules(key, &file, last_line)
            .into_iter()
            .filter(|rule| *rule == "popup-marker-owner")
            .count();
        count("popup-marker-owner", markers);
        return;
    }
    count(
        "adopt-another-readers-drafts",
        code.matches("use_texts_of").count(),
    );
    if matches!(key, "src/lib.rs" | "src/world.rs" | "src/world/texts.rs") {
        let compact: String = code.split_whitespace().collect();
        if matches!(key, "src/lib.rs" | "src/world.rs") {
            count("compare-world-stores", compact.matches(".same(").count());
        }
        if key == "src/world/texts.rs" {
            count("number-world-stores", compact.matches("number:u64").count());
            count("compare-world-stores", compact.matches("fnsame(").count());
        }
    }
    let theme = key == "src/gui/theme.rs";
    if theme {
        let tokens = fs::read_to_string(crate::workspace().join("src/design/tokens.rs"))
            .expect("read the tokens");
        let tokens = token_sizes(&tokens);
        count(
            "theme-copies-token",
            code.lines()
                .map(|line| theme_copies_token(key, line, &tokens))
                .sum(),
        );
    }
    let owner = font_owner(key, code);
    for (at, line) in code.lines().enumerate() {
        if !theme {
            for rule in violations(line) {
                count(rule, 1);
            }
            count("selected-fill", selected_fill(key, line));
        }
        count(
            "font-without-fallbacks",
            usize::from(!owner.contains(&at) && font_by_hand(line)),
        );
        count("page-focus", page_focus(key, line));
        count("ring-by-hand", ring_by_hand(key, line));
        count("plain-name", plain_name(key, line));
        count("reader-button", reader_button(key, line));
        count("hand-link", hand_link(key, line));
        count("undo-by-hand", undo_by_hand(key, line));
    }
    let rules = [
        tile_prose_rules(key, &file),
        message_rules(key, text, &file, last_line),
        format_rules(key, &file, last_line),
        list_row_rules(key, &file, last_line),
        kit::rules(key, &file, last_line),
        allow_rules(&file, last_line),
        raw_write_rules(&file, last_line),
        raw_io_error_rules(&file, last_line),
        old_undo_rules(&file, last_line),
        super::layout::bans::syntax_rules(&file),
    ];
    for rule in rules.into_iter().flatten() {
        count(rule, 1);
    }
}

#[test]
fn raw_colours_and_sizes_stay_inside_the_design_system() {
    let mut counts = BTreeMap::new();
    // The logic crates write many UI words too, such as a note's warnings.
    crate::rust_sources(
        &[
            "src",
            "crates/campaign/src",
            "crates/character/src",
            "crates/content/src",
            "crates/execution/src",
        ],
        |key, text| scan(key, text, &mut counts),
    );
    let allowed: BTreeMap<String, usize> = ALLOWLIST
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map(|line| {
            let (key, count) = line.rsplit_once(' ').expect("`path rule count`");
            (key.to_owned(), count.parse().expect("a count"))
        })
        .collect();
    let mut problems = Vec::new();
    for (key, count) in &counts {
        let limit = allowed.get(key).copied().unwrap_or(0);
        if *count > limit {
            let fix = match key.rsplit_once(' ').map_or("", |(_, rule)| rule) {
                "page-widget" => "Build page controls from gui::kit and put new widgets in the kit",
                "more-menu" => {
                    "Use MenuButton::more or IconButton::more for a row and IconButton::overflow for a named group"
                }
                "page-header" => {
                    "Use kit::page_header or kit::title::page_header_for for the title, actions and rule"
                }
                "empty-state" => "Use kit::empty_state or kit::empty::beside_form for an open form",
                "copy-feedback" => {
                    "Use Button::copied to keep the action name and reserve both label widths"
                }
                "button-row" => {
                    "Use kit::button::line or kit::button::form_actions so wrapped actions align and keep their spacing"
                }
                "straight-apostrophe" => "Use ’ in UI words",
                "tile-prose" => "Use kit::TileProse or the pinned reader for DM screen prose",
                "reason-end-mark" => "End a blocked reason with `.`, `?` or `!`",
                "hand-create-reasons" => "Declare a form's reasons with `create_reasons!`",
                "hand-view-state" => {
                    "Declare a tile kind's kept state with `view_state!`. A new type a kind may keep is a decision: raise the file's count with the reason in the PR"
                }
                "banned-alias" => {
                    "Name a banned owner or function as clippy.toml names it: an alias (`use … as …`, `type … =`) hides it from review"
                }
                "phrase-owner" => {
                    "Call the phrase's owner: `XP {` in src/difficulty.rs, `· line {` in `fault_words`, `N of M chosen` in `chosen_count`, a close icon's `Dismiss this …` in `MessageChoice::Dismiss`, a save state's `Saved` in `SaveWord::words`"
                }
                "fact-owner" => {
                    "Make a sheet's fact with `design::fact::line` and a tile label that holds its number with `fact::tile_label` (M5)"
                }
                "arrow-label" => "Give the control its word: a back control says where it goes",
                "dropdown-from-data" => {
                    "A list that grows with the campaign is a `kit::Picker` with a source that reads an index. A list from data that stays small is a decision: raise the file's count with the reason in the PR"
                }
                "page-focus" => {
                    "A page draws only its content: the shell's page area holds the keyboard while no control has it, and a page's keys go in `pages::keys`. A field, a list or a menu takes its focus from its kit part. A new focus place inside a page is a decision: raise the file's count with the reason in the PR"
                }
                "ring-by-hand" => {
                    "Make a Tab stop with `kit::focus::tab_stop` (or `focus::stop` where no window is at hand): it draws the ring and brings the control into view when a key gives it the keyboard"
                }
                "hand-link" => {
                    "Draw underlined words a press follows with `kit::Link` (`Link::object` for a link to an object: it has its card). Underlined words that are no link are a decision: raise the file's count with the reason in the PR"
                }
                "undo-by-hand" => {
                    "Draw an Undo with `kit::Undo` in its scope (`kit::UndoScope`), or a kept result with `kit::messages`: an Undo built by hand gets no Ctrl+Z and no label"
                }
                "ban-allow" => {
                    "Call the part that clippy.toml names in the ban's reason. A new suppression of a ban is a decision: raise the file's count with the reason in the PR"
                }
                "raw-write" => {
                    "Write, move or remove a campaign file through `splat_campaign::file_batch` with the bytes Splat read, or a file that holds no words of a person through `file_batch::owned`. Only the files of `file_batch` and the writers outside every campaign folder have an allowance"
                }
                "old-undo-path" => {
                    "Give the act an Undo through `design::results::undo` (an `Act` with one `stands`, `undo::press`): the old store entry points go when their last caller moves"
                }
                "raw-io-error" => {
                    "Say a file or program fault through `splat_content::file_fault` (`on_read`, `on_write`, `on_make_folder`, `FileFault`, `program_fault`, `cause`): the system's own words show `os error` numbers"
                }
                "ban-allow-wide" => {
                    "Put the suppression on the one function that calls the banned path: on a file, a module, an `impl` or a trait, or as `clippy::all` or `warnings`, it frees calls that no one reviewed"
                }
                "list-row-by-hand" => {
                    "Make a page list with `kit::Keys` (`list`, `fill` or `measured`) and its rows `Row::listed(keys.listed())`: the kit gives it the arrows, Enter, the row command keys and the row menu"
                }
                "theme-copies-token" => {
                    "Read the size from `design::tokens` through `token_sizes!` or `token_roles!` (`px(self.token().size())`): a number in the theme is a second copy that a changed token leaves behind, and a token named by hand can be another one's"
                }
                "font-without-fallbacks" => {
                    "Make the font with `theme::font` or `Type::font`: it has the fallbacks, Source Serif 4 then Phosphor"
                }
                "adopt-another-readers-drafts" | "number-world-stores" | "compare-world-stores" => {
                    "Bind hosts to the window’s WorldNotes at construction"
                }
                _ => "Use design tokens",
            };
            problems.push(format!("{key}: {count} found, {limit} allowed. {fix}."));
        }
    }
    for (key, limit) in &allowed {
        let count = counts.get(key).copied().unwrap_or(0);
        if count < *limit {
            problems.push(format!(
                "{key}: only {count} remain. Lower the allowlist to {count}."
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn syntax(code: &str) -> syn::File {
    syn::parse_file(code).expect("lint fixture parses")
}

#[test]
fn tile_prose_has_one_owner() {
    let rules = |code: &str| tile_prose_rules("src/gui/pages/screen/tiles/test.rs", &syntax(code));
    for code in [
        "fn f() { vec![kit::Markdown::new(id, words)]; }",
        "use kit::NoteEditor as Editor;",
        "use kit::markdown as read;",
        "fn f() { entry::EntryView::of_item(id, index, at, links); }",
        "fn f() { kit::markdown(id, text); }",
        "fn f() { kit::text(Type::ProseCompact, c, words); }",
        "fn f() { kit::heading(Heading::Section(title), first); }",
        "use kit::Heading as H; fn f() { kit::heading(H::Section(title), first); }",
    ] {
        assert!(!rules(code).is_empty(), "unprotected tile prose: {code}");
    }
    assert!(
        rules("fn f() { kit::TileProse::new(id, words); kit::markdown::link_index_of(cx); }")
            .is_empty()
    );
}

#[test]
fn the_message_rules_find_what_they_should() {
    let rules =
        |path: &str, code: &str| message_rules(path, code, &syntax(code), code.lines().count());
    let reason = |code: &str| rules("src/a.rs", &format!("fn f() {{\n{code}\n}}"));
    assert_eq!(
        reason("Action::quiet(\"Save\").blocked(Some(\"Stop recording first\"));"),
        ["reason-end-mark"]
    );
    assert!(reason("Action::quiet(\"Save\").blocked(Some(\"Stop recording first.\"));").is_empty());
    assert_eq!(reason("x.blocked_if(busy, \"Wait\");"), ["reason-end-mark"]);
    // A reason on the line after the call, and a call through a qualified path.
    assert_eq!(
        reason("x.blocked_if(\n    name == \"\",\n    \"Name it first\",\n);"),
        ["reason-end-mark"]
    );
    assert!(reason("x.blocked_if(\n    name == \"\",\n    \"Name it first.\",\n);").is_empty());
    assert_eq!(
        reason("crate::design::blocked_reason(ui, Some(\"Wait\"));"),
        ["reason-end-mark"]
    );
    assert_eq!(
        rules("src/a.rs", "const A: &str = \"XP {xp}\";"),
        ["phrase-owner"]
    );
    assert!(rules("src/difficulty.rs", "const A: &str = \"XP {xp}\";").is_empty());
    // N6: a close icon named by hand, outside `MessageChoice::Dismiss`.
    assert_eq!(
        rules(
            "src/a.rs",
            "fn f() { IconButton::new(\"close\", icons::CLOSE, \"Dismiss this message\"); }"
        ),
        ["phrase-owner"]
    );
    assert!(rules("src/a.rs", "const A: &str = \"Dismiss\";").is_empty());
    // A save state's word outside `SaveWord`; the same word in a longer sentence passes.
    for word in [
        "Saved",
        "Saving…",
        "Unsaved",
        "Not saved",
        "Changed on disk",
        "Notes saved",
    ] {
        assert_eq!(
            rules("src/a.rs", &format!("const A: &str = \"{word}\";")),
            ["phrase-owner"],
            "{word}"
        );
        assert!(
            rules(
                "src/design/save_row.rs",
                &format!("const A: &str = \"{word}\";")
            )
            .is_empty()
        );
    }
    assert!(
        rules(
            "src/a.rs",
            "const A: &str = \"Saved when this run began.\";"
        )
        .is_empty()
    );
    assert_eq!(
        rules(
            "src/a.rs",
            "const A: &str = \"{name} · line {n}: {cause}\";"
        ),
        ["phrase-owner"]
    );
    assert_eq!(
        rules("src/a.rs", "const A: &str = \"{a} of {b} chosen\";"),
        ["phrase-owner"]
    );
    // K4b: a control whose label is only an arrow; a word with an arrow, or an icon, passes.
    for label in ["←", " ← ", "‹", super::icons::phosphor::ARROW_LEFT] {
        assert_eq!(
            rules(
                "src/a.rs",
                &format!("fn f() {{ kit::Button::quiet(\"back\", {label:?}); }}")
            ),
            ["arrow-label"],
            "{label:?}"
        );
    }
    assert_eq!(
        rules("src/a.rs", "fn f() { Button::secondary(\"next\", \"→\"); }"),
        ["arrow-label"]
    );
    // Audit T3: a drop-down's choices are a fixed set, or the call is counted.
    for code in [
        "fn f() { Dropdown::new(\"k\", \"Kind\", [\"A\", \"B\"], None); }",
        "fn f() { kit::Dropdown::new(\"k\", \"Kind\", KINDS, None); }",
        "fn f() { kit::Dropdown::keyed(\"k\", \"Kind\", Kind::ALL.map(|k| k.word()), None); }",
        "fn f() { Dropdown::new(\"k\", \"Kind\", &FILTERS.iter().map(|f| f.1).collect::<Vec<_>>(), None); }",
    ] {
        assert!(rules("src/a.rs", code).is_empty(), "{code}");
    }
    for code in [
        "fn f() { Dropdown::new(\"s\", \"Session\", labels, None); }",
        "fn f() { kit::Dropdown::keyed(\"s\", \"Session\", sessions.iter().map(|s| s.label.clone()), None); }",
        "fn f() { kit::Dropdown::new(\"s\", \"Session\", labels.clone(), Some(0)); }",
        // A fixed head on a list from data, or a fixed set cut by data, is not a fixed set.
        "fn f() { Dropdown::new(\"s\", \"Show\", [\"All sessions\".to_owned()].into_iter().chain(session_labels).collect::<Vec<_>>(), None); }",
        "fn f() { Dropdown::new(\"k\", \"Kind\", KINDS.iter().filter(|k| used(k)).collect::<Vec<_>>(), None); }",
    ] {
        assert_eq!(rules("src/a.rs", code), ["dropdown-from-data"], "{code}");
    }
    // R38: a bare back arrow by name, and the other controls that take a label.
    for code in [
        "fn f() { kit::Button::quiet(\"back\", icons::HISTORY_BACK).name(\"Back\"); }",
        "fn f() { Button::quiet(\"back\", icons::phosphor::ARROW_LEFT); }",
        "fn f() { Button::quiet(\"back\", ARROW_U_UP_LEFT); }",
        "fn f() { Button::primary(\"back\", (icons::phosphor::ARROW_ELBOW_UP_LEFT)); }",
        "fn f() { Button::destructive(\"back\", &icons::phosphor::CARET_LEFT); }",
        "fn f() { Button::quiet(\"back\", (\"←\")); }",
        "fn f() { kit::IconButton::new(\"back\", icons::phosphor::ARROW_LEFT, \"Back\"); }",
        "fn f() { IconButton::new(\"back\", \"←\", \"Back\"); }",
        "fn f() { kit::Link::new(\"back\", \"‹\"); }",
        "fn f() { Link::new(\"back\", icons::phosphor::CARET_LEFT); }",
        "fn f() { kit::link(\"back\", \"«\"); }",
    ] {
        assert_eq!(rules("src/a.rs", code), ["arrow-label"], "{code}");
    }
    for code in [
        "fn f() { Button::quiet(\"back\", \"← Back\"); }",
        "fn f() { Button::quiet(\"back\", \"Back\").icon(icons::UNDO); }",
        "fn f() { Button::quiet(\"back\", \"Back\").icon(icons::HISTORY_BACK); }",
        "fn f() { IconButton::new(\"more\", icons::EXPAND, \"More\"); }",
        "fn f() { other::quiet(\"x\", \"←\"); }",
        "fn f() { Button::quiet(\"←\", \"Back\"); }",
        "fn f() { IconButton::new(\"close\", icons::CLOSE, \"Close\"); }",
        "fn f() { kit::link(\"list\", \"Encounters\"); }",
    ] {
        assert!(rules("src/a.rs", code).is_empty(), "{code}");
    }
}

#[test]
fn the_lint_finds_what_it_should() {
    let page = "src/gui/pages/library/mod.rs";
    let rules = |path, source| kit::rules(path, &syntax(source), source.lines().count());
    for (rule, source) in [
        (
            "page-widget",
            "use gpui_component::button::Button as Other;",
        ),
        ("page-widget", "fn page() { gpui_base::h_flex(); }"),
        ("more-menu", "use crate::gui::icons::{EXPAND as CUSTOM};"),
        (
            "more-menu",
            r#"fn page() { format!("More actions for {row}"); }"#,
        ),
        (
            "page-header",
            "fn page() { kit::rule().mt(theme::LINE_GAP); }",
        ),
        (
            "empty-state",
            r#"fn page() { kit::text(Type::Title, c.text, format!("No entries in {name} yet")); }"#,
        ),
        (
            "empty-state",
            r#"fn page() { kit::empty_state(icon, title, "", Some(link)); }"#,
        ),
        (
            "copy-feedback",
            r#"fn page() { kit::Button::quiet(id, if copied { "Copied" } else { label }).fit(); }"#,
        ),
        (
            "copy-feedback",
            r#"fn page() { Button::secondary(id, if ready { "Copy" } else { "Copied" }); }"#,
        ),
        (
            "button-row",
            r#"fn page() { kit::wrapping_row().gap(S).child(kit::Button::quiet(id, "Back").fit()).child(Button::primary(save, "Save")); }"#,
        ),
    ] {
        assert_eq!(rules(page, source), [rule], "kit owner for {source}");
    }
    assert!(rules("src/gui/kit/menu.rs", "fn more(){ icon(icons::EXPAND); }").is_empty());
    assert!(
        rules(
            page,
            r#"fn page() {
        kit::button::line(actions);
        kit::wrapping_row().child(kit::Button::primary(id, "Add")).child(status);
        kit::rule().mt(S);
        kit::MenuButton::more(menu, id, title);
        kit::Button::quiet(id, "Copy").copied(done);
        kit::secondary_text(if done { "Copied" } else { "" });
        kit::Button::secondary(id, if saving { "Saving" } else { "Save" });
    }"#
        )
        .is_empty()
    );
    for (path, source) in [
        (
            "src/gui/keys.rs",
            r#"fn report() { kit::Button::quiet(id, if copied { "Copied" } else { COPY }); }"#,
        ),
        (
            "src/gui/kit/messages.rs",
            r#"fn action() { Button::secondary(id, if copied { "Copied".to_string() } else { words.clone() }); }"#,
        ),
    ] {
        assert_eq!(rules(path, source), ["copy-feedback"], "{path}");
    }

    for raw in [
        "div().bg(rgb(0x1B1815))",
        "div().text_color(gpui::rgba(0x0000_0080))",
        "let c = hsla(0.1, 0.2, 0.3, 1.0);",
        "let c = Hsla { a: 0.5, ..colors().text };",
        "let c = gpui::Rgba { r: 1.0, g: 0.0, b: 0.0, a: 1.0 };",
        "let c = Color::from_rgb(1, 2, 3);",
        "div().text_color(gpui::white())",
        "div().bg(opaque_grey(0.5, 1.0))",
    ] {
        assert_eq!(violations(raw), ["raw-colour"], "{raw}");
    }
    assert_eq!(violations("div().text_size(px(17.0))"), ["raw-size"]);
    assert_eq!(violations("div().line_height(px(22.0))"), ["raw-size"]);
    assert_eq!(violations("font.size(13.0)"), ["raw-size"]);
    assert_eq!(violations("kit::button(\"⋯\", add)"), ["raw-symbol"]);
    for by_hand in [
        "let font = gpui::font(Type::Body.family());",
        "let font = font(Type::Body.family());",
        "        fallbacks: None,",
        "        .font_family(theme::family::UI)",
        "let font = gpui::Font { family, ..Type::Body.font() };",
        "let style = TextStyle { font_family: family::UI.into(), ..Default::default() };",
    ] {
        assert!(font_by_hand(by_hand), "{by_hand}");
    }
    for owned in [
        "let font = Type::Body.font();",
        "div().font(theme::font(theme::family::UI, weight, style))",
        "        self::font(self.family(), self.weight(), self.style())",
        "    pub fn font(self) -> gpui::Font {",
        "    pub(super) fn font(&self) -> Type {",
        "        theme.font_family = SharedString::new_static(family::UI);",
    ] {
        assert!(!font_by_hand(owned), "{owned}");
    }
    let theme =
        "pub fn font(family: &'static str) -> gpui::Font {\n    gpui::Font {\n    }\n}\nfn x() {}";
    assert_eq!(font_owner("src/gui/theme.rs", theme), 0..4);
    assert_eq!(font_owner("src/gui/kit/text.rs", theme), 0..0);
    assert!(violations("kit::row_menu(name, add)").is_empty());
    assert!(violations("Type::Body.size()").is_empty());
    assert!(violations("div().text_size(Type::Body.size())").is_empty());
    assert!(violations("let channels = gpui.to_rgb();").is_empty());
    assert!(violations("fn hp_color(state: HpState) -> Hsla {").is_empty());
    assert!(violations("// rgb(0x000000) in a comment").is_empty());
    assert!(violations("div().bg(gpui::transparent_black())").is_empty());
    assert!(violations("font_id.size = prose.size();").is_empty());
    // A focusable element in a page, by each way GPUI makes one; the kit's parts and a comment
    // make none.
    for (line, count) in [
        ("let focus = cx.focus_handle();", 1),
        ("div().track_focus(&focus)", 1),
        ("div().id(\"page\").focusable()", 1),
        ("div().id(\"page\").tab_index(0)", 1),
        ("div().id(\"page\").tab_stop(true)", 1),
        ("cx.focus_handle().tab_stop(true)", 2),
        ("div().track_focus(&cx.focus_handle())", 2),
        ("// a page has no track_focus(&focus)", 0),
        ("kit::Row::new(id, name).focus_handle(&focus)", 0),
    ] {
        assert_eq!(
            page_focus("src/gui/pages/world/mod.rs", line),
            count,
            "{line}"
        );
    }
    assert_eq!(
        page_focus("src/gui/kit/field.rs", "div().track_focus(&focus)"),
        0
    );
    assert_eq!(
        page_focus("src/gui/mod.rs", "div().track_focus(&self.focus)"),
        0
    );
    // A ring or an element's own focus, anywhere in the GPUI code but the one Tab-stop place.
    for (path, line, count) in [
        (
            "src/gui/kit/button.rs",
            ".focus_visible(|s| s.border_color(c.focus))",
            1,
        ),
        (
            "src/gui/pages/screen/band.rs",
            "div().id(id).focusable()",
            1,
        ),
        (
            "src/gui/kit/focus.rs",
            ".focus_visible(|s| s.border_color(c.focus))",
            0,
        ),
        ("src/gui/kit/button.rs", "// no .focus_visible( here", 0),
        ("src/campaign.rs", ".focusable()", 0),
    ] {
        assert_eq!(ring_by_hand(path, line), count, "{path}: {line}");
    }
    // An Undo icon by hand, anywhere in the GPUI code but the one Undo control.
    for (path, line, count) in [
        ("src/gui/pages/encounters/loot.rs", ".icon(icons::UNDO)", 1),
        (
            "src/gui/kit/messages.rs",
            ".icon(crate::gui::icons::UNDO)",
            1,
        ),
        ("src/gui/pages/run/mod.rs", "// no icons::UNDO here", 0),
        (
            "src/gui/kit/undo_key.rs",
            "button.icon(crate::gui::icons::UNDO)",
            0,
        ),
        (
            "src/design/icons.rs",
            "pub const UNDO: &str = \"\\u{E038}\";",
            0,
        ),
    ] {
        assert_eq!(undo_by_hand(path, line), count, "{path}: {line}");
    }
    // An underline by hand on a page or a kit part; the link part's own; a comment.
    for (path, line, count) in [
        (
            "src/gui/pages/encounters/list.rs",
            ".hover(|style| style.underline())",
            1,
        ),
        (
            "src/gui/kit/status.rs",
            ".when(on, |word| word.underline());",
            1,
        ),
        ("src/gui/kit/link.rs", ".underline()", 0),
        ("src/gui/pages/run/roster.rs", "// words.underline()", 0),
    ] {
        assert_eq!(hand_link(path, line), count, "{path}: {line}");
    }
    // A selected fill by hand on a page; the kit's look, another name ending in it, the kit.
    let page = "src/gui/pages/run/roster.rs";
    assert_eq!(
        selected_fill(page, ".when(on, |row| row.bg(c.selected))"),
        1
    );
    assert_eq!(selected_fill(page, "div().bg(colors().selected)"), 1);
    assert_eq!(selected_fill(page, ".when(on, kit::selected_look)"), 0);
    assert_eq!(selected_fill(page, ".when(spec.selected)"), 0);
    assert_eq!(
        selected_fill("src/gui/kit/list.rs", "row.bg(colors().selected)"),
        0
    );
    // A token's size copied into the GPUI theme; the theme's own sizes, a read token, zero.
    let theme = "src/gui/theme.rs";
    let tokens = token_sizes("pub const L: f32 = 16.0;\npub const ICON_SLOT: f32 = L + 4.0;");
    assert_eq!(tokens, ["L", "ICON_SLOT"]);
    for (line, count) in [
        ("pub const L: Pixels = px(16.0);", 1),
        ("pub const ICON_SLOT: Pixels = px(16.0 + 4.0);", 1),
        ("            Self::Glance => px(36.0),", 1),
        ("            Self::Display => 26.0,", 1),
        ("pub const L: Pixels = px(tokens::M);", 1),
        ("pub const L: Pixels = px(tokens::L);", 1),
        ("            Self::Body => tokens::Type::Small,", 1),
        ("            Self::Scan => tokens::Density::Read,", 1),
        (
            "        $($(#[$doc])* pub const $name: Pixels = px(tokens::$name);)*",
            0,
        ),
        (
            "                match self { $(Self::$role => tokens::$token::$role,)* }",
            0,
        ),
        ("    pub enum Type: tokens::Type {", 0),
        (
            "pub use tokens::{RUN_COMPACT, RUN_LARGE, RUN_REGULAR, RunScale};",
            0,
        ),
        ("        px(self.token().size())", 0),
        ("pub const MARK_WIDTH: Pixels = px(3.0);", 0),
        ("pub const MARK_WIDTH: Pixels = px(tokens::M);", 1),
        ("style.width(SCROLL_BAR_WIDTH).inset(px(0.0));", 0),
    ] {
        assert_eq!(theme_copies_token(theme, line, &tokens), count, "{line}");
    }
    assert_eq!(
        theme_copies_token(
            "src/gui/kit/list.rs",
            "pub const L: Pixels = px(16.0);",
            &tokens
        ),
        0
    );
    assert_eq!(
        violations("format!(\"Not in this campaign's packages.\")"),
        ["straight-apostrophe"]
    );
    assert_eq!(
        violations("format!(\"{name}'s sheet changed\")"),
        ["straight-apostrophe"]
    );
    assert!(violations("format!(\"Not in this campaign’s packages.\")").is_empty());
    // A lifetime, a character literal and a comment are not UI words.
    assert!(violations("fn read<'a>(text: &'a str) -> &'a str {").is_empty());
    assert!(violations("if c == '\"' && b == b'd' { \"x\" }").is_empty());
    assert!(violations("let s = \"a\"; // the campaign's rule").is_empty());
    // YAML's quoted scalars are file content: no letter on both sides of the mark.
    assert!(violations("\"splat_in: '[[Undercroft]]'\"").is_empty());

    // A suppression of the Clippy bans: counted on one function, never wider.
    let allows = |code: &str| allow_rules(&syntax(code), code.lines().count());
    for narrow in [
        "#[allow(clippy::disallowed_methods, reason = \"x\")]\nfn f() {}",
        "#[expect(\n    clippy::disallowed_methods,\n    reason = \"x\"\n)]\nfn f() {}",
        "impl A {\n    #[allow(clippy::disallowed_methods)]\n    fn f(&self) {}\n}",
        "fn f() {\n    #[allow(clippy::disallowed_methods)]\n    let a = b();\n}",
        "#[cfg_attr(test, allow(clippy::disallowed_methods))]\nfn f() {}",
    ] {
        assert_eq!(allows(narrow), ["ban-allow"], "{narrow}");
    }
    for wide in [
        "#![allow(clippy::disallowed_methods)]\nfn f() {}",
        "#[allow(clippy::disallowed_methods)]\nmod page {\n    fn f() {}\n}",
        "mod page {\n    #![allow(clippy::disallowed_methods)]\n    fn f() {}\n}",
        "#[allow(clippy::disallowed_methods)]\nimpl A {\n    fn f(&self) {}\n}",
        "#[allow(clippy::disallowed_methods)]\ntrait A {\n    fn f(&self) {}\n}",
        "#[allow(clippy::all)]\nfn f() {}",
        "#[allow(warnings)]\nfn f() {}",
        "#![expect(warnings)]\nfn f() {}",
    ] {
        assert_eq!(allows(wide), ["ban-allow-wide"], "{wide}");
    }
    for other in [
        "#![allow(deprecated)]\n#[allow(dead_code)]\nfn f() {}",
        "#[cfg_attr(all(test, unix), ignore)]\nfn f() {}",
        "#[deny(warnings)]\nfn f() {}",
        "// #[allow(clippy::disallowed_methods)]\nfn f() {}",
    ] {
        assert!(allows(other).is_empty(), "{other}");
    }
    // Test code after the last line of shipped code is not counted.
    assert!(
        allow_rules(
            &syntax("fn f() {}\n#[allow(clippy::disallowed_methods)]\nfn t() {}"),
            1
        )
        .is_empty()
    );

    // A page's pressed kit row that is not a key list's row is a list row built by hand.
    let rows = |key: &str, code: &str| {
        list_row_rules(key, &syn::parse_file(code).unwrap(), code.lines().count()).len()
    };
    let page = "src/gui/pages/a.rs";
    assert_eq!(
        rows(
            page,
            "fn f() { kit::Row::new(\"r\", \"R\").selected(x).on_click(g); }"
        ),
        1
    );
    assert_eq!(
        rows(page, "fn f() { two_line_row(\"r\", t, d, x).on_click(g); }"),
        1
    );
    assert_eq!(
        rows(
            page,
            "fn f() { Row::new(\"r\", \"R\").on_click(g).listed(keys.listed()); }"
        ),
        0
    );
    assert_eq!(
        rows(
            page,
            "fn f() { Row::new(\"r\", \"R\").on_click(g).listed(kit::Listed::by_hand()); }"
        ),
        1,
        "the key list's mark made by hand"
    );
    assert_eq!(
        rows(page, "fn f() { kit::uniform_column(i, s, n, r); }"),
        1,
        "a page's own column of rows"
    );
    assert_eq!(
        rows(
            page,
            "fn f() { kit::virtual_list::measured_column(i, s, r); }"
        ),
        1,
        "a page's own measured column"
    );
    assert_eq!(
        rows(
            page,
            "fn row() -> kit::Row { kit::Row::new(\"r\", \"R\") }\nfn f() { row().on_click(g); }"
        ),
        1,
        "a row helper's row that a press acts on"
    );
    assert_eq!(
        rows(page, "fn f() { Row::new(\"r\", \"R\").selected(x); }"),
        0
    );
    assert_eq!(
        rows(
            page,
            "fn f() { a(Row::new(\"r\", \"R\").on_click(g)).child(b); }"
        ),
        1
    );
    assert_eq!(
        rows(
            "src/gui/kit/a.rs",
            "fn f() { Row::new(\"r\", \"R\").on_click(g); }"
        ),
        0
    );

    // A raw file write counts by its spelling, under any `allow`.
    let raw = |code: &str| raw_write_rules(&syntax(code), code.lines().count()).len();
    for one in [
        "fn f() { std::fs::write(p, b); }",
        "#[allow(clippy::disallowed_methods)]\nfn f() { fs::write(p, b); }",
        "fn f() { fs::rename(a, b).ok(); }",
        "fn f() { fs::remove_file(a).ok(); }",
        "fn f() { std::fs::File::create(a).ok(); }",
        "fn f() { fs::OpenOptions::new().write(true).open(a).ok(); }",
        "fn f() { temp.persist(a).ok(); }",
        "fn f() { temp.persist_noclobber(a).ok(); }",
        "fn f() { file.set_len(0).ok(); }",
        "fn f() { unsafe { libc::unlink(p) }; }",
        "fn f() { rustix::fs::renameat(CWD, a, CWD, b).ok(); }",
        "use std::fs::write;",
        "use std::fs::{self, remove_file as gone};",
        "use rustix::fs::{CWD, renameat_with};",
        "use std::fs::*;",
        "fn f() { hard_link(a, b).ok(); }",
    ] {
        assert_eq!(raw(one), 1, "{one}");
    }
    for none in [
        "fn f() { self.persist(data); }",
        "fn f() { fs::read(a).ok(); fs::create_dir_all(a).ok(); }",
        "fn f() { let unlinked = true; }",
        "use std::fs::{self, File};",
        "// fs::write(p, b);\nfn f() {}",
    ] {
        assert_eq!(raw(none), 0, "{none}");
    }
    assert_eq!(
        raw_write_rules(&syntax("fn f() {}\nfn t() { fs::write(p, b); }"), 1).len(),
        0
    );

    // A system error formatted into words counts at its `map_err`.
    let io = |code: &str| raw_io_error_rules(&syntax(code), code.lines().count()).len();
    for one in [
        "fn f() { fs::read(p).map_err(|e| e.to_string())?; }",
        "fn f() { std::fs::read_to_string(p).map_err(|error| format!(\"{}: {error}\", p))?; }",
        "fn f() { fs::create_dir_all(a).map_err(|e| format!(\"Could not: {e}\"))?; }",
        "fn f() { File::open(p).map_err(ToString::to_string)?; }",
        "fn f() { root.canonicalize().map_err(|e| e.to_string())?; }",
        "fn f() { command.spawn().map_err(|e| format!(\"{} did not start. {}\", n, e))?; }",
        "fn f() { fs::read_dir(p).map_err(|e| e.to_string())?.count(); }",
        "fn f() { file.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?; }",
        "fn f() { file.read_exact(&mut b).map_err(|e| e.to_string())?; }",
        "fn f() { tempfile::tempdir().map_err(|e| e.to_string())?; }",
        "fn f() { tempfile::NamedTempFile::new_in(d).map_err(|e| e.to_string())?; }",
        "fn f() { options.open(p).map_err(|e| e.to_string())?; }",
        "fn f() { from.try_exists().map_err(|e| e.to_string())?; }",
        "fn f() { for p in ps { let t = match std::fs::read_to_string(&p) { Ok(t) => t, Err(error) => { v.push(F { reason: format!(\"x: {error}.\") }); continue; } }; } }",
        "fn f() { match fs::read(p) { Ok(b) => b, Err(e) => return Err(e.to_string()) }; }",
        "fn f() { match fs::read(p) { Ok(b) => b, Err(error) => return Err(format!(\"{error}\")) }; }",
    ] {
        assert_eq!(io(one), 1, "{one}");
    }
    for none in [
        "fn f() { fs::read(p).map_err(file_fault::on_read(p))?; }",
        "fn f() { fs::read(p).map_err(|e| FileFault::read(n, &e).message())?; }",
        "fn f() { parse(t).map_err(|e| e.to_string())?; }",
        "fn f() { fs::read(p).map_err(|_| \"Not read.\".to_owned())?; }",
        "fn f() { match fs::read(p) { Ok(b) => b, Err(e) => return Err(cause(&e)) }; }",
        "fn f() { match parse(t) { Ok(b) => b, Err(e) => return Err(e.to_string()) }; }",
    ] {
        assert_eq!(io(none), 0, "{none}");
    }
    assert_eq!(
        raw_io_error_rules(
            &syntax("fn f() {}\nfn t() { fs::read(p).map_err(|e| e.to_string()); }"),
            1
        )
        .len(),
        0
    );

    // An old entry point of the kept-results store counts, as a method or by its path.
    let old = |code: &str| old_undo_rules(&syntax(code), code.lines().count()).len();
    for one in [
        "fn f() { self.kept.undo_by(ticket, |v| v.act.undo()); }",
        "fn f() { kept.undo_in(&root, ticket, |v| run(v)); }",
        "fn f() { Results::undo_or_refuse(&mut kept, ticket, run); }",
        "fn f() { kept.sweep_files(&event); }",
        "fn f() { self.hold = kept.record_held(value); }",
        "impl results::FileResult for Saved { fn act(&self) -> &FileAct { &self.act } }",
        "fn f() { assert!(matches!(kept.undo_by(ticket, run), Ok(_))); }",
        "fn f() { debug_assert!(Results::undo_in(&mut kept, &root, t, run).is_ok()); }",
    ] {
        assert_eq!(old(one), 1, "{one}");
    }
    for none in [
        "fn f() { undo::press(self, Self::acts, &ticket, &(), |_, _| Ok(())); }",
        "fn f() { self.acts.record(act); undo::changed(self, Self::acts); }",
        "fn f() { menu.undo_in(scope); }",
        "fn f() { assert!(matches!(undo::press(self, s, &t, &(), r), Undone::Done(..))); }",
        "fn f() { assert!(menu.undo_in(scope).is_some()); }",
        "fn f() { undo_by(ticket); }",
        "impl undo::Act for Saved { type Object = Note; }",
    ] {
        assert_eq!(old(none), 0, "{none}");
    }
    assert_eq!(
        old_undo_rules(&syntax("fn f() {}\nfn t() { kept.undo_by(t, run); }"), 1).len(),
        0
    );
}

/// Package K: no Clippy level is set outside the source, where no row could count it.
#[test]
fn no_lint_level_frees_raw_calls_outside_the_source() {
    let root = crate::workspace().display();
    for file in [
        "Cargo.toml",
        "crates/campaign/Cargo.toml",
        "crates/character/Cargo.toml",
        "crates/content/Cargo.toml",
        "crates/execution/Cargo.toml",
        "src/campaign_packages/Cargo.toml",
        "src/content_ui/Cargo.toml",
        "src/design/Cargo.toml",
        "src/encounters_ui/Cargo.toml",
        "src/library_page/Cargo.toml",
        "src/sessions_ui/Cargo.toml",
        "src/trackers/Cargo.toml",
        "src/world_page/Cargo.toml",
        ".cargo/config.toml",
    ] {
        let text = fs::read_to_string(format!("{root}/{file}")).unwrap_or_default();
        assert!(
            !text.contains("disallowed_methods") && !text.contains("-A clippy"),
            "{file} sets a Clippy level; set it on one `fn` instead"
        );
    }
    let devenv = fs::read_to_string(format!("{root}/devenv.nix")).expect("devenv.nix");
    let check = devenv
        .lines()
        .find(|line| line.contains("scripts.check.exec"))
        .expect("the check script");
    assert!(
        check.contains("-D warnings") && !check.contains("-A "),
        "{check}"
    );
}

#[test]
fn format_owners_reject_old_fractions_and_sheet_separators() {
    let rules = |path: &str, code: &str| format_rules(path, &syntax(code), usize::MAX);
    for code in [
        r#"fn f() { let _ = Dropdown::CHOICES_ROLE; }"#,
        r#"fn f() { let _ = "Dropdown choices"; }"#,
    ] {
        for path in [
            "src/party.rs",
            "src/design/components.rs",
            "src/gui/kit/menu.rs",
        ] {
            assert_eq!(rules(path, code), ["popup-marker-owner"]);
        }
        assert!(rules("src/design/popups.rs", code).is_empty());
    }

    for words in [
        "HP {}/{}",
        "{hp} / {max}",
        "{} / {max_hp} HP",
        "{} / {}",
        "{current}/{maximum}",
    ] {
        let code = format!("fn row() {{ let _ = format!({words:?}, 1, 2); }}");
        assert_eq!(
            rules("src/party.rs", &code),
            ["hp-fraction-owner"],
            "{words}"
        );
        assert_eq!(
            rules("src/combat_sync.rs", &code),
            ["hp-fraction-owner"],
            "the owning file cannot bypass its formatter"
        );
    }
    assert_eq!(
        rules(
            "src/combat_sync.rs",
            r##"fn fraction() { format!(r#"{current}/{maximum}"#); }"##
        ),
        ["hp-fraction-owner"],
        "Combat Sync uses the design formatter",
    );
    assert!(
        rules(
            "src/a.rs",
            r#"fn path() { format!("{folder}/{stem}.md"); }"#
        )
        .is_empty()
    );
    for words in [
        "{label}: {value}",
        "{} · {}",
        "Coins · {}",
        "Darkvision: 60 ft.",
    ] {
        for function in ["background", "overview", "detail_intro", "details"] {
            let code = format!("fn {function}() {{ ui.label(format!({words:?}, 1, 2)); }}");
            for path in ["src/party.rs", "src/party_support/sheets.rs"] {
                assert_eq!(
                    rules(path, &code),
                    ["sheet-label-owner"],
                    "{function}: {words}"
                );
            }
        }
    }
    assert!(
        rules(
            "src/party.rs",
            r#"fn sheet_label() { ui.label(format!("{label}: {values}")); }"#
        )
        .is_empty()
    );
    assert_eq!(
        rules(
            "src/a.rs",
            r##"fn row() { ui.label(format!(
        r#"{hp} / {max}"#)); }"##
        ),
        ["hp-fraction-owner"]
    );
    // `fact-owner` (M5, review of PR 470): a local copy of the fact part is found by what it
    // does, under any name, in any file; the part itself is its owner.
    let copy = r#"fn sheet_label2(ui: &mut Ui, label: &str, values: &[&str]) {
        let values = values.join(" · ");
        ui.label(format!("{label}: {values}"));
    }"#;
    for path in ["src/party.rs", "src/a.rs"] {
        assert_eq!(
            rules(path, copy),
            ["fact-owner"],
            "a renamed helper in {path}"
        );
    }
    assert!(
        rules("src/design/fact.rs", copy).is_empty(),
        "the part owns it"
    );
    assert_eq!(
        rules(
            "src/party.rs",
            r#"fn senses_line() { ui.label(format!("{}: {}", "Senses", senses.join(" · "))); }"#
        ),
        ["fact-owner"],
        "the join given as the value"
    );
    // A chain of `let` bindings carries the join, given or read inline, also when a name is
    // bound again to its own copy (review of PR 470).
    for code in [
        r#"fn senses() {
            let joined = senses.join(" · ");
            let shown = joined.clone();
            let text = &shown;
            ui.label(format!("{}: {}", "Senses", text));
        }"#,
        r#"fn senses() {
            let joined = senses.join(" · ");
            let joined = joined.to_owned();
            let words = (joined).to_string();
            ui.label(format!("{label}: {words}"));
        }"#,
        r#"fn senses() {
            let joined = values.join(" · ");
            let shown: String = joined.clone();
            ui.label(format!("{label}: {shown}"));
        }"#,
    ] {
        assert_eq!(rules("src/a.rs", code), ["fact-owner"], "{code}");
    }
    // A tile label with no colon, raw or not, counted once at its format site; a rolling tile
    // by hand.
    assert_eq!(
        rules(
            "src/party.rs",
            r##"fn overview() {
                let label = format!(r#"{}{} {}"#, a, b, c);
                match bonus {
                    Some(bonus) => roll_metric(ui, &label, &value, &link),
                    None => metric(ui, &label, value),
                }
            }"##
        ),
        ["fact-owner"]
    );
    assert_eq!(
        rules(
            "src/a.rs",
            r#"fn tiles() { design::stat_tile(ui, &format!("{} {}", a, b), "15"); }"#
        ),
        ["fact-owner"]
    );
    assert_eq!(
        rules(
            "src/a.rs",
            r#"fn tiles() {
                let label = format!("{} {}", a, b);
                let shown = label.clone();
                let text = shown.as_str();
                stat_tile(ui, text, "15");
                metric(ui, &label, "15");
            }"#
        ),
        ["fact-owner"],
        "a chain to a tile's label, one format site"
    );
    assert_eq!(
        rules(
            "src/a.rs",
            r#"fn tiles() {
                let label: String = format!("{} {}", a, b);
                let shown: &str = label.as_str();
                stat_tile(ui, shown, "15");
            }"#
        ),
        ["fact-owner"],
        "typed bindings to a tile's label"
    );
    assert_eq!(
        rules(
            "src/a.rs",
            r#"fn dex() { crate::rolls::link(ui, value, Type::NumeralLarge, &link); }"#
        ),
        ["fact-owner"]
    );
    // Not a fact: a join with no colon form, a name bound again to another value (its count),
    // a status word beside a tile, a name a loop binds again, the part itself.
    for code in [
        r#"fn row() { let s = parts.join(" · "); ui.label(format!("{} rows", s)); }"#,
        r#"fn row() {
            let s = parts.join(" · ");
            let s = s.len().to_string();
            ui.label(format!("{label}: {s}"));
        }"#,
        r#"fn reference() { stat_tile(ui, "AC", &ac); let icon = format!("{} {word}", a); }"#,
        r#"fn passive() {
            let label = format!("{} {}", a, b);
            for (label, key) in pairs { metric(ui, label, value(key)); }
        }"#,
        r#"fn facts(ui: &mut Ui) { design::fact::line(ui, "Senses", senses); }"#,
    ] {
        assert!(rules("src/a.rs", code).is_empty(), "{code}");
    }
}
