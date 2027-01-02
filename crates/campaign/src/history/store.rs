//! The history's file: SQLite, so a version is whole or absent after a crash.
use super::rules::{DAY, DAYS, line, lost, pieces};
use super::{Ask, Id, Version, Why, is_json, print_of};
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, Transaction, params};
use splat_content::file_fault::{Act, FileFault};
use std::{
    borrow::Cow,
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS version(
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    path TEXT NOT NULL,
    draft TEXT NOT NULL,
    note TEXT NOT NULL,
    why INTEGER NOT NULL,
    size INTEGER NOT NULL,
    print BLOB NOT NULL,
    line TEXT NOT NULL,
    pieces BLOB NOT NULL,
    removed TEXT NOT NULL, -- the last one, so that a list without a search does not read it
    UNIQUE(path, draft, note, print) -- two notes can have had the same bytes at one path
);
CREATE INDEX IF NOT EXISTS version_at ON version(at);
CREATE TABLE IF NOT EXISTS piece(
    hash BLOB PRIMARY KEY,
    day INTEGER NOT NULL,
    bytes BLOB NOT NULL
) WITHOUT ROWID;
";

/// The part of a digest that names a piece.
const NAME: usize = 16;

pub enum Fault {
    Io(io::Error),
    Sql(rusqlite::Error),
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rusqlite::Error> for Fault {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

impl Fault {
    fn damaged(&self) -> bool {
        let Self::Sql(error) = self else { return false };
        let damage = [ErrorCode::NotADatabase, ErrorCode::DatabaseCorrupt];
        error
            .sqlite_error_code()
            .is_some_and(|code| damage.contains(&code))
    }

    fn kind(&self) -> io::ErrorKind {
        match self {
            Self::Io(error) => error.kind(),
            Self::Sql(error) => match error.sqlite_error_code() {
                Some(ErrorCode::DiskFull) => io::ErrorKind::StorageFull,
                Some(ErrorCode::ReadOnly) => io::ErrorKind::ReadOnlyFilesystem,
                Some(ErrorCode::PermissionDenied) => io::ErrorKind::PermissionDenied,
                Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => {
                    io::ErrorKind::ResourceBusy
                }
                _ => io::ErrorKind::Other,
            },
        }
    }

    fn words(&self) -> String {
        match self {
            Self::Io(error) => error.to_string(),
            Self::Sql(error) => error.to_string(),
        }
    }
}

pub type Answer<T> = Result<T, Fault>;

pub struct Store {
    path: PathBuf,
    db: Option<Connection>,
    pruned: i64,
    /// Where a history that Splat could not read is now.
    pub aside: Option<PathBuf>,
}

impl Store {
    /// The file comes with the first version.
    pub fn at(path: PathBuf) -> Self {
        Self {
            path,
            db: None,
            pruned: i64::MIN,
            aside: None,
        }
    }

    pub fn fault(&self, act: Act, fault: &Fault) -> FileFault {
        let error = io::Error::new(fault.kind(), fault.words());
        FileFault::of(act, &self.path, &error)
    }

    /// Run on the open file. A damaged one moves aside for a new history, and a fault closes the
    /// file, so the next call opens it again.
    pub fn with<T>(&mut self, act: impl Fn(&mut Connection) -> Answer<T>) -> Answer<T> {
        for again in [true, false] {
            let opened = match self.db.take() {
                Some(db) => Ok(db),
                None => connect(&self.path),
            };
            let done = opened.and_then(|mut db| act(&mut db).map(|answer| (db, answer)));
            match done {
                Ok((db, answer)) => {
                    self.db = Some(db);
                    return Ok(answer);
                }
                Err(fault) if again && fault.damaged() => {
                    self.aside = Some(move_aside(&self.path)?);
                }
                Err(fault) => return Err(fault),
            }
        }
        unreachable!("the second pass answers")
    }

    /// All of the versions, or none.
    pub fn keep(&mut self, rows: &[Row<'_>], at: i64) -> Answer<()> {
        let prune = at - self.pruned.max(0) >= DAY;
        self.with(|db| {
            let act = db.transaction()?;
            if prune {
                let oldest = at - DAYS * DAY;
                act.execute("DELETE FROM version WHERE at < ?1", [oldest])?;
                act.execute("DELETE FROM piece WHERE day < ?1", [oldest / DAY])?;
            }
            for row in rows {
                row.keep(&act, at)?;
            }
            Ok(act.commit()?)
        })?;
        if prune {
            self.pruned = at;
        }
        Ok(())
    }

    /// The versions of a file go with it to its new name. Another note had the old name before, and
    /// its versions stay there.
    pub fn moved(&mut self, from: &Path, to: &Path, note: &str) -> Answer<()> {
        if self.db.is_none() && !self.path.try_exists()? {
            return Ok(());
        }
        self.with(|db| {
            let (from, to) = (from.to_string_lossy(), to.to_string_lossy());
            let act = db.transaction()?;
            // The same words can be at the new name. The later version of the two stays.
            act.execute(
                "DELETE FROM version AS old WHERE path = ?1 AND note IN ('', ?3) AND EXISTS(
                     SELECT 1 FROM version AS twin WHERE twin.path = ?2 AND twin.draft = old.draft
                     AND twin.note = old.note AND twin.print = old.print AND twin.at >= old.at)",
                params![from, to, note],
            )?;
            act.execute(
                "UPDATE OR REPLACE version SET path = ?2 WHERE path = ?1 AND note IN ('', ?3)",
                params![from, to, note],
            )?;
            Ok(act.commit()?)
        })
    }
}

/// This writes, because a file on a full disk still reads.
pub fn ready(db: &mut Connection) -> Answer<()> {
    let act = db.transaction()?;
    act.pragma_update(None, "user_version", 1)?;
    Ok(act.commit()?)
}

/// Another view of the same file, so that a save does not wait for a search.
pub fn apart<T>(path: &Path, act: impl Fn(&Connection) -> Answer<T>) -> Answer<T> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(path, flags)?;
    db.busy_timeout(Duration::from_secs(2))?;
    act(&db)
}

/// The versions that the question asks for. Another note can have the same path before or
/// after this one.
pub fn list(db: &Connection, ask: &Ask<'_>, now: i64) -> Answer<Vec<Version>> {
    let (path, note) = ask
        .file
        .as_ref()
        .map_or_else(Default::default, |((path, _), note)| {
            (path.to_string_lossy(), note.as_str())
        });
    let mut find = db.prepare_cached(
        "SELECT id, at, path, draft, note, why, size, line, removed, print FROM version
         WHERE at >= ?1 AND (?2 = ''
             OR (path = ?2 AND (?3 = '' OR note IN ('', ?3)))
             OR (note = ?3 AND note != ''))
         ORDER BY at DESC, id DESC",
    )?;
    let mut rows = find.query(params![now - DAYS * DAY, path, note])?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        if let Some(((file, same), _)) = ask.file {
            let other = Path::new(text(row, 2)?);
            if other != file && !same(other) {
                continue;
            }
        }
        let (line, mark) = match ask.find {
            None => (row.get(7)?, 0..0),
            Some(find) => match find(text(row, 2)?, text(row, 8)?) {
                None => continue,
                Some((None, _)) => (row.get(7)?, 0..0),
                Some((Some(line), mark)) => (line, mark),
            },
        };
        found.push(Version {
            id: Id {
                row: row.get(0)?,
                print: row.get(9)?,
            },
            at: row.get(1)?,
            path: PathBuf::from(row.get::<_, String>(2)?),
            draft: row.get(3)?,
            note: Uuid::try_parse(text(row, 4)?).ok(),
            why: match row.get(5)? {
                0 => Why::Replaced,
                _ => Why::Deleted,
            },
            size: row.get::<_, i64>(6)?.unsigned_abs(),
            line,
            mark,
        });
    }
    Ok(found)
}

fn text<'a>(row: &'a rusqlite::Row<'_>, at: usize) -> rusqlite::Result<&'a str> {
    Ok(row.get_ref(at)?.as_str()?)
}

pub fn bytes(db: &Connection, id: Id) -> Answer<Vec<u8>> {
    let which = "id = ?1 AND print = ?2";
    let found = bytes_of(db, which, params![id.row, id.print], &HashMap::new())?;
    let found = found.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    Ok(found.1)
}

/// A version to keep.
pub struct Row<'a> {
    pub path: &'a Path,
    pub draft: Cow<'a, str>,
    /// The id of a note, or nothing.
    pub note: String,
    pub why: Why,
    pub bytes: Cow<'a, [u8]>,
    pub removed: String,
}

