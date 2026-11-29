# Package Apply as one recoverable operation (issue #953)

You build this design. Read the issue first: `gh issue view 953`. The three review reports of the
failed repair attempts are in this folder (`1-first-review.md`, `2-recheck.md`, `3-recheck.md`); the
attempt itself is on the branch `origin/gpui/apply-writer-wip`. Do NOT port that attempt. It patched
cases one by one and each round made another state worse. Use it only as a source of fixtures and
test ideas.

Files: `crates/character/src/character/campaign_package.rs` (the writer: `check`, `apply`, `retire`,
`route`, `Manifest`), `crates/character/src/character/campaign.rs` (the sheet writer:
`publish_once`), `src/campaign_content.rs` and `src/campaign_content/view.rs` (the page model:
`start_check`, `finish_check`, `apply_changes`, `review`, `applied_words`),
`src/gui/pages/campaigns/packages.rs` and `tests.rs` (the page).

## The idea

Apply has three phases. Everything that can refuse, refuses in phase 1, before any write.

1. **Plan** (reads only). A fresh check, the new routes in memory, and a dry run of every sheet save
   against those routes.
2. **Commit** (one atomic write). The new routes AND a record of each move go into
   `Campaign Package/Package.md` in one replace, guarded by the bytes that were read. This is the
   only commit point. The record is the journal. It is in the same file as the routes, so the routes
   and the journal can never disagree.
3. **Finish** (idempotent, can run again any number of times). Save each sheet that owes a save,
   then archive what the move left unused, then delete the record.

A failure or a crash after the commit leaves the record in the manifest. The next check reads it and
shows ONE row for that move: "finish". It shows no other row for the routes and notes the record
names. There is no "undo" in this change (see Out of scope).

## Invariants (state these in the module doc; the fault sweep below proves them)

- **I1 Approval.** Apply writes for a choice only when a fresh check, made under the save lock from
  the same manifest bytes the commit replaces, gives a proposal EQUAL to the reviewed one (every
  field, with the private identity below). Otherwise the choice is `Stale` and nothing is written
  for it.
- **I2 One commit point.** Before the commit, the only writes are additions to package notes (the
  D&D Beyond ID, missing fields), each one guarded by the bytes read and each one named in the
  result. All route changes and all move records of one Apply reach the disk in one replace.
- **I3 A committed move is never lost.** Its record stays in the manifest until (a) every sheet it
  names was saved after the commit, or that sheet's file is gone, and (b) its clean-up ran.
- **I4 The check does not work against a record.** For a key, route or note that a record names, the
  check gives the Finish row only: no removal, no other move.
- **I5 A removal acts on the reviewed file.** A relative path and an id. The id is checked on the
  bytes that are archived. The archive exists before the file leaves its path.
- **I6 The result is what happened.** An outcome says "done" only after its last write returned Ok.

## Data

### The record (journal), in the manifest

A second frontmatter field of `Package.md` beside `splat_import_routes`:
`splat_import_moves: { <moved key>: Moving }`. Absent when empty. `Manifest` reads and writes both
fields in one `patch_model` call. `route()` (the sheet save) patches only the routes onto the bytes
it read, so it keeps the moves field as it is; add a test for that.

```rust
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Moving {
    /// The key the old route is under: the moved key itself, or a campaign note's hash key.
    from_key: String,
    /// The old route's entry and package (None: the campaign package).
    from_id: Uuid,
    from_package: Option<Uuid>,
    /// The campaign note that held the definition, when the old place was the campaign package:
    /// its path inside the campaign. It is archived at the end if nothing uses it then.
    note: Option<String>,
    /// The sheets (creature ids) that carried this definition at the commit and were not saved since.
    owed: Vec<Uuid>,
}
```

The new route is `routes[key]` itself. Use serde derive (no hand parsing).

### Proposal identity

`Proposal` gets a private field `op: Op` (derive `PartialEq, Eq`), filled by `check`:

