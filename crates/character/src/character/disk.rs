//! Every write of the campaign writers (`campaign.rs`, `campaign_package.rs`) goes through these
//! helpers. Each one first passes a fault point. In test builds a schedule on this thread can make
//! the Nth fault point fail (an I/O error) or panic (the process died there), so a test can stop
//! Apply at each write in turn (`faults`). In other builds a fault point is nothing.
//!
//! A raw write call outside this module fails the test `every_write_passes_a_fault_point`.
use std::io;
use std::path::Path;

/// Puts `after` at `path` (`None`: removes the file) only while the file holds `expected`
/// (`None`: no file): the one conditional write (`splat_campaign::file_batch::write`), which
/// checks the very file it replaces or removes.
pub(super) fn write(
    path: &Path,
    expected: Option<&[u8]>,
    after: Option<&[u8]>,
) -> Result<(), splat_campaign::file_batch::Refusal> {
    point().map_err(splat_campaign::file_batch::Refusal::Io)?;
    splat_campaign::file_batch::write(path, expected, after)
}

/// Puts a staged file at `path`, over what is there: only for a file Splat owns and no person
/// edits (a path record), never a note.
pub(super) fn persist(temp: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    point()?;
    temp.persist(path).map(drop).map_err(|e| e.error)
}

/// Puts a staged file at `path` only if nothing is there. On failure the staged file comes back.
pub(super) fn persist_new(
    temp: tempfile::NamedTempFile,
    path: &Path,
) -> Result<(), tempfile::PersistError> {
    if let Err(error) = point() {
        return Err(tempfile::PersistError { error, file: temp });
    }
    temp.persist_noclobber(path).map(drop)
}

pub(super) fn rename(from: &Path, to: &Path) -> io::Result<()> {
    point()?;
    std::fs::rename(from, to)
}

pub(super) fn remove(path: &Path) -> io::Result<()> {
    point()?;
    std::fs::remove_file(path)
}

/// A second name for `from`. Fails when `to` exists, so it never overwrites.
pub(super) fn hard_link(from: &Path, to: &Path) -> io::Result<()> {
    point()?;
    std::fs::hard_link(from, to)
}

#[cfg(not(test))]
fn point() -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
fn point() -> io::Result<()> {
    faults::point()
}

/// The fault schedule of this thread (tests only).
#[cfg(test)]
pub(super) mod faults {
    use std::cell::Cell;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub enum Kind {
        /// The write returns an I/O error.
        Error,
        /// The process dies at the write: it unwinds with a `Died` payload.
        Panic,
    }

    /// The payload of a fault point's unwind.
    pub struct Died;

    thread_local! {
        static AT: Cell<Option<(usize, Kind)>> = const { Cell::new(None) };
        static SEEN: Cell<usize> = const { Cell::new(0) };
    }

    /// From now on, fault point `at` (0 is the next one) fails in this way.
    pub fn arm(at: usize, kind: Kind) {
        AT.with(|cell| cell.set(Some((at, kind))));
        SEEN.with(|cell| cell.set(0));
    }

    /// Ends the schedule. Returns how many fault points were passed since `arm`.
    pub fn disarm() -> usize {
        AT.with(|cell| cell.set(None));
        SEEN.with(Cell::take)
    }

    pub(super) fn point() -> std::io::Result<()> {
        let Some((at, kind)) = AT.with(Cell::get) else {
            return Ok(());
        };
        let seen = SEEN.with(|cell| {
            let seen = cell.get();
            cell.set(seen + 1);
            seen
        });
        if seen != at {
            return Ok(());
        }
        match kind {
            Kind::Error => Err(std::io::Error::other(format!("fault point {at}"))),
            // No panic hook: the sweep stops Apply at many points, quietly.
            Kind::Panic => std::panic::resume_unwind(Box::new(Died)),
        }
    }
}

#[cfg(test)]
mod tests {
    /// The calls that write a file. Only this module may make them.
    const RAW: [&str; 6] = [
        ".persist(",
        "persist_noclobber(",
        "fs::rename(",
        "fs::remove_file(",
        "fs::write(",
        "fs::hard_link(",
    ];

    /// The campaign package writer reads the campaign's notes in one place (`Notes::read`),
    /// so a negative fact can come only from a complete read. Two other readers read other
    /// facts (`Destinations::owner`, `indexed`). A new reader fails this test.
    #[test]
    fn one_reader_of_the_campaigns_notes() {
        let source = include_str!("campaign_package.rs");
        let code = source
            .split("\n#[cfg(test)]\nmod tests")
            .next()
            .unwrap_or(source);
        for (call, allowed) in [("read_directory(", 3), ("required_references(", 1)] {
            assert_eq!(
                code.matches(call).count(),
                allowed,
                "campaign_package.rs calls `{call}` outside `Notes::read`: ask `Notes`"
            );
        }
    }

    #[test]
    fn every_write_passes_a_fault_point() {
        for (name, source) in [
            ("campaign.rs", include_str!("campaign.rs")),
            ("campaign_package.rs", include_str!("campaign_package.rs")),
            (
                "campaign_package_former.rs",
                include_str!("campaign_package_former.rs"),
            ),
        ] {
            // The writers' own code: their tests write fixtures as they like.
            let code = source
                .split("\n#[cfg(test)]\nmod tests")
                .next()
                .unwrap_or(source);
            for raw in RAW {
                assert!(
                    !code.contains(raw),
                    "{name} writes with `{raw}` outside `disk`: use a `disk` helper"
                );
            }
        }
    }
}