impl Row<'_> {
    fn keep(&self, act: &Transaction<'_>, at: i64) -> Answer<()> {
        let path = self.path.to_string_lossy();
        // The DM only typed more since the last version of this note. This one has all of its words.
        let last = "id = (SELECT id FROM version WHERE path = ?1 AND draft = ?2
                    AND note IN ('', ?3) ORDER BY at DESC, id DESC LIMIT 1)";
        let pieces: Vec<_> = pieces(&self.bytes)
            .into_iter()
            .map(|piece| (print_of(piece), piece))
            .collect();
        let have = pieces.iter().map(|(name, piece)| (&name[..NAME], *piece));
        let have = have.collect();
        let last = match bytes_of(act, last, params![path, self.draft, self.note], &have) {
            // It lost a piece. It stays for the lines that it names.
            Err(Fault::Io(_)) => None,
            last => last?,
        };
        if let Some((id, last)) = last
            && lost(&last, Some(&self.bytes), is_json(self.path)).is_none()
        {
            act.execute("DELETE FROM version WHERE id = ?1", [id])?;
        }
        let mut names = Vec::new();
        // A piece is as young as the youngest version that has it. These bytes repair a damaged one.
        let mut put = act.prepare_cached(
            "INSERT INTO piece(hash, day, bytes) VALUES(?1, ?2, ?3)
             ON CONFLICT(hash) DO UPDATE SET day = max(day, excluded.day), bytes = excluded.bytes
             WHERE day < excluded.day OR bytes != excluded.bytes",
        )?;
        for (name, piece) in &pieces {
            let name = &name[..NAME];
            put.execute(params![name, at / DAY, piece])?;
            names.extend_from_slice(name);
        }
        let mut put = act.prepare_cached(
            "INSERT INTO version(at, path, draft, note, why, size, print, line, pieces, removed)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(path, draft, note, print) DO UPDATE SET at = excluded.at,
             why = excluded.why, line = excluded.line, pieces = excluded.pieces,
             removed = excluded.removed",
        )?;
        put.execute(params![
            at,
            path,
            self.draft,
            self.note,
            self.why as i64,
            self.bytes.len() as i64,
            print_of(&self.bytes),
            line(&self.removed),
            names,
            self.removed
        ])?;
        Ok(())
    }
}

