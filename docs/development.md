# Development

## Set up the development shell

Install Nix and devenv, then run `devenv shell`. If you use direnv, run
`direnv allow` once. To launch the app, follow [Start Splat](../README.md#start-splat).

`devenv.lock` pins the shell inputs. The shell uses Rust 1.100.0. GPUI's macros need
`str::trim_prefix`, which first shipped in this version.
`Cargo.lock` pins the application dependencies. The Linux shell provides the libraries that GPUI needs:
fontconfig, FreeType, xkbcommon, Wayland, xcb and the Vulkan loader. It uses Nix Mesa for Vulkan and EGL,
so the app can start on other Linux distributions. For scripts and reviews, the shell provides Python with
Pillow, numpy and PyYAML, ImageMagick, ffmpeg and tokei.

Enter the shell before running Cargo, including `cargo metadata`. Nix checks the official
GPUI crate and the pinned GPUI Kit archive against their SHA-256 hashes and links the patched copies
under `.devenv/`. The [GPUI patch](../nix/gpui.patch) lets a highlight set a font family,
exposes the headless platform callbacks below and lets a test window attach a renderer
before its first screenshot. A list shares the storage for rows with no measurement, height estimate
or focus handle. Each measured row keeps its own height. A list made with `ListState::new_with_height_hint`
reuses the initial height estimates on resize until a reset or splice changes its rows. The later presses of a
double click act only on the element that took the first press. A press that moves up to 4 px is a click and not a
drag, and Splat reads that distance as `gpui::DRAG_THRESHOLD`. A file from another program counts as a
move of the pointer, so a drop directly after a key reaches its target. When a menu or field takes
focus while the window draws, the screen reader follows it. Only one node can report focus
for the same keyboard owner. The [GPUI Kit patch](../nix/gpui-base.patch)
uses those same families when it measures line breaks. It also exposes Kit's word, line, drag
and caret functions so the note editor can use them across blocks. It keeps clicks and drags in a
text area on whole character boundaries. It lets the editor update a range of plain text without adding
a second Undo step or measuring unchanged lines again. In a text area that grows to fit the note, it
draws the rows in view and keeps the caret and its neighbours ready for the arrow keys. It passes a
field’s warning to the accessible description of its input. The patch also resolves the icon directory
to its Nix store path so a copied build can find it after the seed worktree is gone.
Remove each change when a release includes it.

When you change a patched GPUI or Kit crate, increment its `+splat.N` suffix in the patch and in
`Cargo.lock`. Cargo can reuse the old build because the Nix store gives both copies the same
file times and the path under `.devenv/` stays the same.

## Check a change

Use [responsibility and data integrity](data-integrity.md) to choose what to test and where.

Use the [dependency trace in AGENTS.md](../AGENTS.md#choose-code-checks) to
select checks for the proposed merge source. For prose with no effect on code
or its inputs, review the text, links and commands as applicable.

For a stack or trial merge, [schedule full checks](../AGENTS.md#schedule-full-checks) in merge order.

| Affected domain | Checks |
| --- | --- |
| Rust code in the app or workspace crates | Run formatting, Clippy and the tests for the affected packages. Include the callers that the trace reaches. |
| App workflows, UI, rendering or captures | Use [focused GUI tests](#gui-tests) while editing. Before review, run the full GUI suite once on the proposed merge source and review the affected captures in `artifacts/screenshots/gpui/`. |
| Scripts and command-line tools | Run the affected tests and exercise the changed command through its normal entry point. Check arguments, output, exit codes and file changes that callers depend on. |
| Generators, schemas and bundled content | Run the relevant generator or verifier, compare the outputs and test the readers the trace reaches. See [SRD conversion checks](srd-definitions.md#reproduce-and-verify). |
| Build, shell and test setup | Run the changed build, shell or check through its normal entry point. Follow any effect on its users. Use `devenv test` for the devenv setup. |

For a package-level Rust check, substitute the affected package name for
`splat-content` in the Clippy and test commands.

```sh
devenv shell -- cargo fmt --all --check
devenv shell -- cargo clippy --locked -p splat-content --all-targets -- -D warnings
devenv shell -- cargo test --locked -p splat-content
```

`devenv shell -- check` runs formatting and Clippy for the workspace.
In the Linux shell, `cargo fmt` at the root with only `--all` or `--check` runs `scripts/fast_fmt.py`. It gives
rustfmt each file on its own and skips the files that already passed (`.devenv/formatted.json`). Other options
and folders run Cargo's formatter. Test the script with `devenv shell -- python3 scripts/test_fast_fmt.py`.
The design lint reads Rust sources across packages, including GUI tests.
For a focused check of those rules, run `devenv shell -- cargo test --locked -p splat-design --lib`.
When checks overlap, run the widest one you need. An unfiltered
`devenv shell -- cargo test --locked -p splat -p splat-gui-kit`,
`devenv shell -- cargo test --locked --workspace`
or `devenv test` already runs the full GUI suite and writes its captures. A successful run
on the same source covers `devenv shell -- gui-test` too. If only the GUI suite is needed,
use `devenv shell -- gui-test`.

A script may change files that the app embeds through `crates/assets`,
even when the app has no import of that script. Follow the generated files
to their readers. To stop at that boundary, show that the build and readers
get equivalent inputs and behavior, including metadata they use. File extensions
do not tell you the scope. For example, the tracker tests load
`docs/design/world-examples/heralds-tournament.md` as a fixture.

GPUI turns on serde_json's `preserve_order` in every build that includes it (the app, `--workspace`
tests). There a `serde_json::Map` keeps insertion order and does not sort its keys. A build of one crate
without GPUI (`cargo test -p splat-character`) still sorts. So a test of order must run in a build with
GPUI. Code that iterates a map, compares key lists, hashes serialized bytes or writes a map to a file, and
needs an order, sorts the map itself (`Value::sort_all_objects` or `Map::sort_keys`). Map equality does not
change. These already sort: `content::contracts::fingerprint`, D&D Beyond snapshots on read
(`character::Source`), D&D Beyond pins (`character::pin`), importer notes (`rules::written`), campaign
package keys, coverage metadata and combat sync writes.

### Check test predictions in shadow mode

From the root, run a whole package twice on one worker, or replace `--package splat-canvas`
with `--workspace`. Omit `--twice` for one pass. The helper always runs the full locked Cargo
test command. Keep all required checks and capture reviews.

```sh
devenv shell -- python3 scripts/verification.py --package splat-canvas --twice
devenv shell -- python3 scripts/test_verification.py
```

For each native test executable, Cargo's runner prints SHA-256 fingerprints and a prediction.
The key covers the executable bytes (including compiled dependencies and generated code),
command, paths, Cargo and rustc versions, host and test environment. It includes the working
files on the worker, including manifests, shell settings, fixtures, licences, docs and assets.
The key includes all Rust sources by default. This covers the design lint and tests that
start another workspace program. The runner also hashes each program identified by
`CARGO_BIN_EXE_` in the compiler dependency file. Missing or ambiguous evidence gives
no prediction. Only Canvas uses the executable for ordinary Rust module changes. Its tests
read temporary notes and do not launch another workspace program. Build scripts and
fixtures count in both cases. Git history, unrelated build outputs and local secrets stay out.
Offload's transfer list checks for missing files. Only digests of environment values are reported.

A prediction never skips a test. Compare `PREDICT PASS` with the fresh `--list` count and
fingerprint and the names that passed. A changed inventory or failed prediction invalidates
the receipt and fails the command. Missing or corrupt evidence gives a miss. The runner saves
only complete, unfiltered, nonempty successes under `target/verification` after Cargo succeeds
and the inputs stay stable. Ignored or unrecognized cases give no receipt for that executable.
Doctests still run under Cargo, outside the predictions. No eligible executable means no proof
and a nonzero exit. The receipts are local observations. They cannot certify external services,
mutable system libraries or nondeterministic tests.

### Manual checks

Run the load benchmark on its own. It times three loads each of the built-in
Library and an editable copy. Each load must finish in under one second.
To measure a campaign instead, set `SPLAT_BENCH_SETTINGS` to its settings file.
[The benchmark](../benches/load.rs) lists the phases for `SPLAT_BENCH_PHASE`.

```sh
devenv shell -- cargo bench --locked -p splat --bench load --profile test
```

Run `devenv shell -- cargo test --locked -p splat-services --lib` for the settings and
recording tests. The live examples build in this crate so that the Sessions tests can
use simulated services without changing the examples.

Run each live check on the machine with the service. For PipeWire, name a
silent virtual source that already exists. The Codex check spends quota on
two passes over an invented transcript.

```sh
SPLAT_TEST_SOURCE=silent devenv shell -- cargo run --locked -p splat-services --example live-recording
devenv shell -- cargo run --locked -p splat-services --example live-codex
```

To export creature JSON without asking a model to review it, give the command
a new output folder and optionally one or more package folders. For a model
review, [check_creatures.py](../scripts/check_creatures.py) runs the exporter
itself. Use `--no-dump` to resume a review.

```sh
devenv shell -- cargo run --locked -p splat-content-ui --bin dump-creatures -- artifacts/screenshots/creatures
```

### Red runs

To run the new and changed tests of a branch on the old product code, commit, then use
`offload.sh slot -- devenv shell -- python3 scripts/red_on_base.py origin/main`. It says for each new check: fails,
passes, no build, not reached or not known. It names each old check that is gone or changed. It leaves out a test
when only a constant or a helper in another file changed.

Use a mutation when you want to know if a test catches one certain fault. A PR needs none.
Commit the working source. Make the fault on a scratch edit, save it with `git diff > mutant.diff`, then undo that
edit. Run one Rust test under the usual build lease. With offload use
`offload.sh slot -- scripts/red_run.py …` so the command can use this checkout's Git data.

```sh
scripts/red_run.py --patch mutant.diff --expect "a day notice writes nothing" \
  -- devenv shell -- cargo test --locked --lib -p splat-trackers -- day_marks_follow_the_campaigns_day_count
scripts/red_run.py --patch t19.diff --expect "only the line that matches" \
  --test gui::pages::trackers::tests::tracker_panel_layout \
  -- devenv shell -- gui-test tracker_panel_layout
```

The runner checks out `--head` (default `HEAD`) under `artifacts/screenshots/red/`.
It runs the clean source, applies the patch in a separate build directory, then reverses
the patch and runs the clean source again. It can copy dependencies from a warm build.
It clears the workspace outputs in each copy before use. A different Nix patch, Cargo
manifest or lockfile starts a cold build. Leave Cargo configuration and the target
directory to the runner. Each command has a 900 second
limit. Set `--timeout` in seconds to change it. Use `--keep` to retain the scratch worktree.

Use the default Rust test output. If the filter matches several tests, give the full name
with `--test`. Both clean runs must pass the same tests with the same executables. Only
the named test may fail on the changed build. Its panic must contain the words given to
`--expect`. A missing test, a compiler error or a failure elsewhere rejects the run.
On success the command prints the test, its words, the patch and the log. The log in
`artifacts/screenshots/red-<label>.log` records the host, compiler, command, commit,
patch digest, source trees, executables and exit codes. The label defaults to the patch name.

On a verified offload run the scheduler compares the input digests before the command.
The shell checks the listed files against the checkout's Cargo cache. It discards workspace
outputs if a changed input has an old timestamp or the cache lacks a record, and adds a line
with the time and the reason to `target/.splat-cleans.log`. Cargo finds a deleted file by its
name, so a build script must name each file it reads, not only the folder. Use the checkout's
default target directory. Test both checks with
`devenv shell -- python3 scripts/test_red_run.py`, and the run on the old code with `scripts/test_red_on_base.py`.

## Build layout

| Path | Contents |
| --- | --- |
| `crates/assets` | Bundled assets |
| `assets/spelling` | English Hunspell dictionaries from [LibreOffice](https://github.com/LibreOffice/dictionaries/tree/master/en). Keep each region’s affix file, word list and licence notice (`README_en_*.txt`) together. |
| `crates/content` | Content and search ranking |
| `crates/character` | Character data and rules |
| `crates/campaign` | Campaign data, tracker rules and ledger operations |
| `crates/combat` | Fight rules, saved fights and campaign folder checks (`splat-combat`) |
| `crates/cli` | Verification tools |
| `src/design` | Design tokens, icons, the plain-data parts (messages, acts with their Undo, the save state) and the design lint (`splat-design`) |
| `src/trackers` | Tracker state, history and Timeline integration (`splat-trackers`) |
| `src/content_ui` | Content catalogue, Lookup, Campaign registration, and shared readers (`splat-content-ui`) |
| `src/note_editor` | Interactive Markdown editing, keyboard commands and tables (`splat-note-editor`) |
| `src/screen` | DM screen layouts, file changes and Undo (`splat-screen`) |
| `src/canvas` | Board, card, arrow and text editing (`splat-canvas`) |
| `src/canvas_layout` | Card placement, snapping, zoom, spatial indexes and arrow routes (`splat-canvas-layout`) |
| `src/library_page` | Library browsing and authoring state (`splat-library-page`) |
| `src/world_page` | World page state (`splat-world-page`) |
| `src/campaign_packages` | Campaign Packages state (`splat-campaign-packages`) |
| `src/session_records` | Saved fight records, difficulty summaries, and the Timeline book (`splat-session-records`) |
| `src/encounters_ui` | Encounter planning and fight runs (`splat-encounters-ui`) |
| `src/party_support` | Live party sheets and sync, shared with runs (`splat-party`) |
| `src/party_page` | Party page state (`splat-party-page`) |
| `src/services` | Settings, sign-in, recording and processing (`splat-services`) |
| `src/sessions_ui` | Sessions and Timeline state (`splat-sessions-ui`) |
| `src/gui_kit` | Shared GPUI controls, Markdown rendering, theme and icons (`splat-gui-kit`) |
| `src/entry_view` | Catalogue entries and combat cards (`splat-entry-view`) |
| `src/settings_view` | The Account and Recording views of Settings (`splat-settings-view`) |
| `src/roster_view` | The rows of a fight, their menus and the fight’s keys (`splat-roster-view`) |
| `src/gui` | GPUI source files, including the desktop window, page controllers and test harness in `splat` |
| `src` | Desktop app and public content, character and execution APIs |

Character and Combat can compile in parallel once Content and Campaign metadata is ready.
The desktop library depends on the logic crates directly. The verification tools use content
and character.

The feature crates keep their sources under `src/` so the design checks follow the same files.
The desktop composes the pages under `src/gui/pages/<area>/`. The entry view builds
`src/gui/pages/reader/entry/` against the kit. The kit builds the controls in
`src/gui/kit/mod.rs`. The desktop adds the controls that need page state in
`src/gui/kit/shell.rs`. The Settings view draws Account and Recording from a borrowed `Page`, and
its controls reach that page again through a `Host`. The desktop keeps the save bar, Undo and the
results. The roster view draws the rows of a `Run` and reaches it the same way. The desktop keeps the
rest of the run page and sends the keys. None of these libraries depends on the desktop.

For a quick check of a widget, the reader, a Settings view or the roster, use `devenv shell -- cargo
check --locked -p` with `splat-gui-kit`, `splat-entry-view`, `splat-settings-view` or
`splat-roster-view`.
Kit unit tests run in the kit. Tests that open a window run in the desktop.
`gui-test` selects both packages and keeps the same test names.
A World page, Campaign Packages, Library page, or Trackers edit rebuilds that feature and the desktop.
An edit to the catalogue, Lookup, or a shared reader rebuilds Content UI and the crates that use it.
The desktop and kit both use the note editor. A Markdown command edit also rebuilds
the kit, the entry view and the desktop. Sessions uses the editor in tests. Content UI keeps the
shared Markdown parser, the mapping between displayed text and source, and draft history.
The desktop draws the DM screen. Test its model without GPUI with
`devenv shell -- cargo test --locked -p splat-screen --lib`.
The desktop and Sessions use Services. Editing Sessions leaves Services built.
The desktop and Canvas layout use the Canvas editor. Canvas layout uses the kit to measure
arrow labels. The desktop owns selection, input, painting and Undo. Check geometry
without the desktop with
`devenv shell -- cargo check --locked -p splat-canvas-layout`.
Content UI owns the shared document format and the checks World needs to
rename or remove a note. It supplies the note for a conversion so Canvas can write both
files together and undo them in one step.
Combat changes rebuild the shared Party code, the Party page, Session Records,
Encounters, Trackers, Sessions and the desktop.
Trackers uses the Timeline book from Session Records. Run its model tests without GPUI
with `devenv shell -- cargo test --locked -p splat-trackers --lib`.
The model and desktop tests share the Tournament example through the Encounters test feature.
Lookup reads the shared condition names from Content. Content UI uses Combat only in tests.
Encounters UI and Sessions UI share the saved fight records and the Timeline book.
In an app build, edits to either crate rebuild that crate and the desktop.
The Sessions tests use the Encounters crate to create saved-run fixtures.
Party page edits rebuild that page and the desktop. Edits to the shared sheets or
sync also rebuild the entry view and Encounters UI.

Development and test builds keep incremental data for the workspace. The
desktop, kit and entry view use 256 code generation units so a page edit rebuilds less code.
The other workspace crates use 16. Set `CARGO_INCREMENTAL=0` for a one-off build
to save disk space.

Development builds leave Splat's code unoptimized. Tests use optimization
level 2 for the desktop, kit, entry view, content, character, content UI, note editor,
DM screen, Canvas and Canvas layout crates, and level 1 for the other libraries. The asset bundle and command-line tools
stay unoptimized. External dependencies use level 2 in both profiles.
Tests set `lto = "off"`. With Cargo's default, an edit of one page optimizes most of
the desktop crate again.

Both profiles include file and line numbers in backtraces. To see local variables
in a debugger, pass `--config 'profile.dev.debug=2'` to `cargo run` or
`--config 'profile.test.debug=2'` to `cargo test`.

### Build in parallel worktrees

Tests enable GPUI's `test-support` feature. Cargo needs a separate build of
GPUI for the desktop app. Prepare both sets of dependencies once on each
machine and give each worktree its own copy to avoid Cargo lock waits.

1. In a dedicated seed worktree, run `devenv shell -- audit-warm`. It builds
   the app and tests, then runs `check` to prepare Clippy's metadata.
2. In that seed, run `devenv shell -- cargo clean --locked --workspace`.
   This removes the workspace's own outputs. Otherwise Cargo can reuse code
   from a different worktree when source files have older timestamps.
3. From a fresh worktree with no `target/`, run
   `cp -a --reflink=always /path/to/seed/target .` on a filesystem that
   supports reflinks. Keep build output on disk. The audit machine uses RAM for `/tmp`.
4. Run `devenv shell -- cargo build --locked --timings`. With a matching seed,
   only Splat packages compile. Refresh the seed after changes to the toolchain,
   dependencies or build profiles.

## How the app runs

The UI is GPUI:

- The app uses Zed's GPUI 0.3.0 from crates.io. `gpui_platform` enables Wayland and X11.
  The tests enable `test-support` and use `gpui_renderer_wgpu` for the capture fonts.
- GPUI Kit supplies `gpui-component` and `gpui-base`. The published 0.13.0 crates still use
  the preview runtime, so both dependencies point to the same
  [upstream migration](https://github.com/longbridge/gpui-kit/commit/8ee238fcef5ab071529a628fb5a506eb86111144).
  Move both to a published release when it supports GPUI 0.3.0, the required font handling
  and the note editor’s pointer functions.
  Splat's kit (`src/gui/kit/`) wraps the text inputs, editor, scroll bars, resizable panels,
  popovers, menus and virtual lists in Splat's tokens.

`splat::run()` (`src/main.rs`) runs a command when there are arguments, takes the instance lock, then
opens the GPUI app (`gui::run`). The code is in `src/gui/`:

| Path | Contents |
| --- | --- |
| `src/gui/mod.rs` | `run()`, the window, the root view (`SplatRoot`), the rail and the shell around the pages |
| `src/gui/theme.rs` | The tokens (`src/design/tokens.rs`) as GPUI values, the fonts, and gpui-component's theme |
| `src/gui/icons.rs` | The icon names |
| `src/gui/kit/` | The shared parts, one file for each part ([design system: Widgets](design-system.md#widgets)) |
| `src/gui/pages/<area>/` | One folder for each page area |
| `src/gui/harness.rs` | Headless test windows (`#[cfg(test)]`) |
| `src/gui/gallery.rs` | The interactive [kit gallery](#kit-gallery), also used by GUI tests |

**The root.** `gui::SplatRoot` is the root view. `root.app` is the app's state (`crate::Splat`, with
`app.sessions`, `app.encounters`, `app.lookup` and the rest). The private items of the crate root are
visible to `src/gui/`. `root.pages.<area>` is an area's GPUI-only state: input entities, scroll handles,
focus handles. Logic stays in the state types. The view reads the state and calls its methods.

**The context.** Some state methods take the state context (`state_context::StateContext`, in
`src/state_context.rs`) for data only. It has typed slots (`Slot<T>`: requests that one page leaves for
another, listed in `src/requests.rs`, and values a part keeps for one view), the frame clock
(`tick_clock` moves it) and repaint requests. The root keeps it as `root.ctx` and pages pass
`&root.ctx` to those methods. It is a cheap handle for the UI thread. A background thread can ask
for a frame with its `Waker` (`ctx.waker()`). A state method's colour
is a `design::Color` token: `theme::color` turns it into a GPUI colour, and `kit::Status::of` turns a
`design::Status` into the kit's.

**Each frame.** `SplatRoot::render` first runs `frame_logic`, which draws nothing, in this order: the
shared background polls (`Splat::poll_background`), `sync_party`, each area's `poll`, the tracker acts,
`Splat::route` and `follow_page_change`. Then it saves the drafts that are due, and `ui_state` when it
changed. Every 50 ms a timer checks the `Waker`. When a repaint is due it runs `frame_logic` and asks
for a frame. Library and Lookup use `ctx.background_search` so an answer for a visible search can
wake the window without waiting for the timer. One frame can collect several answers. An event
handler leaves a request or calls a state method, then calls `cx.notify()`. The next frame routes
the request.

**Pages and widths.** `root.show_page(Page::X, cx)` changes the page. `root.modal_open(window, cx)` says
whether a modal layer is open (the close prompt, the copy dialog, a kit dialog or menu).
`root.page_width(window, cx)` is the page's own width: the window less the rail, the side panel and the
page's sides. `rail_width` and `side_width` are the shell's columns in this frame. Never compute them from
the rail or panel tokens: the DM can drag both. The text size (`src/text_size.rs`) is one factor for the whole
window: GPUI multiplies the scale of the screen by it, so `window.viewport_size()` is the room at that size and
a page does nothing for it. The touchpad speed (Settings → Campaigns and account →
This computer) scales every touchpad scroll in the window (`gui::touchpad`), so a page does nothing for it.

On Session, `PanelState` tracks the left panel and `agenda` tracks **Events**
in the draft. The list and title picker both use `choose_draft` so changing notes keeps
the list open. Every view uses the same left column and splitter. The two full
editors use separate handles (`NoteView::Left` and `NoteView::Page`) for the same
draft. Both follow its edits and share its Undo history. The main editor handles
heading jumps and requests to focus the draft.

**Keys.** The app's keys are the rows of `APP_KEYS` and `PAGE_KEYS` in `src/gui/keys.rs`. A page or a part
adds its own table of `kit::KeyRow` (`pages::sessions::bindings`). A row holds the action, its keys and the
words that the Keys panel (F1) shows, so a key without words cannot exist. Do not make a `KeyBinding` by
hand: the design lint's `key-by-hand` rule finds it.

- The page area is the shell's one focusable wrapper around the page shown (`SplatRoot::page_area`). Its
  handle (`SplatRoot::focus`, one per window) holds the keyboard while no control has it: after a press on
  blank page or rail room, Escape out of a field, or a closed panel or menu. A page draws only its content
  into it and makes no focusable element around that content (the design lint's `page-focus` rule counts
  every focus handle in `src/gui/pages/`; each allowed one is a control's own: a field, a list row, a menu,
  a tile). So "no control has the keyboard" is one test on every page: the focused handle is the page
  area's. The Notes panel's typed words and the DM screen's keys ask exactly that.
- Words that come while the keyboard is with the page and the Notes panel shows an editable note go one way:
  `sessions::note::page_text`, the editor that the panel drew in this frame. The page area gives it to GPUI
  as its text input (`note::text_input`), so an input method's composition and its commit reach it. The
  root's interceptor (`note::keys`) gives it a key's character and a paste, before the page's keys (the
  Library's Space, the run's letters). Each write first gives the note's editor the keyboard, then goes
  through the editor's own text input, so the editor owns the composition. With no editable note the words
  go nowhere. Words from the run's Amount wait for the note shown when they were typed (`WaitingWords`, by
  session and load) and end with it.
- Keys that act while the keyboard is with the page (the run's letters, the Library's arrows)
  hang on the page area through the page's arm of `pages::keys`: its `key_context` and its
  `.on_key_down` or `.on_action(cx.listener(..))`. They hear a key there and from every control inside the
  page. A part's own keys (a form's Escape, a field's Enter) go on that part's element.
- Ctrl+S has one binding at the root (`SplatRoot::save`). A modal layer blocks it.
  A side panel keeps the key while it has focus. Other page saves go through
  `pages::save_key`. Give each form its own `pages::save::scope` when several
  share a page. Use the same owner for the key and the button hint. Check the
  owner's Save conditions at the press. From navigation, only one pending form
  can take the key.
- Escape closes an open menu, then the active edit, then the side panel. A page may bind it in its own
  `key_context`. When it has nothing to close, it calls `cx.propagate()`, and the root's `Dismiss` runs.
- Key bindings run before `on_key_down` listeners. So a menu over a text editor cannot take Up, Down,
  Enter or Escape from a `capture_key_down`. The kit's menus take them with `cx.intercept_keystrokes`
  (`kit::menu::watch_keys`): build on them.

**How a page hooks in.** Each area's state is `root.pages.<area>` (`State`, with a `Default`).
`src/gui/pages/mod.rs` holds one function for each hook. Add an area's own function there, with the
arguments it needs:

| Hook | Called |
| --- | --- |
| `init` | once, when the root is built |
| `poll` | each frame, before anything draws |
| `render_page` | the page shown, inside the page's `M`/`S` padding |
| `keys` | the page's keys on the page area |
| `claim_new` | each frame, for a page whose Ctrl+N is not the main act of a `kit::Header` |
| `save_key` | Ctrl+S, after the side panel |

The shell (`src/gui/mod.rs`) draws the rail, the Settings and Campaign headers and tabs, the touchpad
control, the no-campaign state, the side panel (Lookup, Trackers in it, or Notes), the party bar, the run
strip above other pages, and the dialogs.

Event handlers are `cx.listener(|root: &mut SplatRoot, event, window, cx| { …; cx.notify() })`. Kit parts
take `Fn(&ClickEvent, &mut Window, &mut App)`, which `cx.listener` makes.

## GUI tests

`devenv shell -- gui-test` runs the GPUI tests in the desktop and the widget kit
(`cargo test --locked -p splat -p splat-gui-kit --lib -- gui::`). Each test window starts with Splat's own fonts and a CPU atlas for layout and
paint. The first pixel read attaches Mesa's software Vulkan renderer (lavapipe) on Linux.
GPUI clears the old tile references and repaints the window with the new atlas.
The window keeps its renderer for later reads.

The Linux development shell uses the same pinned renderer for `gui-test`, `devenv test`
and `cargo test`. By default it sets `LP_NUM_THREADS=2` and ignores GPUI overrides
for the device, font contrast and gamma. The app and the interactive kit gallery use
the machine's GPU when available. To let tests use the GPU with software fallback, run
`devenv shell -- env SPLAT_GUI_GPU=1 gui-test library_search_layout`.

The harness writes captures to `artifacts/screenshots/gpui/`, which git ignores. No test compares the pictures: look
at the captures your change can affect. `gui-test <filter> [-- <test args>]` runs a subset, for
example `devenv shell -- gui-test gui::pages::run -- --nocapture`. To check several pages
in one command, give all their filters together. For example,
`devenv shell -- gui-test gui::pages::run -- gui::pages::encounters` runs tests matching
either filter. Each test runs once even if both filters match.

### Check that captures repeat

After changes to the capture harness, and periodically on `main`, run

```sh
devenv shell -- python3 scripts/gui_repeat.py
```

This runs `gui-test` twice in the same checkout. Keep the source unchanged and let
the command finish before starting another GUI run there. To check a few tests,
append their name substrings, for example `plan_fight_picker_search add_the_first_campaign`.
Both runs must produce captures. A missing, added, resized or changed image fails
the check. It compares all decoded pixels, including alpha. The second run stays
in `artifacts/screenshots/gpui/`. The command prints the names of any differences and the report
path on the test machine. Comparisons across edits still use the review tool below.

For a folder outside a campaign whose path the DM can see, use
`shell.external_folder("Vaults")`. For a new note ID use `crate::hermetic::new_uuid()`
after opening the shell. Both values then repeat across test runs. If focus matters
to the picture, use the keyboard to reach the control and assert its focus.

Test the command with `devenv shell -- python3 scripts/test_gui_repeat.py`.

### Fast runs and profiles

Use `devenv shell -- gui-test --fast gui::pages::run` while editing. Omit the filter
to check all GUI tests. This mode still saves pending edits, settles the window, checks
capture names, records clipping and renders every image a test reads. It skips images
used only for review. The report is `artifacts/screenshots/gpui-fast/layout-only.jsonl`
on the test machine. Its names identify frames. There are no PNGs in that report.
Run without `--fast` for review. The pictures in `gpui/` still belong to the previous run.

For a profile, run `devenv shell -- env SPLAT_GUI_PROFILE=1 gui-test` with the same
options. Each window writes one row to `windows.jsonl` in that mode's output folder.
It counts settled draws, image reads, PNGs and bytes. Times in microseconds cover fixture
creation, window setup, explicit draws, image reads, encoding and file writes.
Only a profiled run replaces this file. Windows run together, so use the test runner's
elapsed time to compare runs.

For a full run on an idle machine, you can set the worker count to match the available
cores. For example, use `devenv shell -- gui-test gui:: -- --test-threads 16` on a machine
with 16 free cores. Keep the assigned worker count when other jobs share the machine.

### Kit gallery

Open a separate GPUI window with the real kit and sample data.

```sh
devenv shell -- cargo run --locked -p splat --example kit_gallery
```

It uses no campaign, account, saved window state or draft store. Close the
window to clear the samples. You can leave Splat running.

- **Controls** shows actions, fields, values, choices, pickers, menus, messages, Undo and a dialog.
  Try Tab, Space and Escape. The action label shows which sample you pressed.
  At 125% or 150% display scale, open **List and editor**, then return to **Controls**.
  When **Start fight** is fully visible, Enter activates it without scrolling.
  Hover over **Connect**. Its reason leaves both **Connect** and **Enter room** in view.
  In a short window, Tab from **Enter room** to the scrolling samples. The focus frame
  starts to the left of the words. Use Page Down and Home to read them.
  Tab to **+3** after the two dice. A screen reader names the wolf’s Stealth roll and gives Shift+F10 once.
  Use Shift+F10 to choose advantage or disadvantage.
  In **Name**, type `Mi`. Tab hides **Mira**. Return to **Name** and press Enter or click **Mira**.
  With the keyboard in **Name**, click **Open dialog**. Press Enter on **Go back**. The keyboard
  returns to **Open dialog**. Press Enter to open it again.
  In **Sample code**, type a long example. Press Tab then Space to show it.
  Use Left and Right to scroll. Home and End go to the ends. Tab again to hide it.
  In **Spell level**, leave the value empty. Hover over the arrow, then Tab to it.
  Its hint leaves the warning below the field in view. Choose **1** to clear the warning.
  Hover over **Undo** beside **Saved “Bridge Ambush”.** and Tab to the same button.
  Its hint stays above the button so the warning about Mira stays in view.
  Compare the completed action for Ash with the refused Undo for Rook. The second message labels the
  earlier result. Try the Undo buttons. Each button identifies its own action.
  Check that the failed Redo shows the text card’s first words. **Copy text** copies the whole card.
  In the selected roster row, check that the bar stays clear of **Lina** and the line below.
  Narrow the window. Both **Northern coast** and **Lina.md** stay visible.
  Hover over the cut line to read the whole path and **Level 5 · AC 16**.
  Under **The campaign folder is missing**, compare the left edge of **Choose the new folder…**
  with the first letter of **Create campaign folder** on the next line.
  Below Ash, **At the pier** starts the section without an extra gap. Hover over the task or use Tab to see why it waits.
  Tick **Paid the ferry toll**. **Add to Log** appears next to the bold words, and the line below stays in place.
  Below **Find “key”**, check that the Level table has no roll button. The image warning
  names `Keep.png` and says how to try again.
  Type six lines in **Directions**. The field grows while its help stays in view.
  Add more lines to scroll inside the field.
  Open **Fight**. Type a name. **Fight for Session 3** stays above the search.
  Press Escape to clear the name. Press Escape again to close the picker and return to **Fight**.
  Open **Add fight**. Type `Bridge` to see why **Create** is missing above the two matches.
  Finish typing `Bridge Ambush` to see **Create “Bridge Ambush copy”** and its file.
  In **Add fight**, type `Fight` and use Down to reach fights 14 and 15. The cut name
  appears below the scrolling list. Tab into the list and press Up. The hint follows the choice.
  Open **Change next fight**. Tab to the list and press Up twice. Down goes from the last fight to
  **Clear value**. A screen reader names both choices.
  Open **Rematch**. Search for `river crossing`. Arrow to Fight 4 and Fight 5. Read the full names
  in the hints to find the east and west towers. Hover over the other name. Both round counts
  stay in view when the hint fits below the list.
- **List and editor** lets you search, choose a session with the arrows and Enter, edit its
  Markdown and move the splitter. Tab from the search to the sessions. Move down a row and press
  Shift+F10. A screen reader names the session, then **Copy link**, then the same session after Escape.
  Narrow the window until the draft link loses its prefix. Its mark and Mira’s name stay together.
  Hover over the link for the full name.
  Press End, then Home. Session 96 and then Session 1 come fully into view.
  Scroll down, search for a session, then clear the search. The list returns to its saved position.
  Type `96` and press Tab to reach **Clear search**. Ctrl+Z removes the search words and puts
  the keyboard back in **Find a session**. Ctrl+Shift+Z restores the words.

At the end of **Controls**, drag the bar under the route table to see **Night watch**.
The day stays in view. Scroll down a few rows and drag back. The bar stays at the bottom of the visible rows.

The gallery uses the plain text editor. In the Session page tests, `notebook_layout` shows both
editors with Ctrl+H and the party bar. The replacement buttons wait for a match.
`discarded_npc_layout` shows the table size example after `/` and the Save NPC key after `/gen`.
In `the_note_shows_its_plan`, compare `session-plan-in-note` and `session-plan-edit-task` at each size.
**Add to Log** stays in place when the task opens for editing.
In `the_note_makes_and_links_world_entries`, cut the first sentence with the link to Glass Fort.
The second sentence keeps its own link. In `a_pasted_image_has_its_own_undo`, compare Redo of
a paste with typing an identical embed after Undo. Only Redo restores the original insertion.
For the note editor with campaign links, run
`devenv shell -- gui-test an_empty_event_note_shows_only_the_scroll_it_needs`.
Compare the six `empty-event-note` captures with `event-note-end`. The hint wraps without a scroll
bar. A longer note scrolls to its last line. To try it, expand Travel in a Session with Outline
and Lookup open. Click below the hint in **Notes**. Type four lines and use Ctrl+Home and Ctrl+End.

For the same editor under a result, run
`devenv shell -- gui-test undo_of_a_split_keeps_the_recording`.
Compare the six `session-copy-recording` pictures. At 960 × 640 the final heading fits.
The blank area for typing leaves the right edge clear of a scroll bar.
The result stays above **Note state** and **Markdown** when the pointer moves onto it.
At desktop width, the refusal reaches the bottom of **Compare**, closing the result.
Reopen **Recent actions**. The result stays beside the draft and clear of both tools.

For the scrolling sample on a plane, run
`devenv shell -- gui-test the_wheel_over_a_card_leaves_the_card_that_it_covers`.
The wheel in the gutter before the words scrolls the note. Over a second card, the covered note stays put.

The gallery tests run with `devenv shell -- gui-test gui::gallery -- gui::tests::the_kit_parts_work`.

### Test a layout

Use [`gui::harness::layout`](../src/gui/harness.rs) for each changed layout. The first closure
opens the same populated state at six sizes. The harness settles and captures each window,
then calls the second closure to measure it. Keep the data, selection and open panels the same.
For successive states of one fixture, use `layouts` and `shell.capture_layout(name)` at each
step. Return all measurements together and use `Layout::map` to compare each step across sizes.

| Measurement | Window in pixels | Purpose |
| --- | --- | --- |
| `desktop` | 1920 × 1080 | Design reference, full 1080p |
| `minimum` | 960 × 640 | Smallest app window |
| `narrow` | 960 × 1080 | Half of 1080p |
| `compact` | 1200 × 800 | App default |
| `tall` | 1920 × 2160 | Half of 4K |
| `full_4k` | 3840 × 2160 | Full 4K |

Compare `narrow` with `desktop` for width and `desktop` with `tall` for height. Measure useful
content such as complete rows, visible table columns or an editor's usable height. Explain any
[limit](design-system.md#use-the-available-space). Temporarily cap each dimension to check that
the test fails.

For a pane that fills the page, use `shell.expect_page_edge(right, None)` with the pane's outer
right edge. Beside Lookup, pass `Some("Resize Lookup column")` instead. Check again after closing
the editor or panel. Two controls can line up even when both leave room for a closed panel.

For an example, see [`library_search_layout`](../src/gui/pages/library/tests.rs). To compare
its six captures side by side, run

```sh
devenv shell -- gui-test library_search_layout
devenv shell -- python3 scripts/gui_review.py artifacts/screenshots/gpui --filter library-search__layout__ --columns 3 --out /tmp/library-layout
```

### Review captures together

`scripts/gui_review.py` makes labeled sheets for a set of captures. Use a new output directory each time.
Test the tool with `devenv shell -- python3 scripts/test_gui_review.py`.

```sh
devenv shell -- python3 scripts/gui_review.py artifacts/screenshots/gpui --filter session-plan --filter session-find --columns 2 --out /tmp/plan-review
```

Repeat `--filter` to combine groups. Each filter must match a filename or test name.
Each image appears once. Use `--columns 2` for larger previews or omit it for six across.
To check the same images after another run, from the same directory run
`sha256sum --quiet -c /tmp/plan-review/captures.sha256`. This checks the exact files you
reviewed. It does not detect added captures or prove the tests ran again.

To look at one area, give `--box X,Y,W,H` in window pixels. The tool cuts that rectangle from each
capture and stops it at the edge of the image. The sheet shows each crop at actual size. This
example puts the search field of all six sizes on one sheet:

```sh
devenv shell -- python3 scripts/gui_review.py artifacts/screenshots/gpui --filter library-search__layout__ --box 0,0,480,240 --columns 3 --out /tmp/library-search
```

`--scale F` makes each image or crop larger or smaller, from 0.25 to 4. A larger image keeps whole
pixels. With `--scale` the sheet also shows each image at that size. If an image, a pair or a sheet
would be wider or taller than 8,192 px, the tool stops before it makes it. Then use a smaller box or
scale, and for a sheet fewer columns or `--separate`.

```sh
devenv shell -- python3 scripts/gui_review.py artifacts/screenshots/gpui --filter library-search__layout__ --scale 0.5 --columns 3 --out /tmp/library-half
```

`--jpeg` writes each image as a JPEG in place of a PNG. For a sheet of thumbnails or a whole capture,
the file is about a third of the size, which suits an image viewer. A small crop of flat colours can
be larger.

```sh
devenv shell -- python3 scripts/gui_review.py artifacts/screenshots/gpui --filter session-plan --jpeg --out /tmp/plan-jpeg
```

`--separate` writes one file per capture in place of sheets, after any box and scale. The files go
in `captures/` in the output directory, so no capture name can replace a pair, a clip or a report.
The tool prints the path of each capture file and each pair, then the paths of the reports
(`report.tsv`, and `layout.tsv` when the folder has `captures.jsonl`). It does not print clip paths.

```sh
devenv shell -- python3 scripts/gui_review.py artifacts/screenshots/gpui --filter library-search__layout__ --box 0,0,480,240 --scale 2 --separate --out /tmp/library-crops
```

For a quick clipping check, run this after a test that wrote captures. The filter accepts
part of a filename or a Rust test name. Omit it to review the whole run.

```sh
devenv shell -- python3 scripts/gui_review.py artifacts/screenshots/gpui --layout-only --filter gui::pages::sessions --out /tmp/session-layout
```

`layout.tsv` names the test, capture, control or label, and pixels outside each edge.
Open its `clip-*.png` files to see the areas at actual size. Identical crops share a file.
The harness flags a menu outside the room left by its pane and a single-line kit label
cut horizontally by its clip. It allows a pixel for rounding. Inspect each finding.
An intentional horizontal scroll can cut a label, and a covered control can still have
layout. Wrapped text, table cells and vertical text clipping need visual inspection.
The tool also runs this check when making sheets or comparing runs. It lists the findings
of [the layout check](#the-layout-check) too, which fail the test itself.

For a comparison, use the same tests and renderer. With the default renderer you can
compare captures from different Linux machines on the same pinned dependencies.
Use the same temporary root (normally `/tmp`) on each machine. Some pages, such as
the archive preview, show absolute paths. For GPU runs, compare on the same machine.
Start with fresh folders.
The first capture of a test process starts `captures.jsonl` in the capture directory.
The tool uses this list to exclude old PNGs. Without a list it reads all PNGs in the
folder. A run with no captures leaves the previous list in place. Keep each run in its
own directory if you need results from separate commands.

```sh
mv artifacts/screenshots/gpui artifacts/screenshots/before
# Run the same tests after the edit.
devenv shell -- python3 scripts/gui_review.py artifacts/screenshots/gpui --before artifacts/screenshots/before --out /tmp/gui-changes
```

To see which test modules changed before you open an image, add `--list`. It prints one row for
each test module with the count of each result, and writes `list.tsv`. It compares decoded pixels,
as the full comparison does. Without `--before` it gives the count of captures in each module.

```sh
devenv shell -- python3 scripts/gui_review.py artifacts/screenshots/gpui --before artifacts/screenshots/before --list --out /tmp/gui-modules
```

With `--box`, a comparison counts only the pixels in the box. Each pair shows the whole box from
both runs, and `report.tsv` gives the coordinates of the change in the window.

When there are several distinct changes, start with `changes-*.png`. These sheets show
up to 12 before and after pairs each. Each label gives the pair number and its first
capture. Open `pair-*.png` for actual size, with 48 px of context around the changed pixels.
When both crops match another pair exactly, they share a preview. `report.tsv` lists every
capture, its test name, result, change coordinates and the sheet or pair to open.
The tool compares decoded pixels, including alpha, so compression changes alone do not count.
It reports added, missing and resized images separately. Differences are for review.
Check the originals for placement in the whole window and inspect new or wider menus at
the narrowest size. An identical image can still contain a layout fault.

### The harness

`gui::harness::Shell` (`src/gui/harness.rs`) runs the whole app in a headless window over a fixture
(`crate::fixtures::Seed`). It has only Splat's fonts, so text is deterministic, including Hack for
monospace (`family::MONO` in `src/gui/theme.rs`). It uses the real Vulkan renderer at scale 1. On Linux each open window has its
own renderer. When the last window handle releases it, another test can reuse its
pipelines and buffers. The harness clears every glyph and image first.

The fixture keeps its files and cached campaign reads across a window restart.
When it closes, it releases unused folder readers under its own temporary
directory. This frees their Linux watches before the next test.

For an interaction that only needs one window size, use `Shell::new`. For layout changes,
also [test the layout](#test-a-layout).

```rust
use crate::gui::harness::Shell;
use crate::fixtures::Seed;

#[test]
fn library_browse() {
    let mut shell = Shell::new("library-browse", Seed::Campaign);       // 1200×800
    shell.click("Library");                    // a kit target by its words
    shell.click("id:library-new");             // or by its element id
    shell.type_text("Ash");                    // into the focused field
    shell.press("ctrl-s escape");              // keys, as GPUI writes them
    shell.capture("library-browse__01-list__1200x800");  // artifacts/screenshots/gpui/
    assert_eq!(shell.read(|root| root.app.page), crate::Page::Library);
}
```

- `Shell::new(name, Seed)` builds the fixture of that seed (`fixtures::World`). Use
  `Shell::with_size(name, seed, size(px(w), px(h)))` for another window size: a window cannot change
  size after it opens. For custom setup, use `open_fixture(name, seed)` to get the folder
  and world, then use `Shell::over(app, tempdir, size)` for the `Splat` that you built.
- When a window closes, the test's next window with the same name and seed gets the files that
  the first one started from, at the same paths. That is faster than a new build. Use the same
  name for each size, and `Seed::Empty` for a control that reads no campaign.
- Read state with `read(|root| …)`, `read_app(|app| …)` or `inspect(|cx| …)` for GPUI entities.
  These read the current frame without drawing or running tasks.
- Use `update(|root, window, cx| …)` to change state during setup. Like `click`, `press` and
  `type_text`, it draws at least once after the action. GPUI's own draw counts.
  If the layout is stable, that frame is enough. The harness follows changes in controls,
  text, focus reveals and scroll positions for up to four more draws. Use `kit::refresh_next_frame`
  when a change during layout needs another frame. Call `settle()`
  yourself only for a change outside those helpers, such as setting a scroll offset directly,
  or to check what a quiet frame does.
- After each input the harness checks the keyboard (`src/gui/harness/keyboard.rs`), so no test asks for it. A
  key that moves the keyboard or the caret ends with it in view: not cut off by its column, and not under the
  result bar. When a control goes away, the keyboard goes to the one that the act names or to the one before
  it, and not to the first place of the page. It never comes back by itself to a `Button::no_return`. The test
  fails with the key, the control and the place. The check leaves out Page Up, Page Down and Ctrl+S for the view.
  For a control that goes away it leaves out two landings: on the canvas board, which chooses its object, and in
  a text, because words beside a page go into the note. The run page (setup, fight and results) takes the
  keyboard itself, also after a dialog that it draws, so there only the rules for the view and for `no_return`
  can fail. Five parts store the control that had the keyboard and give it back themselves (the close prompt,
  the find bar and three parts of the DM screen). The check does not judge those for `no_return`.
- `update_unsettled` changes state with no settle, and `asked_frames()` then delivers only the frames
  that the change asked for: a check that a change asks for its own frame.
- `settle()` runs pending tasks, draws one quiet frame and waits for the reads in
  `background_reads` in `src/gui/harness.rs`, including the open Packages tab. It draws
  again for their results. Use `expect_campaign_content()` to assert readiness. Add a new read
  that changes what a page shows to that list. For other jobs use `wait_until` with a reason and
  the result you need. Use `wait(Duration)` to advance the clock for timers.
- `expect_index()` checks that the content index is ready. After editing fixture files,
  `reload_index(Some(id))` checks that a new index contains the note. Use `None` to check
  only that the index changed. `new_index_in_one_frame()` delivers a new index in exactly
  one frame with no settle after it.
- `display_frame(time)` advances the test clock and sends one platform display signal. A callback
  queued by a callback waits for the next signal. `close_window()` presses the platform close button
  and returns whether the window closed. A draft can veto the close.
- `screen_reader()` starts accessibility for that window. Use `accessible(role, label)` to check
  a control and read its state, or `accessibility_tree()` to read all of GPUI's AccessKit nodes.
- `outside_change(bytes)` lands an outside change of the DM screen's file, and the page must read it at
  the wake it asked for. `outside_change_of(name, bytes, took)` changes a campaign file that the app finds
  when its window gets the focus back. `synced_change_of` does it while the DM stays in the window, so an
  open field or menu stays open. `took` must hold only for the new bytes.
- `restart(name, Exit::Close)` closes the app and starts it again over the same folder. `Exit::Quit` and
  `Exit::Crash` test what a draft keeps.
- `type_then_press_unsettled(words, keys)` sends each letter and then each key as its own event, with
  no settle and no task run between, then settles: a check that the last letters before Ctrl+S reach
  the file. It cannot hold a draw back: GPUI's test mode draws a dirty window when an event ends, so
  a field that hands its words over only at the next draw cannot be tested through the harness.
- Use `read_window` or `read_root_window` to inspect the current frame without another draw.
  For repeated fixture text, `fixture_text` types each key at 1200 × 800 and inserts the
  whole string at other sizes. Use `type_text` when individual keystrokes matter.
- The window has the system's keyboard from the start, so a focused field draws its caret
  and selection. Use `capture_pixels(name)` to check the frame saved for review.
  Use `screenshot()` for a separate image without saving pending edits or writing a PNG.
- `click(name)` presses only what the DM can see: a target outside its scroll view's seen part is
  scrolled into view first (a touchpad scroll), and one that no scroll brings into view fails the test.
- A click or a measurement needs one match. Use `Query::under("reader", "Open")` with
  the pane or row’s GPUI id, or `Query::child("results", "row-0", "Open")` for a named child.
  Use `Query::menu("Delete")` for a menu item and `Query::link("Gate")` for a link. Combine
  the two constraints with `Query::under("reader", "Gate").role(gpui::Role::Link)`.
  Measure visible words with `expect_text(Query::under("row", "Ready"))`. For presence
  anywhere use `has_target`, `shows_text` or `has_text`. Use `texts()` or `find_all()`
  for checks over a collection. Paint order can change, so it cannot identify a control.
- Use `expect_unclipped(name)` when the whole control must fit. It checks all four edges
  against the window and the inherited clip, without scrolling. It returns the bounds for
  further checks, such as clearance from a splitter. It cannot tell if another control covers it.
- `bounds(name)` and `click_at(point)` find and press a place; `click_at_with(point, Modifiers)` presses
  with keys held (a Ctrl+click). `drag(from, to)` drags (a splitter), and
  `drag_target(from, to)` drags between two targets by name. `scroll(at, ScrollDelta, Modifiers)`
  scrolls: `Pixels` is a touchpad, `Lines` a wheel.
- `frame_cost(frames)` gives the mean time of a quiet frame.
- A control's harness names are its words, its accessible name when `.name(..)` says more (`Button`,
  `Link`), and `id:<element id>`: `shell.click("Undo remove Ash")` or `shell.click("id:…")`. Use
  `kit::named_target(element, role, label)` for a custom control. `kit::target(element, test_name)`
  adds a test alias only. A click by name cannot prove that the control has an accessible label. GPUI's
  `debug_selector` bounds cannot be read from a headless window, so the harness needs these targets.
- `texts()` reads the page: the words each text part painted in the last frame (`kit::text`, messages,
  Markdown paragraphs, table and stat block cells, links, roll numbers, tile titles), in paint order, with
  the part of their bounds inside their clip, and none under a dialog or the full-size image. A part that
  draws its own words uses `#[cfg(feature = "test-support")]` in `splat-gui-kit` and `#[cfg(test)]` in
  the desktop. It marks them with `kit::shown_text(element, &words)` and gives its `StyledText`
  to `kit::drawn_text(element, &text)` so that `drawn_words()` and the report of clipped
  words see them as drawn; a layer that covers the page marks itself with `kit::covered`. It proves layout in view, not ink: a check that
  the DM can see words also reads the capture. A label in capitals reads as `HIT POINTS`: the probe leaves out
  the hair spaces that `kit::text` draws between its letters.
- Put an area's tests in its folder (`pages/<area>/tests.rs`, `#[cfg(test)] mod tests;`). Run them with
  `devenv shell -- gui-test gui::pages::<area>`.

### Pairs of acts

`gui::harness::pairs` has a table of acts of a DM. It makes each act after each other one, takes both back,
makes both again, and takes the first one back while the second one stands. The files must be exact after
each step, or Splat must refuse and change nothing. The normal suite makes the pairs inside one area. This
makes all of them:

```sh
devenv shell -- gui-test --fast gui::harness::pairs::all -- --ignored --nocapture
```

When you add an Undo, add its act to the table of its area: one line with a name and the call. No check
fails when you forget it, so a review must ask for it.

### The layout check

Each capture also checks its frame, in a fast run too. The test fails at the first capture with one of these:

| Kind | Found when | Repair |
| --- | --- | --- |
| `cut` | Words end in `…` and give no hint | Draw them with `kit::text`, which gives the hint |
| `bar` | A scroll bar hides 16 px of content or less, without the empty space at its end | Give the words their room, or give empty space with `.foot(px)` |
| `overlap` | Two controls lie over each other in part, with no layer open | Move one |
| `result` | The result bar lies over a control that cannot scroll clear of it | Put `kit::results::keep_clear` on the control |

`src/gui/harness/layout_known.txt` holds the cases that are right as they are, one line for each capture,
with the reason above it. The list can only get shorter: a line whose case is gone fails the test until you
take it out. Add a line only when a repair would make the page worse, and say so in the PR.

After each step of a page test, and not only at a capture, the harness also looks for a link or a button
that a box cuts at the text edge. Repair it with `kit::focus::cut_past_ring`. This rule has no list.

The check does not find:

- a control that lies wholly over another one, because the kit builds some controls from two
- a control under an open menu or dialog, or two controls in the same dialog
- a control under a raised surface, such as the search results in a tile. The controls on the surface
  are compared with each other and with the result bar
- anything in the area of a canvas: the cards, which the DM places, and also the actions bar, the note
  picker, the form of an arrow and `Done`
- the bar of a text area, which the component library draws
- a known case that gets worse: its line holds no amount
- a control that does not tell the check what it is: the page of the note editor, the summary of a fight in
  a tile, the handles that move and resize a tile, and splitters
- words that a page draws past `kit::text`
- a line of the list whose capture has a new name or is gone

### Captures and repeat runs

- Name captures `<scenario>__<step>__<w>x<h>`.
- On Linux the harness names the fixture folder from the test name and the order
  in which it opens windows. A second copy of the same test waits for the first
  to finish. Two windows open at the same time get separate folders.
- A shell's ids and dice come from a hash of its name (`first_uuid` in `src/gui/harness.rs`), so a run
  repeats. Renaming a shell gives it new ids and dice. App code that makes a new identity on the screen
  thread takes it from `crate::hermetic::new_uuid`, which follows that seed.
- A test sets `root.gallery = Some(Gallery::default())` to show the [kit gallery](#kit-gallery) in place of
  the page, and calls `shell.show_preview(..)` to show one part on its own (the Reader's tests show an
  entry view without its page this way).
- Under load a GUI test can time out. Run it again alone before you call it a fault.
- To prove that a cache keeps input-sized work (a parse, a lookup, a read of the whole draft)
  off unchanged frames, count the work inside the function that does it and read the count with
  `shell.frame_work(frames, count)`. Then move the work outside its guard once: the check must fail.

### Lints

[Design system: Tests](design-system.md#tests) says what the design lint, Clippy and the token tests hold.

### GPUI notes

- `ElementId::NamedChild` takes an `Arc<ElementId>`. Tuple ids exist for `(&str, u32/u64/usize…)`, not
  for `(&str, &str)`. Use `ElementId::Name(format!(..).into())`.
- `anchored()` starts at its parent's origin, not where it is in a flex column. Put it in a zero-height
  box after the trigger, as `kit::menu` does, to open it under the trigger.
- `deferred` lays out its child with the main tree, before anything is prepainted. So a layer that needs
  its trigger's place (`kit::layer`) takes the size from the last frame's place, and asks for one more
  frame when the place changed.
- `Keystroke::parse` needs a `&'static str`. Use `parse_with_os` for a string that you build.
- `window.focus(&handle, cx)` takes `cx`. `focus_handle(cx)` on an input state needs `gpui::Focusable` in
  scope.
- `window.use_keyed_state(id, cx, init)` keeps per-element state between frames (the kit's text fields
  and dialogs use it). Its key joins the ids of the elements around it.
- A headless window draws at scale 2 unless told otherwise. The harness sets 1.
- A test window does not change size: `window.resize` leaves the viewport as it was.
- There is no letter spacing. `kit::text` draws `Type::Label`'s +0.6 tracking with a hair space (U+200A,
  0.65 px in IBM Plex at 11 px) between the letters of each word. A page that sets `.ty(Type::Label)` on
  its own element gets no tracking: use `kit::text`.
- A node without `.role(..)` is not in the accessibility tree, whatever its `aria_label`.
- A focusable element is not a Tab stop unless it has `.tab_stop(true)`.

## Local development layout

This layout describes the original development machine.

Code lives in `~/Projects/splat`. The vault link is
`~/Documents/vault/D20 D&D/00-09 System/09 Tools/splat`.

The link is listed in Obsidian's excluded files. This reduces visibility in
search and related views but is not a complete indexing or filesystem exclusion.
Build artifacts stay in the code repository's ignored `target/` directory.
