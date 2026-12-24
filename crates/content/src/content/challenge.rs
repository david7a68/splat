//! The rating cell of a creature, such as `6 (XP 2300; PB +3)`. Splat reads and writes the rating,
//! its award and its proficiency bonus. All other words in the cell are the DM's and stay.
use super::stat_blocks::{after_separator, is_blank};
use std::ops::Range;

const UNCLEAR: &str = "Splat cannot tell which number in the Challenge row is the XP or the proficiency bonus. Change that row in the note.";

/// A rating with nothing beside it, and what the rules give for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rating<'a> {
    pub name: &'a str,
    pub xp: u64,
    pub pb: i64,
}

impl<'a> Rating<'a> {
    pub fn new(name: &'a str) -> Option<Self> {
        const XP: &[u64] = &[
            10, 200, 450, 700, 1100, 1800, 2300, 2900, 3900, 5000, 5900, 7200, 8400, 10000, 11500,
            13000, 15000, 18000, 20000, 22000, 25000, 33000, 41000, 50000, 62000, 75000, 90000,
            105000, 120000, 135000, 155000,
        ];
        let (xp, pb) = match name {
            "1/8" => (25, 2),
            "1/4" => (50, 2),
            "1/2" => (100, 2),
            _ => {
                let cr = name.parse::<usize>().ok()?;
                (*XP.get(cr)?, 2 + cr.saturating_sub(1) as i64 / 4)
            }
        };
        Some(Self { name, xp, pb })
    }
}

/// A number in the cell, and the span that it has with its label.
struct Number {
    digits: Range<usize>,
    span: Range<usize>,
}

pub struct Cell<'a> {
    text: &'a str,
    /// The cell in capitals, with a bar for each byte of a link, a comment and code. Numbers are
    /// read from here only, so a number in one of those is never an award.
    plain: String,
    rating: Range<usize>,
    xp: Option<Number>,
    pb: Option<Number>,
}

fn cover(text: &mut String, range: Range<usize>, with: &str) {
    let cover = with.repeat(range.len());
    text.replace_range(range, &cover);
}

fn plain(text: &str) -> String {
    const PAIRS: &[(&str, &str)] = &[
        ("`", "`"),
        ("%%", "%%"),
        ("<!--", "-->"),
        ("[[", "]]"),
        ("[", "]"),
    ];
    let mut plain = text.to_ascii_uppercase();
    for (open, close) in PAIRS {
        while let Some(at) = plain.find(open) {
            let after = |from: usize, close: &str| {
                plain[from..]
                    .find(close)
                    .map_or(plain.len(), |end| from + end + close.len())
            };
            let mut end = after(at + open.len(), close);
            if *open == "[" && plain[end..].starts_with('(') {
                end = after(end, ")");
            }
            cover(&mut plain, at..end, "|");
        }
    }
    plain
}

/// The number beside its label: `XP 450`, `450 XP` or `PB +2`.
fn labelled(plain: &str, from: usize, label: &str, signed: bool) -> Option<Number> {
    let part = |c: char| c.is_ascii_digit() || c == ',';
    let gap = |c: char| c.is_whitespace() || c == ':';
    let words = &plain[from..];
    words.match_indices(label).find_map(|(at, _)| {
        let (before, after) = (&words[..at], &words[at + label.len()..]);
        if before.ends_with(char::is_alphanumeric) || after.starts_with(char::is_alphanumeric) {
            return None;
        }
        let at = from + at;
        let next = after.trim_start_matches(gap);
        let start = plain.len() - next.len();
        let sign = next.chars().next().filter(|c| "+-−".contains(*c));
        let sign = sign.filter(|_| signed).map_or(0, char::len_utf8);
        let digits = &next[sign..];
        let digits = &digits[..digits.find(|c| !part(c)).unwrap_or(digits.len())];
        let digits = digits.trim_end_matches(',');
        if next.len() < after.len() && digits.starts_with(|c: char| c.is_ascii_digit()) {
            let end = start + sign + digits.len();
            return (!signed || sign > 0).then_some(Number {
                digits: start..end,
                span: at..end,
            });
        }
        let number = before.trim_end();
        let first = number.trim_end_matches(part);
        let digits = number[first.len()..].trim_start_matches(',');
        let whole = !first.ends_with(['+', '-', '−', '/', '.']) && !digits.ends_with(',');
        let beside = !signed && number.len() < before.len() && whole && !digits.is_empty();
        let end = from + number.len();
        beside.then(|| Number {
            digits: end - digits.len()..end,
            span: end - digits.len()..at + label.len(),
        })
    })
}

