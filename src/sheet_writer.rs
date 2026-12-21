use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;
pub const FILE: &str = "Characters/Sheet writer.md";
pub const KEY: &str = "sheet_writer:";
const TURN: u64 = 10 * 60;
const RENEW_BELOW: u64 = 5 * 60;
pub const SETTLE: u64 = 60;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub device: Uuid,
    pub name: String,
    pub since: u64,
    pub until: u64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    Mine,
    Settling,
    Elsewhere(String),
    Unavailable(String),
}
fn path(campaign: &Path) -> PathBuf {
    campaign.join(FILE)
}
// Sync can repeat lines. The first claimant gets the latest expiry.
fn parse(text: &str) -> Option<Holder> {
    let values = |name: &'static str| {
        text.lines()
            .filter_map(move |line| line.trim().strip_prefix(name))
            .map(|v| {
                serde_yaml_ng::from_str::<String>(v.trim()).unwrap_or_else(|_| v.trim().into())
            })
    };
    let numbers = |name| values(name).filter_map(|v| v.parse::<u64>().ok());
    Some(Holder {
        device: values("device:").next()?.parse().ok()?,
        name: values("name:").next().unwrap_or_default(),
        since: numbers("since:").next().unwrap_or(0),
        until: numbers("until:").max()?,
    })
}
fn text_of(holder: &Holder) -> String {
    let name = serde_yaml_ng::to_string(&holder.name).unwrap_or_default();
    format!(
        "---\n{KEY}\n  device: {}\n  name: {}\n  since: {}\n  until: {}\n---\n\n\
         Splat on {} saves the D&D Beyond sheets of this campaign. Splat on other computers \
         only reads them, so that Obsidian Sync does not merge two saves of one sheet. Splat \
         renews this note while it runs. When it stops, another computer takes over after {} \
         minutes. Do not edit this note.\n",
        holder.device,
        name.trim(),
        holder.since,
        holder.until,
        holder.name,
        TURN / 60,
    )
}
struct Note {
    bytes: Vec<u8>,
    holder: Option<Holder>,
}
fn only_splats(text: &str) -> bool {
    const MARK: &str = "\u{0}";
    let sentence = text_of(&Holder {
        device: Uuid::nil(),
        name: MARK.to_owned(),
        since: 0,
        until: 0,
    });
    let sentence = sentence
        .lines()
        .find(|line| line.contains(MARK))
        .unwrap_or_default();
    let (start, end) = sentence.split_once(MARK).unwrap_or_default();
    text.lines().all(|line| {
        let field = line.trim_start();
        line.trim().is_empty()
            || line == "---"
            || line.trim_end() == KEY
            || ["device:", "name:", "since:", "until:"]
                .iter()
                .any(|name| line.starts_with(' ') && field.starts_with(name))
            || (line.starts_with(start) && line.ends_with(end))
    })
}
fn write(campaign: &Path, read: Option<&[u8]>, holder: &Holder) -> Result<bool, String> {
    use splat_campaign::file_batch::{Refusal, Written};
    let path = path(campaign);
    let folder = path.parent().unwrap();
    fs::create_dir_all(folder).map_err(|e| format!("{FILE} could not be created. {e}"))?;
    match splat_campaign::file_batch::write(&path, read, text_of(holder).as_bytes()) {
        Written::Done(()) => Ok(true),
        Written::Refused(Refusal::Changed | Refusal::Exists) => Ok(false),
        failed => Err(format!(
            "{} So Splat does not save sheets automatically.",
            failed.words(Path::new(FILE)).unwrap()
        )),
    }
}
fn existing(campaign: &Path) -> Result<Option<Note>, String> {
    match fs::read(path(campaign)) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            if !text.lines().any(|line| line.trim_end() == KEY) {
                Err(format!(
                    "{FILE} is not Splat’s sheet writer note, so Splat does not save sheets \
                     automatically. Move or rename that note."
                ))
            } else if !only_splats(&text) {
                Err(format!(
                    "{FILE} has words that Splat did not write, so Splat does not save sheets \
                     automatically. Move your words to another note."
                ))
            } else {
                let holder = parse(&text);
                Ok(Some(Note { bytes, holder }))
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!(
            "{} So Splat does not save sheets automatically.",
            splat_content::file_fault::FileFault::read(FILE, &e).message()
        )),
    }
}
pub fn take(campaign: &Path, device: Uuid, name: &str, now: u64) -> Turn {
    let note = match existing(campaign) {
        Ok(note) => note,
        Err(e) => return Turn::Unavailable(e),
    };
    let holder = note
        .as_ref()
        .and_then(|n| n.holder.as_ref())
        .filter(|h| h.until > now && h.until <= now + TURN);
    if let Some(h) = holder
        && h.device != device
    {
        return Turn::Elsewhere(h.name.clone());
    }
    let since = holder.map_or(now, |h| h.since);
    if holder.is_none_or(|h| h.until < now + RENEW_BELOW) {
        let claim = Holder {
            device,
            name: name.into(),
            since,
            until: now + TURN,
        };
        if let Err(e) = write(campaign, note.as_ref().map(|n| n.bytes.as_slice()), &claim) {
            return Turn::Unavailable(e);
        }
    }
    if now >= since.saturating_add(SETTLE) {
        Turn::Mine
    } else {
        Turn::Settling
    }
}
pub fn release(campaign: &Path, device: Uuid, now: u64) {
    if let Ok(Some(note)) = existing(campaign)
        && let Some(holder) = note.holder.clone()
        && holder.device == device
    {
        let _ = write(
            campaign,
            Some(&note.bytes),
            &Holder {
                until: now,
                ..holder
            },
        );
    }
}
#[cfg(any(test, feature = "test-support"))]
pub fn hold(campaign: &Path, holder: &Holder) {
    let read = fs::read(path(campaign)).ok();
    assert!(write(campaign, read.as_deref(), holder).unwrap());
}
#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    const A: Uuid = Uuid::from_u128(1);
    const B: Uuid = Uuid::from_u128(2);

    fn read(campaign: &Path) -> Option<Holder> {
        existing(campaign).unwrap().and_then(|note| note.holder)
    }

    #[test]
    fn a_claim_settles_before_it_saves_and_another_computer_waits_until_it_runs_out() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(take(root.path(), A, "Desk", 1_000), Turn::Settling);
        assert_eq!(
            take(root.path(), A, "Desk", 1_000 + SETTLE - 1),
            Turn::Settling
        );
        assert_eq!(take(root.path(), A, "Desk", 1_000 + SETTLE), Turn::Mine);
        assert_eq!(
            take(root.path(), B, "Laptop", 1_000 + SETTLE),
            Turn::Elsewhere("Desk".into())
        );
        // Desk stops. Its turn runs out, and Laptop claims and settles.
        let end = read(root.path()).unwrap().until;
        assert_eq!(take(root.path(), B, "Laptop", end), Turn::Settling);
        assert_eq!(take(root.path(), B, "Laptop", end + SETTLE), Turn::Mine);
        assert_eq!(
            take(root.path(), A, "Desk", end + SETTLE),
            Turn::Elsewhere("Laptop".into())
        );
    }

    #[test]
    fn the_holder_renews_only_when_half_its_turn_has_gone() {
        let root = tempfile::tempdir().unwrap();
        take(root.path(), A, "Desk", 1_000);
        let first = fs::read_to_string(path(root.path())).unwrap();
        assert_eq!(take(root.path(), A, "Desk", 1_000 + SETTLE), Turn::Mine);
        assert_eq!(fs::read_to_string(path(root.path())).unwrap(), first);
        let later = 1_000 + TURN - RENEW_BELOW + 1;
        assert_eq!(take(root.path(), A, "Desk", later), Turn::Mine);
        let renewed = read(root.path()).unwrap();
        assert_eq!((renewed.since, renewed.until), (1_000, later + TURN));
    }

    #[test]
    fn two_claims_that_obsidian_sync_merged_name_one_holder_for_both() {
        let root = tempfile::tempdir().unwrap();
        let merged = format!(
            "---\n{KEY}\n  device: {A}\n  name: Desk\n  device: {B}\n  since: 900\n  until: 1500\n  name: Laptop\n  since: 950\n  until: 1550\n---\n"
        );
        fs::create_dir_all(path(root.path()).parent().unwrap()).unwrap();
        fs::write(path(root.path()), merged).unwrap();
        assert_eq!(
            read(root.path()),
            Some(Holder {
                device: A,
                name: "Desk".into(),
                since: 900,
                until: 1550
            })
        );
        assert_eq!(
            take(root.path(), B, "Laptop", 1_000),
            Turn::Elsewhere("Desk".into())
        );
        assert_eq!(take(root.path(), A, "Desk", 1_000), Turn::Mine);
    }

    #[test]
    fn a_note_that_is_not_splats_is_never_replaced_and_stops_automatic_saves() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(path(root.path()).parent().unwrap()).unwrap();
        fs::write(path(root.path()), "# My own note\n").unwrap();
        assert!(matches!(
            take(root.path(), A, "Desk", 1_000),
            Turn::Unavailable(_)
        ));
        assert_eq!(
            fs::read_to_string(path(root.path())).unwrap(),
            "# My own note\n"
        );
        // Splat's note with a line the DM added: the renewal keeps the words and says why it
        // stops.
        fs::remove_file(path(root.path())).unwrap();
        take(root.path(), A, "Desk", 1_000);
        let added = format!(
            "{}\nBring the dice bag.\n",
            fs::read_to_string(path(root.path())).unwrap()
        );
        fs::write(path(root.path()), &added).unwrap();
        let later = 1_000 + TURN - RENEW_BELOW + 1;
        let Turn::Unavailable(words) = take(root.path(), A, "Desk", later) else {
            panic!("a note with the DM's words is not renewed");
        };
        assert!(words.contains("words that Splat did not write"), "{words}");
        assert_eq!(
            fs::read_to_string(path(root.path())).unwrap(),
            added,
            "the DM's words stay"
        );
    }

    #[test]
    fn a_note_that_cannot_be_written_stops_automatic_saves() {
        let root = tempfile::tempdir().unwrap();
        // A folder where the note belongs cannot be read or replaced.
        fs::create_dir_all(path(root.path())).unwrap();
        assert!(matches!(
            take(root.path(), A, "Desk", 1_000),
            Turn::Unavailable(_)
        ));
    }

    #[test]
    fn an_end_too_far_ahead_comes_from_a_wrong_clock_and_does_not_hold_the_turn() {
        let root = tempfile::tempdir().unwrap();
        hold(
            root.path(),
            &Holder {
                device: A,
                name: "Desk".into(),
                since: 1_000,
                until: 1_000 + 24 * 60 * 60,
            },
        );
        assert_eq!(take(root.path(), B, "Laptop", 1_000), Turn::Settling);
    }

    #[test]
    fn a_released_turn_goes_to_the_next_computer() {
        let root = tempfile::tempdir().unwrap();
        take(root.path(), A, "Desk", 1_000);
        release(root.path(), B, 1_100);
        assert_eq!(
            take(root.path(), B, "Laptop", 1_100),
            Turn::Elsewhere("Desk".into())
        );
        release(root.path(), A, 1_100);
        assert_eq!(take(root.path(), B, "Laptop", 1_100), Turn::Settling);
    }

    #[test]
    fn a_name_that_needs_quotes_reads_back() {
        let root = tempfile::tempdir().unwrap();
        take(root.path(), A, "DM's: desk", 1_000);
        assert_eq!(read(root.path()).unwrap().name, "DM's: desk");
    }
}