```rust
enum Op {
    ToPackage { from: Held, to: Target, note: Option<NoteFile> },
    ToCampaign { from: Held, to_id: Uuid },
    Forget { route: Option<Held>, note: Option<NoteFile> },   // also the unrouted and holding rows
    Finish,
}
struct Held { key: String, id: Uuid, package: Option<Uuid> }      // the route as it is now
struct Target { package: Uuid, entry: Uuid, path: PathBuf }       // owner, entry, file
struct NoteFile { path: String, id: Uuid }                        // path inside the campaign
```

`Move` gets `Finish { waiting: Vec<String> }` (the names of the sheets that owe a save; empty means
only the clean-up is left). The UI sends the reviewed `Proposal` values to Apply, not keys
(`apply_changes` → `start_check(…, Option<Vec<Proposal>>)`).

Equality for Apply: a reviewed proposal runs when the fresh list has one with the same key that is
`==` to it and not blocked. One exception: a `Finish` row runs when the fresh list has an unblocked
`Finish` for the same key (finishing is always safe, and `waiting` may have shrunk).

If other code or tests build a `Proposal` by hand, give them a `#[cfg(any(test, feature =
"test-support"))]` constructor; keep `op` private.

## `check`

Split it: `pub fn check(campaign, destinations, records)` reads the manifest and calls an inner
`check_with(&Manifest, …)` that Apply also calls under the lock.

1. For each record `(key, moving)`: one proposal, `change: Move::Finish { waiting }`, name and kind
   from `routes[key]`. `waiting` = names of the owed sheets that still have a file (by creature id in
   the directory read). `blocked` = the first owed sheet that cannot be saved now:
   no cached record → "{sheet} has no saved D&D Beyond data. Read the sheet first."; else the error
   of the sheet's dry run (below) → "{sheet}: {error}". Collect `busy`: the keys `key` and
   `from_key`, the ids `routes[key].id` and `from_id`.
2. The existing loops skip every route whose key or id is busy, every `ToPackage` source that is
   busy, and every unrouted note whose id is busy (I4).
3. **A removal names one file.** Where the check now takes `entries.iter().find(|e| e.id == id)`:
   collect all entries with that id. One → `NoteFile` with its path. More than one → the row is
   blocked: "{n} notes have this identity: {paths}. Keep one." (Fixes: a backup copy with the same id
   in another folder was archived in place of the reviewed file.)
4. **Left-over holding files.** For each `*.md.splat-retiring` file under `Campaign Package/`: a row
   with key `retiring:{relative path}`, `Move::Forget`, `Op::Forget { route: None, note: Some(that
   path, nil id) }`. The page words it as a removal that stopped half way (see Words).
5. Fill `op` for every proposal. `Target.path` and `Target.package` come from the destination found.

The check still changes nothing.

## The sheet writer (`campaign.rs`)

1. Split `publish_once` at its natural seam (line 270/271 today): `plan(…) -> Plan` does every read
   and every refusal; `write(plan, …) -> bool` does the guarded writes. `publish_once` = take the
   save lock, plan, write. No behaviour change for an ordinary save.
2. `route()` takes `planned: Option<&Manifest>`: `Some` uses that manifest in place of reading the
   file. `plan` passes it through. **Dry run:** `EntitySnapshot::can_follow(campaign, destinations,
   &Manifest) -> Result<(), CampaignCopyError>` = `plan` with the planned manifest, result dropped.
   The caller holds the save lock (the lock is not re-entrant, so the dry run must not take it).