impl<'a> Cell<'a> {
    pub fn read(text: &'a str) -> Self {
        let start = text.len() - text.trim_start().len();
        let plain = plain(text);
        let name = |c: char| c.is_ascii_alphanumeric() || c == '/';
        let end = text[start..].find(|c| !name(c));
        let rating = start..end.map_or(text.len(), |end| start + end);
        let known = |name: &str| name.eq_ignore_ascii_case("none") || Rating::new(name).is_some();
        let alone = !text[rating.end..].starts_with(['-', '–', '−', '+']);
        let rating = match alone && known(&text[rating.clone()]) {
            true => rating,
            false => start..start,
        };
        Self {
            xp: labelled(&plain, rating.end, "XP", false),
            pb: labelled(&plain, rating.end, "PB", true),
            text,
            plain,
            rating,
        }
    }

    pub fn rating(&self) -> Option<Rating<'a>> {
        Rating::new(&self.text[self.rating.clone()])
    }

    /// What stands after the rating.
    fn words(&self) -> &'a str {
        after_separator(&self.text[self.rating.end..]).trim()
    }

    /// The award that the cell prints.
    pub fn xp(&self) -> Option<u64> {
        let digits = &self.text[self.xp.as_ref()?.digits.clone()];
        digits.replace(',', "").parse().ok()
    }

    /// The proficiency bonus that the cell prints.
    pub fn pb(&self) -> Option<i64> {
        let digits = &self.text[self.pb.as_ref()?.digits.clone()];
        digits.replace('−', "-").parse().ok()
    }

    /// The cell with another character for each byte of the award and the bonus.
    fn others(&self, with: &str) -> String {
        let mut others = self.plain.clone();
        for number in self.xp.iter().chain(&self.pb) {
            cover(&mut others, number.span.clone(), with);
        }
        others
    }

    /// Whether each number stands apart from the DM's words, so that it is the rating's own.
    fn apart(&self) -> bool {
        let edge = |c: char| "();,:|*_=~".contains(c);
        let others = self.others("|");
        self.xp.iter().chain(&self.pb).all(|number| {
            let before = others[self.rating.end..number.span.start].trim_end();
            let after = others[number.span.end..].trim_start();
            (before.is_empty() || before.ends_with(edge))
                && (after.is_empty() || after.starts_with(edge) || after.starts_with("OR "))
        })
    }
}

/// The XP of a creature with this rating cell. A printed award comes before the rules.
pub fn xp(text: &str) -> Option<u64> {
    let cell = Cell::read(text);
    cell.xp().or_else(|| Some(cell.rating()?.xp))
}

/// The proficiency bonus of a creature with this rating cell. A printed one comes before the rules.
pub fn proficiency(text: &str) -> Option<i64> {
    let cell = Cell::read(text);
    cell.pb().or_else(|| Some(cell.rating()?.pb))
}

/// The cell with the award and the bonus that the rules give, where it prints none.
pub fn complete(text: &str) -> String {
    let cell = Cell::read(text);
    let Some(rating) = cell.rating() else {
        return text.into();
    };
    let xp = cell.xp.is_none().then(|| format!("XP {}", rating.xp));
    let pb = cell.pb.is_none().then(|| format!("PB {:+}", rating.pb));
    let missing: Vec<_> = xp.into_iter().chain(pb).collect();
    let missing = missing.join("; ");
    match text.trim_end().strip_suffix(')') {
        _ if missing.is_empty() => text.into(),
        Some(open) if cell.plain.trim_end().ends_with(')') => format!("{open}; {missing})"),
        _ => format!("{text} ({missing})"),
    }
}