/// The version that `which` names, from the pieces at hand in `have` and from the file. A piece that
/// is gone or damaged is a fault.
fn bytes_of(
    db: &Connection,
    which: &str,
    given: &[&dyn rusqlite::ToSql],
    have: &HashMap<&[u8], &[u8]>,
) -> Answer<Option<(i64, Vec<u8>)>> {
    let find = format!("SELECT id, pieces, print FROM version WHERE {which}");
    let mut find = db.prepare_cached(&find)?;
    let found = find.query_row(given, |row| {
        Ok((
            row.get(0)?,
            row.get::<_, Vec<u8>>(1)?,
            row.get::<_, [u8; 32]>(2)?,
        ))
    });
    let Some((id, names, print)) = found.optional()? else {
        return Ok(None);
    };
    let mut piece = db.prepare_cached("SELECT bytes FROM piece WHERE hash = ?1")?;
    let mut bytes = Vec::new();
    for name in names.chunks(NAME) {
        if let Some(piece) = have.get(name) {
            bytes.extend_from_slice(piece);
            continue;
        }
        let piece = piece.query_row([name], |row| row.get::<_, Vec<u8>>(0));
        bytes.extend(piece.optional()?.into_iter().flatten());
    }
    match print_of(&bytes) == print {
        true => Ok(Some((id, bytes))),
        false => Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
    }
}

/// The file holds private notes, so only this user reads it. SQLite gives its other files the same
/// permissions.
#[allow(
    clippy::disallowed_methods,
    reason = "the history is in the user config folder, outside every campaign"
)]
fn connect(path: &Path) -> Answer<Connection> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut private = fs::OpenOptions::new();
    private.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut private, 0o600);
    private.open(path)?;
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(2))?;
    // A version is on the disk before its words leave the campaign. A kill of Splat or of the
    // computer cannot take it.
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "synchronous", "FULL")?;
    // Words that are 30 days old leave this file, too.
    db.pragma_update(None, "secure_delete", true)?;
    db.execute_batch(TABLES)?;
    Ok(db)
}

#[allow(
    clippy::disallowed_methods,
    reason = "the history is in the user config folder, outside every campaign"
)]
fn move_aside(path: &Path) -> io::Result<PathBuf> {
    let free = (1..).map(|n| path.with_file_name(format!("history-damaged-{n}.sqlite")));
    let aside = free
        .into_iter()
        .find(|path| !path.exists())
        .expect("a free name");
    fs::rename(path, &aside)?;
    for end in ["-wal", "-shm"] {
        let with = |path: &Path| PathBuf::from(format!("{}{end}", path.display()));
        let _ = fs::rename(with(path), with(&aside));
    }
    Ok(aside)
}