3. **Apply's saves are narrow.** A save started by Apply (a `Scope::Apply { shared: &BTreeSet<PathBuf> }`
   parameter; an ordinary save is `Scope::Refresh`) (a) writes a package note only when its path is in
   `shared` (the targets of this Apply's moves), and (b) plans the former-file clean-up as always
   (same refusals) but does not carry it out. The next ordinary refresh does both. (Fixes: Apply's
   sheet save changed notes that had no review row.)
4. **A save pays what the sheet owes.** At the end of a successful `write` (after the path record),
   if the manifest that `route()` read names this sheet in any `owed` list, call
   `campaign_package::followed(campaign, sheet_id)` (lock already held): read the manifest, remove
   the id from every `owed`, replace guarded by the bytes read. A failure here does not fail the
   save: the record stays and the next Finish saves again (an unchanged sheet is not rewritten) and
   pays then. So ANY successful save of the sheet after the commit pays: Apply's own, a refresh from
   Party, Replace.

## `apply`

```rust
pub fn apply(campaign, destinations, records, reviewed: &[Proposal]) -> Applied
pub struct Applied { pub lines: Vec<Line> }
pub struct Line { pub proposal: Proposal, pub outcome: Outcome }
pub enum Outcome {
    /// The move is complete. `archived`: where the old campaign note went. `kept`: why it stays.
    Moved { archived: Option<PathBuf>, kept: Option<String> },
    /// The routes changed and the record is still in the manifest: these sheets owe a save (empty:
    /// only the clean-up is left). The review lists it until it is finished.
    Unfinished { waiting: Vec<String>, error: String },
    /// The note is archived (when there was one) and the route is gone (when there was one).
    Removed { archived: Option<PathBuf> },
    /// It changed after the review. Nothing was written for it.
    Stale,
    /// Not done, and why. `added`: a package note that took the ID or fields before the stop.
    /// `archived`: a note that was archived although its route could not be removed.
    NotDone { reason: String, added: Option<PathBuf>, archived: Option<PathBuf> },
}
```

Every reviewed proposal gets exactly one line. No bare `Err` after the first write.

Steps:

1. Take the save lock. Read the manifest. `check_with` on it. Sort the reviewed proposals into
   `go` and `Stale` (I1). A read failure here: every line `NotDone(error)`.
2. **Plan the moves.** For each move in `go`:
   - `all` = the sheets that must follow: cached records that have a content note whose `sources`
     contain the key AND that have a creature file with their id in the campaign now. (Do not save
     a sheet that has no file: that would create one.)
   - `ToPackage`: compute the package-note write with `package_write`, which now also takes the
     expected entry id and refuses another occupant at that path. An error refuses this move:
     `NotDone(reason)`.
   - Put the new route and `Moving { …, owed: all }` into a planned copy of the manifest.
3. **Dry run.** For every sheet in the union of `all`: `can_follow(…, &planned)`. A sheet that
   fails refuses every move that names it: `NotDone("{sheet}: {error}")`. Take those moves out of
   the plan and run the dry run again for the moves left, until none fails. Nothing is written yet.
4. **Package notes.** Write each planned package-note change with `replace` (guarded by the bytes
   read). A failure here stops before the commit: every move left is `NotDone { reason, added }`,
   where `added` names its note if that one was already written.
5. **Commit.** One `replace` of `Package.md`, guarded by `manifest.previous`. A failure: every move
   left is `NotDone { reason, added }`. Release the lock.
6. **Finish** the committed moves and the reviewed `Finish` rows, with one function:
   - Each owed sheet once (not once per move): no creature file with that id and a directory read
     with no errors → pay for it (`followed`); no cached record → error "… has no saved D&D Beyond
     data. Read the sheet first."; else the narrow save. A failed save is that sheet's error.
   - Take the lock, read the manifest again. A move whose `owed` is not empty: `Unfinished {
     waiting, error }`. A move whose `owed` is empty: clean up. Read the directory and the used
     ids. If the old place was a campaign note (`note` is Some): directory read errors → keep it
     ("{path} cannot be read, so Splat cannot tell whether it uses this."); still used → keep it
     ("{name} still uses it."); else `retire(path, from_id)`. A retire I/O error → `Unfinished {
     waiting: [], error }` and the record stays. Else, when `from_key != key`, the route
     `routes[from_key]` still has `from_id`, and nothing uses that id: remove that route. Remove
     the record. Outcome `Moved { archived, kept }`.
   - One guarded manifest replace for all clean-ups. If it fails: those moves are `Unfinished {
     waiting: [], error }` (their records are still on disk; a second Finish finds the note already
     gone, which is fine, and removes route and record).
   - A campaign note that is already gone at clean-up counts as archived before (no error).
7. **Removals** (`Forget` rows), after the finishes, from one fresh directory read: read errors →
   `NotDone`; used again → `NotDone("{name} is used again.")`; the note, when the row has one →
   `retire(path, id)` (kept → `NotDone(reason)`); the route, when the row has one and
   `routes[key]` still has the reviewed id and package → removed. One guarded manifest replace for
   all route removals; if it fails, those lines are `NotDone { reason, archived }`. Each route key is
   handled on its own (two approved keys that point at one entry both go); one file is archived once
   (remember the paths archived in this Apply). A `retiring:` row: archive the holding file's bytes
   beside its note path, then remove the holding file.
8. **Delete** the loop in today's `apply` that puts every route with a moved source into `leaving`
   (lines 1065–1074). Clean-up acts only for the moves of this Apply and the reviewed rows. An old
   route left by an earlier failure is offered by the check as its own removal row.

## `retire(path, id) -> Result<Retired, String>`; `enum Retired { Archived(PathBuf), Kept(String) }`

Archive first, so a note's only copy is never the holding file:

1. A left-over holding file for this path: archive its bytes (`archive_copy`), remove it.
2. Read the note. Not intact → `Kept("It has local edits.")`. Personal notes → `Kept("It has
   personal notes.")`. Its generated part does not parse to `id` → `Kept("Another note is at its
   path.")`.
3. `archive_copy(path, text)`: the archive now holds the reviewed bytes.
4. Rename the note to the holding name. Read the holding file.
5. Same bytes: remove the holding file → `Archived(archive)`. If only that removal fails, still
   return `Archived`: the left-over shows as a `retiring:` row.
6. Other bytes (an editor saved between 2 and 4): put them back without overwriting (hard link to
   the note path, then remove the holding file); if the path is taken, archive the held bytes
   beside it and remove the holding file. → `Kept("It changed during the removal.")`.

## The page

- `Checked.applied: Option<Result<Applied, String>>`. `Err` only when the cached records cannot be
  loaded (as today, shown as today).
- `Payload::Applied` holds the report. It is a kept page result, as the count is today, so the
  page's automatic reload does not clear it. The page asks for that reload after every Apply
  report on a clean page (the lists changed).
- No recovery advice lives only in the footer: the unfinished move is a row of the review, read
  from the disk at every check, in every later session.

### Words (plain English, short active sentences; build them the way `applied_words` does, with the
design system's sentence types; keep to `docs/design-system.md` and the word lints)

Review rows:
- Finish with sheets waiting: `{name} ({kind}): finish its move; {names} must be saved again`
- Finish with none waiting: `{name} ({kind}): finish its move; the old note goes to an archive`
- Holding row: `{file name}: finish its removal; a removal stopped half way`
- The other rows keep their words.

Result, one sentence per kind of outcome that occurred, in this order:
- done: `{N changes} applied.` and, only when at least one archive was made, `The old notes are
  archived beside their paths.` (singular for one, as today). Count `Moved` and `Removed` only.
- kept old note: `{name} moved. Its old note stays: {reason}`
- unfinished: `{name} moved, but {names} did not follow: {error} The changes list keeps it until
  it is finished.` With no sheets waiting: `{name} moved, but its old note is not archived yet:
  {error} …`
- stale: `{N changes} changed after the review and were not applied.`
- not done: `{name} was not changed: {reason}` and, when a package note took something:
  `{note file} took its D&D Beyond ID.`; when a note was archived but the route stayed:
  `Its note is archived at {path}.`
Do not say "the list shows it again" (it may not), and never count a line as applied that is not
`Moved` or `Removed`.

## Proof: a fault sweep (this replaces case-by-case tests of failure states)

1. Every write of the two files goes through a few helpers in one small module (replace a file
   guarded or not, create without overwrite, rename, remove, hard link). Each helper first calls a
   fault point. In test builds a thread-local counter makes the Nth fault point either return an
   error (an I/O failure) or panic (the process died there). In other builds it is nothing.
   Add a test that reads the two source files (`include_str!`) and fails when a raw write call
   (`.persist(`, `persist_noclobber(`, `fs::rename(`, `fs::remove_file(`, `fs::write(`,
   `fs::hard_link(`) stands outside the helper module.
2. One fixture, built in a temp folder: a package; sheets A and B; choices of every kind in one
   Apply: a move to a package note for a definition both sheets carry, a move back to the campaign
   package for a definition one sheet carries, a removal with a route and a note, a removal of an
   unrouted note, and one row the DM left unticked that must stay as it is.
3. Run Apply once with no fault and keep the final tree: this is the goal.
4. For N = 0, 1, 2, … until an Apply ends with no fault hit, and for both fault kinds: copy the
   fixture, run Apply with the fault at N (catch the unwind), then assert, on the disk:
   - **S1** every sheet parses and every id it requires is the id of a note that exists (no sheet
     points at nothing);
   - **S2** `check` succeeds; no proposal is a removal or a move of a key, route or note that a
     record names; every record has its Finish row; the unticked row is still there, unchanged;
   - **S3** no bytes are lost: each file that existed before holds its old bytes or the goal's
     bytes, or is absent with its old bytes in an archive or a holding file beside it;
   - **S4** for the error kind, every `Line` agrees with the disk (a `Moved` line has no record; an
     `Unfinished` line has its record; a `Removed` line's file is gone and its archive holds the
     bytes; `NotDone`/`Stale` lines changed no route);
   - **S5** convergence: repeat "check, then Apply every unblocked row except the unticked one" at
     most 3 times with no fault; the tree is then the goal: the same `.md` files with the same
     bytes, no record, no holding file, and the same archived contents (compare archives by note
     path and bytes, not by archive number).
   Say in the PR how many fault points the sweep visited. See the sweep fail (AGENTS.md: a proof
   must be able to fail) with each of these broken in turn: the commit written without the record;
   the check not skipping busy routes; retire renaming before it archives; a save not paying.
5. Add focused tests only for what the sweep cannot reach: approval (I1: the same key now matches
   another note, package or file → `Stale`, nothing written); the two-files-one-id block; a sheet
   that fails its dry run refuses its moves and writes nothing at all (compare the whole tree); a
   refresh from outside Apply pays an owed sheet; an owed sheet whose file is gone; `route()` keeps
   the moves field. Extend existing tests where the setup is the same (`a_failed_apply_can_run_again`,
   `an_existing_note_waits_for_review_then_moves_when_applied`, the retire tests,
   `packages_review_and_apply` in the page tests) before adding new ones.
6. Page tests (extend `src/gui/pages/campaigns/tests.rs`): a Finish row is drawn with its words; a
   blocked Finish row shows its reason and cannot be ticked; the result words for a mixed report
   (applied, stale, unfinished, not done) are drawn and stay after the automatic reload; Apply on
   the Finish row finishes it.

## Out of scope (say so in the PR; do not build)

- "Undo" of a committed move. With the dry run, a move fails after its commit only on an I/O fault
  or an outside edit inside the Apply; finishing is the recovery. The record keeps the old route,
  so an undo can be added later.
- The short window between a guarded read and its replace (an outside editor saving in between).
- The sheet writer's own occupant and path-record rules for an ordinary refresh.

## Working rules

- Branch `apply-journal` from the commit you start on. Commit as you go; do not push; do not open a
  PR. The lead does both.
- Build and test through `cargo.sh <cargo args>` from
  your worktree, with `GPUI_PORT_REMOTE_SLOTS=0` set (it runs cargo in the devenv shell with this
  worktree's own `target`; the first build is a full build). Keep build output out of `/tmp`.
  Never copy a `target` folder.
- Before you report: `cargo.sh fmt --all --check`; both Clippy forms
  (`clippy --workspace --all-targets -- -D warnings`, `clippy --workspace --lib --bins -- -D warnings`);
  `cargo.sh test -p splat-character` (or the crate's real name) for the writer; the page tests you
  touched (`cargo.sh test -p splat --lib campaign` and the `gui::pages::campaigns` tests). The lead
  runs the whole gate.
- AGENTS.md applies: red runs for every new check (say which line you broke and which assertion
  failed), no weaker gate, tokens and kit parts for any UI, no raised lint count without a reason.
- No book text from the vault in code, tests or commits: use SRD or invented names.
- Commit messages end with: `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`
- If a part of this design does not hold against the code, stop and report what you found and what
  you propose. Do not patch around it.
- Report at the end: commits, what each invariant's proof is, the red runs, the sweep's fault-point
  count, every place you left the design, and known gaps.