/// The words of a cell without its rating. Nothing when the rest is only an award and a bonus.
pub fn without_rating(old: &str) -> String {
    let cell = Cell::read(old);
    let own = cell.others(" ");
    let empty = |c: char| c.is_whitespace() || "();,:".contains(c);
    match own[cell.rating.end..].chars().all(empty) {
        true => String::new(),
        false => cell.words().to_owned(),
    }
}

/// The cell with another rating, its award and its bonus. All other words stay. When a number can
/// be the DM's own, the cell stays as it is, and the error says so.
pub fn with_rating(old: &str, new: Rating) -> Result<String, String> {
    let words = match is_blank(old) {
        true => "",
        false => Cell::read(old).words(),
    };
    let mut text = format!("{} {words}", new.name).trim_end().to_owned();
    let cell = Cell::read(&text);
    if !cell.apart() {
        return Err(UNCLEAR.into());
    }
    let xp = cell.xp.map(|number| (number.digits, new.xp.to_string()));
    let pb = cell
        .pb
        .map(|number| (number.digits, format!("{:+}", new.pb)));
    let mut numbers: Vec<_> = xp.into_iter().chain(pb).collect();
    numbers.sort_by_key(|(digits, _)| std::cmp::Reverse(digits.start));
    for (digits, number) in numbers {
        text.replace_range(digits, &number);
    }
    let text = complete(&text);
    let cell = Cell::read(&text);
    let read = (cell.rating(), cell.xp(), cell.pb());
    match read == (Some(new), Some(new.xp), Some(new.pb)) {
        true => Ok(text),
        false => Err(UNCLEAR.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shapes of a cell. `x` is its award, `p` its bonus, `w` the DM's words.
    const SHAPES: &[&str] = &[
        "R{w}",
        "R (XP {x}; PB {p}){w}",
        "R (XP {x}; PB {p}; {w})",
        "R (XP {x}, {w}; PB {p})",
        "R (XP {x}, or 10,000 in lair; PB {p}){w}",
        "R (XP {x} or 10,000 in lair; PB {p}){w}",
        "R ({x} XP; PB {p}){w}",
        "R ({w}; XP {x}; PB {p})",
        "R (PB {p}; XP {x}){w}",
        "R (XP {x}){w}",
        "R ({x} XP){w}",
        "R (PB {p}){w}",
        "R(XP {x}; PB {p}){w}",
        "R, XP {x}, PB {p}{w}",
        "R; {x} XP; PB {p}{w}",
        "R XP {x} PB {p}{w}",
        "R XP  {x}{w}",
        "R XP: {x}{w}",
        "R {x} XP{w}",
        "R{w} (XP {x}; PB {p})",
        "R {w}, XP {x}, PB {p}",
        "R{w} XP {x}; PB {p}",
    ];
    const WORDS: &[&str] = &[
        "",
        " elite",
        " # ring",
        " [^1]",
        " (elite after dusk)",
        " [[XP 2024 Rules]]",
        " [[Patrol|XP 75]]",
        " [XP 75](xp-75.md)",
        " %% bonus XP 25 for diplomacy, PB +9 %%",
        " <!-- 25 XP; PB +9 -->",
        " `XP 25`",
        " [[PB +2]]",
        " CR 5 as a pair",
        " bonus XP 25 for diplomacy",
        " 75 XP each",
        " PB +9 at night",
        " XP by hand",
    ];

    /// The words of a cell without the marks between them, and without what Splat adds.
    fn words(text: &str) -> String {
        text.replace(|c: char| " ();,".contains(c), "")
    }

    /// Every shape with every words, for each kind of old and new rating: Splat reads the printed
    /// numbers, a new rating changes only them, and a cleared one leaves the words.
    #[test]
    fn a_new_rating_changes_only_its_own_numbers() {
        for shape in SHAPES {
            for (old, x, p) in [
                ("1/4", "50", "+2"),
                ("12", "8,400", "+4"),
                ("3", "75", "−1"),
            ] {
                for own in WORDS {
                    let fill = |rating: &str, x: &str, p: &str| {
                        let cell = shape.replacen('R', rating, 1).replace("{x}", x);
                        cell.replace("{p}", p).replace("{w}", own)
                    };
                    let before = fill(old, x, p);
                    let (has_x, has_p) = (shape.contains("{x}"), shape.contains("{p}"));
                    let loose = |label: &str| {
                        let plain = plain(own);
                        plain.contains(label) && plain.contains(|c: char| c.is_ascii_digit())
                    };
                    let first = |mark: &str| shape.find("{w}") < shape.find(mark);
                    // Words with a number of their own before the award, or beside a number.
                    let word = |c: char| c.is_alphanumeric() || c == '#';
                    let next = |marks: &[&str]| marks.iter().any(|it| shape.contains(it));
                    let beside = next(&["{x}{w}", "{p}{w}", "XP{w}"])
                        && own.trim().starts_with(word)
                        || next(&["{w} XP"]) && own.ends_with(word);
                    let two = loose("XP") && (!has_x || first("{x}") || beside)
                        || loose("PB") && (!has_p || first("{p}") || beside);
                    let ambiguous = two || beside;
                    let cell = Cell::read(&before);
                    assert_eq!(cell.rating().unwrap().name, old, "{before}");
                    if !two {
                        let number = |text: &str| text.replace(',', "").replace('−', "-");
                        let xp = has_x.then(|| number(x).parse().unwrap());
                        let pb = has_p.then(|| number(p).parse().unwrap());
                        assert_eq!((cell.xp(), cell.pb()), (xp, pb), "{before}");
                    }
                    for new in ["6", "1/2", "0", "30"] {
                        let new = Rating::new(new).unwrap();
                        let (xp, pb) = (new.xp.to_string(), format!("{:+}", new.pb));
                        let Ok(after) = with_rating(&before, new) else {
                            assert!(ambiguous, "{before} is refused");
                            continue;
                        };
                        assert!(!ambiguous, "{before} became {after}");
                        let whole = own.trim().trim_end_matches(')');
                        assert!(after.contains(whole), "{before} became {after}");
                        let mut want = words(&fill(new.name, &xp, &pb));
                        let mut got = words(&after);
                        for (has, added) in [(has_x, format!("XP{xp}")), (has_p, format!("PB{pb}"))]
                        {
                            if !has {
                                let at = got.rfind(&added).expect("the missing number");
                                got.replace_range(at..at + added.len(), "");
                            }
                        }
                        (want, got) = (want.replace(':', ""), got.replace(':', ""));
                        assert_eq!(got, want, "{before} became {after}");
                        assert!(after.starts_with(&format!("{} ", new.name)), "{after}");
                        let again = with_rating(&after, new);
                        assert_eq!(again.as_ref(), Ok(&after), "a second save changes nothing");
                    }
                    let left = without_rating(&before);
                    match own.is_empty() && !shape.contains("lair") {
                        true => assert_eq!(left, "", "{before}"),
                        false => assert!(left.contains(own.trim()), "{before} left {left}"),
                    }
                }
            }
        }
    }

    #[test]
    fn a_cell_with_no_rating_keeps_all_its_words() {
        let six = Rating::new("6").unwrap();
        for (old, new) in [
            ("", "6 (XP 2300; PB +3)"),
            ("—", "6 (XP 2300; PB +3)"),
            ("TBD", "6 TBD (XP 2300; PB +3)"),
            ("**12** [^1]", "6 **12** [^1] (XP 2300; PB +3)"),
            ("5-8 (XP 1800; PB +3)", "6 5-8 (XP 2300; PB +3)"),
            (
                "None (XP 0; PB equals yours)",
                "6 (XP 2300; PB equals yours; PB +3)",
            ),
            (
                "[Patrol](patrol.md)",
                "6 [Patrol](patrol.md) (XP 2300; PB +3)",
            ),
        ] {
            assert_eq!(with_rating(old, six).as_deref(), Ok(new), "{old}");
        }
        assert_eq!(xp("6 XP"), Some(2300), "a rating is no award");
        for typed in [
            "6 [[Patrol]]",
            "6 (2,500 XP)",
            "6 elite",
            "31",
            "None",
            "",
            "450 XP",
        ] {
            assert_eq!(Rating::new(typed), None, "a form takes only a rating");
        }
    }
}
