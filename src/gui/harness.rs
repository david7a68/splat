//! The GPUI test harness: the whole app in a headless window with Splat's own fonts, real text
//! shaping and the Vulkan renderer, built over a fixture's state, with helpers to press, type and
//! capture.
//!
//! ```ignore
//! // One interaction. For a layout, use `layout` to compare the same state at all six sizes.
//! let mut shell = Shell::new("library-browse", Seed::Campaign);
//! shell.click("Library");                                          // a kit target's words
//! shell.capture("library-browse__01-list");                        // artifacts/screenshots/gpui/
//! assert_eq!(shell.read(|root| root.app.page), Page::Library);
//! ```
//!
//! Targets are found by the names the kit gives them (`kit::target`): a button's, nav item's or
//! row's words, a field's name, and `id:<element id>` for any kit part with an id. A page that
//! draws its own pressable element marks it with `kit::target(element, name)`.
use super::{SplatRoot, kit};
use crate::Splat;
use crate::fixtures::{Seed, World};
use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, HeadlessAppContext, Keystroke,
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput,
    Point, ScrollDelta, ScrollEvent, Size, Window, point, px, size,
};
pub(crate) use kit::probe::Query;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

mod capture;
mod fixture;
mod profile;
mod renderer;

/// Measurements of one populated state. Compare equal heights to isolate width and vice versa.
#[derive(Debug)]
#[must_use = "compare what the DM can see or do across window sizes"]
pub(crate) struct Layout<T> {
    pub minimum: T,
    pub narrow: T,
    pub compact: T,
    pub desktop: T,
    pub tall: T,
    pub full_4k: T,
}

impl<T> Layout<T> {
    /// Measure each size. The default size comes first, so one window that takes the sizes in
    /// turn opens as the DM's does.
    fn at_each(mut at: impl FnMut((f32, f32)) -> T) -> Self {
        Self {
            compact: at(super::WINDOW_SIZE),
            minimum: at(super::WINDOW_MIN_SIZE),
            narrow: at((960., 1080.)),
            desktop: at((1920., 1080.)),
            tall: at((1920., 2160.)),
            full_4k: at((3840., 2160.)),
        }
    }

    /// Compare one step of a multi-step layout across the same six windows.
    pub(crate) fn map<U>(&self, get: impl Fn(&T) -> U) -> Layout<U> {
        Layout {
            minimum: get(&self.minimum),
            narrow: get(&self.narrow),
            compact: get(&self.compact),
            desktop: get(&self.desktop),
            tall: get(&self.tall),
            full_4k: get(&self.full_4k),
        }
    }
}

/// Open a fresh copy of the same fixture at each size. Keep the shell name (and hence ids and
/// dice) fixed. Only the capture name includes the size. Measure the frame we captured.
pub(crate) fn layout<T>(
    name: &str,
    seed: Seed,
    prepare: impl Fn(&mut Shell),
    measure: impl Fn(&mut Shell) -> T,
) -> Layout<T> {
    layouts(name, seed, |shell| {
        prepare(shell);
        shell.capture_layout(name);
        measure(shell)
    })
}

/// As `layout`, for a `measure` that leaves the page as it found it: one window takes each size
/// in turn. The app opens and `prepare` runs once, at the default size, so `prepare` can hold no
/// capture and no `expect_unclipped`. The words and controls must stay as they were through each
/// `measure`, and from the first size back to it. If a test needs more, use `layout`.
#[track_caller]
pub(crate) fn layout_resized<T>(
    name: &str,
    seed: Seed,
    prepare: impl Fn(&mut Shell),
    measure: impl Fn(&mut Shell) -> T,
) -> Layout<T> {
    let mut shell = Shell::new(name, seed);
    shell.at_one_size = true;
    prepare(&mut shell);
    shell.at_one_size = false;
    let opened = shell.shown();
    let views = Layout::at_each(|window| {
        shell.resize(window);
        shell.capture_layout(name);
        let before = shell.shown();
        let view = measure(&mut shell);
        shell.expect_shown(&before, &format!("measuring at {window:?}"));
        view
    });
    shell.resize(super::WINDOW_SIZE);
    shell.expect_shown(&opened, "taking each size");
    views
}

/// A measurement that needs the very pixels the reviewer sees.
pub(crate) fn layout_pixels<T>(
    name: &str,
    seed: Seed,
    prepare: impl Fn(&mut Shell),
    measure: impl Fn(&mut Shell, &image::RgbaImage) -> T,
) -> Layout<T> {
    layouts(name, seed, |shell| {
        prepare(shell);
        let name = shell.prepare_layout(name);
        let pixels = shell.capture_pixels(&name);
        measure(shell, &pixels)
    })
}

/// Use one fresh fixture per size. Related states can each call `capture_layout`
/// and return their measurements together, without reopening the whole app.
pub(crate) fn layouts<T>(name: &str, seed: Seed, steps: impl Fn(&mut Shell) -> T) -> Layout<T> {
    Layout::at_each(|(width, height)| {
        let mut shell = Shell::sized(name, seed, width, height);
        steps(&mut shell)
    })
}

/// One part of a batch (`Shell::pointer_batch`): a platform event, or a change of the app's own
/// that comes between two events with no frame drawn (a column that is narrower from then on).
pub(crate) enum Batched {
    Input(PlatformInput),
    Then(Change),
}

/// A change of the app's own inside a batch (`Batched::Then`).
pub(crate) type Change = Box<dyn FnOnce(&mut Window, &mut gpui::App)>;

impl From<PlatformInput> for Batched {
    fn from(input: PlatformInput) -> Self {
        Self::Input(input)
    }
}

/// A part of a left-button press (`Shell::mouse`).
#[derive(Clone, Copy)]
pub(crate) enum MouseInput {
    Down,
    Move,
    /// The pointer leaves the window with the button held.
    Exit,
    Up,
}

pub(crate) use outside::OutsideWriter;

/// The two ways a test lands a change of the DM screen's file, as a sync or an editor would:
/// [`Shell::outside_change`] and [`Shell::unread_screen_change`]. They are this module's only
/// code, so nothing else in the harness can make the leave they write with.
mod outside {
    use super::Shell;
    use crate::gui::SplatRoot;

    /// The harness's leave to change the DM screen's file as a sync or an editor would
    /// (`screen::ScreenFile::outside_write`). Its field is private to this module, which holds
    /// only the two ways a test lands a change of `DM screen.json`.
    pub(crate) struct OutsideWriter(());

    impl Shell {
        /// An outside change of the active campaign's `DM screen.json` (a sync, an editor), the one
        /// way a test lands one: `bytes` go into the file; the DM screen's follower is brought to the
        /// wake it asked for, on its own clock, and the frame it asked the context's waker for comes
        /// due (it must have asked for both: a page that forgets its wake fails here); then the
        /// production poll's own timer fires, which takes that frame and runs the frame logic. The
        /// page must have read the file then, before any frame is drawn: no sleep, no other part's
        /// timer, no frame logic run by the test. One frame after it shows what it took.
        pub(crate) fn outside_change(&mut self, bytes: &[u8]) {
            let (file, before) = self.read(|root| {
                let screen = &root.app.screen;
                (
                    screen.file().expect("a campaign is open"),
                    screen.revision(),
                )
            });
            file.outside_write(&OutsideWriter(()), bytes)
                .expect("the DM screen file");
            // No settle here: a frame drawn now would read the file before the poll does.
            let root = self.root.clone();
            let (asked, waker) = self
                .cx
                .update_window(self.window, |_, _, cx| {
                    root.update(cx, |root, _| {
                        (root.app.screen.follower_to_its_wake(), root.ctx.waker())
                    })
                })
                .expect("the window");
            assert!(
                asked && waker.come_due_of(crate::screen::ASKS_FOR_ITS_WAKE),
                "the DM screen asked for the frame that reads its file"
            );
            self.cx.advance_clock(crate::gui::POLL_EVERY);
            self.cx.run_until_parked();
            assert!(
                self.read(|root| root.app.screen.revision()) != before,
                "the page read its file at the wake it asked for, before any frame"
            );
            self.closed_after_a_frame();
        }

        /// The other way a test lands a change of the active campaign's `DM screen.json`: `bytes` go
        /// into the file and nothing reads them yet, as a sync that lands between the page's looks.
        /// The page holds the bytes it read until a commit or an Undo finds the change, or the window
        /// comes back. Call it inside one update with the act that must meet the change, so no frame
        /// and no look reads the file first. Only this and [`Self::outside_change`] write the file
        /// ([`OutsideWriter`]).
        pub(crate) fn unread_screen_change(root: &SplatRoot, bytes: &[u8]) {
            let file = root.app.screen.file().expect("a campaign is open");
            file.outside_write(&OutsideWriter(()), bytes)
                .expect("the DM screen file");
        }
    }
}

impl MouseInput {
    pub(crate) fn event(
        self,
        at: Point<Pixels>,
        modifiers: Modifiers,
        button: MouseButton,
    ) -> PlatformInput {
        match self {
            Self::Down => pointer::down(at, button, modifiers, 1),
            Self::Move => pointer::moved(at, Some(button), modifiers),
            Self::Exit => PlatformInput::MouseExited(gpui::MouseExitEvent {
                position: at,
                pressed_button: Some(button),
                modifiers,
            }),
            Self::Up => pointer::up(at, button, modifiers, 1),
        }
    }
}

/// Raw pointer events for tests that choose when to dispatch and draw each frame.
pub(crate) mod pointer {
    use super::*;

    pub(crate) fn down(
        position: Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
        click_count: usize,
    ) -> PlatformInput {
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        })
    }

    pub(crate) fn up(
        position: Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
        click_count: usize,
    ) -> PlatformInput {
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position,
            modifiers,
            click_count,
        })
    }

    pub(crate) fn click(
        position: Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
        count: usize,
    ) -> [PlatformInput; 2] {
        [
            down(position, button, modifiers, count),
            up(position, button, modifiers, count),
        ]
    }

    pub(crate) fn moved(
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
        modifiers: Modifiers,
    ) -> PlatformInput {
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button,
            modifiers,
        })
    }

    pub(crate) fn hover(position: Point<Pixels>) -> PlatformInput {
        moved(position, None, Modifiers::default())
    }
}

enum Settle {
    Quiet,
    Action,
    Input { sent: u64, typing: Option<u64> },
}

/// The app in a headless window.
pub(crate) struct Shell {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    root: Entity<SplatRoot>,
    _home: tempfile::TempDir,
    profile: profile::Profile,
    /// `layout_resized` prepares the page: a check of its size would run at one size of six.
    at_one_size: bool,
}

pub(crate) enum Exit {
    Close,
    Quit,
    /// Drop the window without calling the close handler.
    Crash,
}

/// The character cache of this test process: one folder for every shell
/// (`hermetic::closed::use_cache_root` takes one root per process). Each campaign's characters
/// are kept apart inside it by the campaign's id.
pub(crate) fn character_cache() -> PathBuf {
    static ROOT: std::sync::OnceLock<(PathBuf, std::fs::File)> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let temp = std::env::temp_dir();
        remove_ended_caches(&temp);
        let (root, lock) = owned_cache(&temp);
        crate::hermetic::closed::use_cache_root(root.clone());
        (root, lock)
    })
    .0
    .clone()
}

/// The start of a test process's cache folder name.
const CACHE_PREFIX: &str = "splat-gpui-cache-";
/// The start of a cache folder's name while it is made: the sweep does not look at it.
const CACHE_STAGING: &str = ".splat-gpui-cache-new-";
/// The file in a cache folder that its process holds locked (exclusive) while it runs.
const CACHE_LOCK: &str = "owner.lock";

/// A new cache folder in `temp`, and its `owner.lock` locked by this process until it ends: the
/// kernel lets go of the lock at the exit or a kill. The folder is locked before it gets its name,
/// so no folder under that name is ever unlocked while its process runs (issue 1043).
#[allow(
    clippy::disallowed_methods,
    reason = "the cache folder of a test process, in the temp folder, outside every campaign"
)]
fn owned_cache(temp: &std::path::Path) -> (PathBuf, std::fs::File) {
    let staging = tempfile::Builder::new()
        .prefix(CACHE_STAGING)
        .tempdir_in(temp)
        .expect("the character cache")
        .keep();
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(staging.join(CACHE_LOCK))
        .expect("the cache lock");
    lock.try_lock().expect("a new lock is free");
    let name = staging
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(CACHE_STAGING))
        .expect("a staging name");
    let root = temp.join(format!("{CACHE_PREFIX}{name}"));
    std::fs::rename(&staging, &root).expect("the character cache");
    (root, lock)
}

/// Removes the cache folders in `temp` whose process has ended: those whose `owner.lock` this
/// process can lock at once. A process cannot remove its own folder (a static is never dropped),
/// so the first shell of the next one does. A folder with no lock file is not removed.
#[allow(
    clippy::disallowed_methods,
    reason = "the cache folder of a test process, in the temp folder, outside every campaign"
)]
fn remove_ended_caches(temp: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(CACHE_PREFIX)
        {
            continue;
        }
        let Ok(lock) = std::fs::File::open(entry.path().join(CACHE_LOCK)) else {
            continue;
        };
        if lock.try_lock().is_ok() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// A scenario's first id, from its name, so ids and dice repeat from run to run.
fn first_uuid(name: &str) -> u128 {
    // FNV-1a, 128 bits.
    let mut hash: u128 = 0x6c62272e07bb014262b821756295c58d;
    for byte in name.bytes() {
        hash ^= u128::from(byte);
        hash = hash.wrapping_mul(0x0000000001000000000000000000013B);
    }
    hash.max(1)
}

impl Shell {
    /// The app at 1200×800 over `seed`'s fixture.
    pub(crate) fn new(name: &str, seed: Seed) -> Self {
        let (width, height) = super::WINDOW_SIZE;
        Self::sized(name, seed, width, height)
    }

    /// A compact window for the 960×640 scenarios.
    pub(crate) fn small(name: &str, seed: Seed) -> Self {
        let (width, height) = super::WINDOW_MIN_SIZE;
        Self::sized(name, seed, width, height)
    }

    pub(crate) fn sized(name: &str, seed: Seed, width: f32, height: f32) -> Self {
        Self::with_size(name, seed, size(px(width), px(height)))
    }

    pub(crate) fn show_page(&mut self, page: crate::Page) {
        self.update(|root, _, cx| root.show_page(page, cx));
    }

    /// The app at `window` size over `seed`'s fixture.
    pub(crate) fn with_size(name: &str, seed: Seed, window: Size<Pixels>) -> Self {
        let started = profile::start();
        crate::hermetic::closed::repeatable_uuids(first_uuid(name));
        crate::hermetic::closed::clear_next_folder();
        let (home, world) = fixture::open(name, seed);
        let app = world.app();
        let fixture = profile::micros(started);
        let mut shell = Self::over(app, home, window);
        shell.profile.fixture_us = fixture;
        shell
    }

    /// The app over a state the test built itself.
    pub(crate) fn over(app: Splat, home: tempfile::TempDir, window: Size<Pixels>) -> Self {
        let started = profile::start();
        // The shell owns the frame clock and holds it still: a timer of the frame logic (a
        // page's look at the disk, its folder scan) comes due only when the test moves it
        // (`advance_clock`), never because the machine is slow.
        splat_design::frame_clock::hold();
        // A Trash of the shell's own, beside its campaigns (on their disk), never this
        // computer's: a deleted recording goes there.
        let data = home.path().join(".data");
        std::fs::create_dir_all(&data).expect("the data folder of the shell");
        splat_campaign::file_batch::trash::set_test_trash(
            splat_campaign::file_batch::trash::TestTrash {
                data: Some(data),
                top: None,
            },
        );
        let text_system = Arc::new(
            gpui_renderer_wgpu::CosmicTextSystem::new_without_system_fonts(
                super::theme::family::UI,
            ),
        );
        let mut cx =
            HeadlessAppContext::with_platform(text_system, Arc::new(()), renderer::current);
        cx.update(super::init);
        let mut root = None;
        let handle = cx
            .open_window(window, |window, cx| {
                let view = cx.new(|cx| SplatRoot::new(app, window, cx));
                root = Some(view.clone());
                cx.new(|cx| gpui_component::Root::new(view, window, cx))
            })
            .expect("a headless window");
        // One device pixel per pixel, as the reference captures (`*__1200x800.png`).
        cx.simulate_window_scale_factor_change(handle.into(), 1.0);
        // The window has the system's focus, as the DM's window does: a focused field shows
        // its caret (gpui-component draws it only in the active window).
        cx.update_window(handle.into(), |_, window, _| window.activate_window())
            .expect("the window");
        let mut shell = Self {
            cx,
            window: handle.into(),
            root: root.expect("the root view"),
            _home: home,
            profile: profile::Profile::default(),
            at_one_size: false,
        };
        shell.profile.window_us = profile::micros(started);
        shell.after_action();
        shell
    }

    /// Close this app and start it again over the same folder (`name` is the scenario's name it
    /// was built with), at the same window size: what this computer remembers (`ui_state`) and
    /// the campaigns are read again, as at a restart. The close is the window's close button's
    /// (`should_close`: an edit in its pause is saved), and nothing may be left to lose.
    pub(crate) fn reopen(self, name: &str) -> Self {
        self.restart(name, Exit::Close)
    }

    pub(crate) fn restart(mut self, name: &str, exit: Exit) -> Self {
        let window = self.size();
        match exit {
            Exit::Close => assert!(self.close_window(), "the app closes with nothing to lose"),
            Exit::Quit => {
                self.dispatch_key(self.key("ctrl-q"));
                assert!(
                    self.idle_until_closed(Duration::ZERO),
                    "Ctrl+Q closed the window"
                );
            }
            Exit::Crash => {}
        }
        self.restart_after_close(name, window)
    }

    /// Reopen after a choice in the close prompt has already closed the window.
    pub(crate) fn restart_after_close(mut self, name: &str, window: Size<Pixels>) -> Self {
        let home = std::mem::replace(&mut self._home, tempfile::tempdir().expect("a test folder"));
        drop(self);
        let app = World::existing(&home.path().join(name)).app();
        Self::over(app, home, window)
    }

    /// The DM drags the window to another size.
    fn resize(&mut self, (width, height): (f32, f32)) {
        self.in_window(|window, cx| {
            window.resize(size(px(width), px(height)));
            window.bounds_changed(cx);
        });
    }

    /// The words and controls of this frame, with their places.
    fn shown(&mut self) -> Vec<(String, Bounds<Pixels>)> {
        let mut shown = self.texts();
        kit::probe::for_each_target(|name, bounds| shown.push((name.to_owned(), bounds)));
        shown
    }

    /// The page shows what it showed `before`, so one window can stand for six.
    #[track_caller]
    fn expect_shown(&mut self, before: &[(String, Bounds<Pixels>)], act: &str) {
        let now = self.shown();
        let only = |these: &[(String, Bounds<Pixels>)], those: &[(String, Bounds<Pixels>)]| {
            let these = these.iter().filter(|shown| !those.contains(shown));
            these.cloned().collect::<Vec<_>>()
        };
        assert!(
            now == before,
            "{act} changed the page, so the sizes do not show one state: use `layout`. \
             Gone: {:?}. New: {:?}",
            only(before, &now),
            only(&now, before)
        );
    }

    /// Press the platform close button. A veto can open the save dialog.
    pub(crate) fn close_window(&mut self) -> bool {
        let closed = self.cx.simulate_close(self.window);
        if closed {
            self.cx.run_until_parked();
            assert!(self.cx.update_window(self.window, |_, _, _| ()).is_err());
        } else {
            self.after_action();
        }
        closed
    }

    pub(crate) fn screen_reader(&mut self) {
        self.cx.activate_accessibility(self.window);
        self.after_action();
    }

    pub(crate) fn accessibility_tree(&mut self) -> serde_json::Value {
        self.update_root(|_, window, _| {
            serde_json::from_str(&window.debug_a11y_tree_json().expect("active screen reader"))
                .unwrap()
        })
    }

    /// Read a control from GPUI after `screen_reader`, independently of its test targets.
    pub(crate) fn accessible(&mut self, role: &str, label: &str) -> serde_json::Value {
        self.accessibility_tree()["nodes"]
            .as_object()
            .unwrap()
            .values()
            .map(|node| &node["aria"])
            .find(|aria| aria["role"] == role && aria["label"] == label)
            .unwrap_or_else(|| panic!("missing accessible {role} {label:?}"))
            .clone()
    }

    /// Move the held frame clock on by `by` (`over`): the frame logic's timers that end in that
    /// time come due at the next frame.
    pub(crate) fn advance_clock(&mut self, by: Duration) {
        splat_design::frame_clock::advance(by);
    }

    /// One quiet frame, including any reads it starts. Display callbacks belong to
    /// `display_frame` and `asked_frames`.
    pub(crate) fn settle(&mut self) {
        self.finish_frames(Settle::Quiet);
    }

    /// Layout can set a scroll offset during paint. Draw its result, then follow
    /// changing controls and text through at most four frames in all.
    fn after_action(&mut self) {
        self.finish_frames(Settle::Action);
    }

    /// GPUI draws a dirty window as the input's effects end. An isolated
    /// editor can use that frame once its controls and text are in place.
    fn type_and_settle(&mut self, input: impl FnOnce(&mut Self) -> u64) {
        let before = FRAMES.get().drawn;
        let sent = input(self);
        self.finish_frames(Settle::Input {
            sent,
            typing: Some(before),
        });
    }

    fn finish_frames(&mut self, frames: Settle) {
        self.cx.run_until_parked();
        // The first post-handler draw can settle a stable layout. A dispatch
        // can draw before the event too, so only credit a later frame of this
        // window. A silent update still needs a draw.
        let first = match frames {
            Settle::Quiet => (1, 1),
            Settle::Input { sent, typing }
                if self.read(|root| kit::probe::drawn() == Some(root.probe_window)) =>
            {
                let drawn = FRAMES.get().drawn;
                let missing = usize::from(drawn <= sent);
                if !self.read(|root| root.pages.reader.isolated) {
                    (missing, 4)
                } else if typing.is_some_and(|before| drawn > before) {
                    (0, 1)
                } else {
                    (missing + 1, 4)
                }
            }
            _ => (2, 4),
        };
        for pass in 0..=10 {
            let (minimum, maximum) = if pass == 0 { first } else { (2, 4) };
            for frame in 0..maximum {
                if frame >= minimum && !kit::probe::layout_changed() {
                    break;
                }
                self.draw();
                self.profile.settle_draws += 1;
                self.cx.run_until_parked();
            }
            if !self.read(|root| BACKGROUND_READS.iter().any(|read| (read.busy)(root))) {
                return;
            }
            assert!(pass < 10, "background reads did not settle");
            self.update_root(|root, _, _| {
                for read in BACKGROUND_READS {
                    if (read.busy)(root) {
                        (read.wait)(root);
                    }
                }
            });
            self.cx.run_until_parked();
        }
    }

    /// Exactly one full draw. No tasks or display callbacks run between draws.
    fn draw(&mut self) {
        let started = profile::start();
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("the window");
        self.profile.draw_us += profile::micros(started);
    }

    /// Let `time` pass on the app's clock and run what is due (the poll timer), with no frame
    /// drawn by the test; whether the window has closed.
    pub(crate) fn idle_until_closed(&mut self, time: Duration) -> bool {
        self.cx.advance_clock(time);
        self.cx.run_until_parked();
        self.cx.update_window(self.window, |_, _, _| ()).is_err()
    }

    /// Run a frame; whether the window has closed (a frame's logic can remove it).
    pub(crate) fn closed_after_a_frame(&mut self) -> bool {
        self.cx.run_until_parked();
        let drawn = self.cx.update_window(self.window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        self.cx.run_until_parked();
        drawn.is_err() || self.cx.update_window(self.window, |_, _, _| ()).is_err()
    }

    /// One display frame `time` after the last: the app's clock moves on and the window is
    /// drawn once (a frame an animation asked for).
    pub(crate) fn display_frame(&mut self, time: Duration) {
        self.cx.advance_clock(time);
        self.cx.simulate_frame(self.window);
        self.cx.run_until_parked();
    }

    /// An outside change of the campaign's file `name` (a note edited in Obsidian, a sync), read
    /// the way the app reads it, with no flag set by the test: `bytes` go into the file, the
    /// window gets the focus back (`focus_window_again`), the app's check of the files finds the
    /// change, and the content loads again in the background. It waits for that background work
    /// until `took` says the app holds the NEW bytes of that file (what the app shows of it: a
    /// line of the note, a hash the index keeps), not only for a new load, which a load already
    /// in flight could give with the old bytes. It fails when the app did not take them.
    pub(crate) fn outside_change_of(
        &mut self,
        name: &str,
        bytes: &[u8],
        took: impl Fn(&SplatRoot) -> bool,
    ) {
        self.changed_on_disk(name, bytes, took, Self::focus_window_again);
    }

    /// `outside_change_of`, for a change the app reads while the DM stays in its window (a sync
    /// that lands during play, found at the app's next check of the files): the window keeps
    /// the focus, so what is open in it (a field, a menu) stays open. The check is the one the
    /// window's return asks for (`Splat::check_files`).
    pub(crate) fn synced_change_of(
        &mut self,
        name: &str,
        bytes: &[u8],
        took: impl Fn(&SplatRoot) -> bool,
    ) {
        self.changed_on_disk(name, bytes, took, |shell| {
            shell.update(|root, _, _| root.app.check_files());
        });
    }

    /// The one body of an outside change: write `bytes`, let `check` ask for the app's check of
    /// the files, then wait for the background loads until `took`.
    fn changed_on_disk(
        &mut self,
        name: &str,
        bytes: &[u8],
        took: impl Fn(&SplatRoot) -> bool,
        check: impl FnOnce(&mut Self),
    ) {
        let folder = self.campaign().path;
        assert!(
            !self.read(&took),
            "the app does not hold the new bytes of {name} before they are written"
        );
        splat_campaign::file_batch::outside::write(folder.join(name), bytes)
            .expect("the file in the campaign");
        check(self);
        assert!(
            self.read(&took),
            "the app read the new bytes of {name} through its own check of the files"
        );
    }

    /// Give a worker real time to run before advancing the UI clock to poll its result.
    #[must_use = "false means that the wait ran out: use `wait_until`, or assert it"]
    pub(crate) fn poll_until(
        &mut self,
        attempts: usize,
        mut ready: impl FnMut(&mut Self) -> bool,
    ) -> bool {
        for _ in 0..attempts {
            if ready(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
            self.wait(Duration::from_millis(50));
        }
        ready(self)
    }

    /// Let `time` pass (timers, the background poll), then settle.
    pub(crate) fn wait(&mut self, time: Duration) {
        self.cx.advance_clock(time);
        self.after_action();
    }

    /// Wait for a job outside `BACKGROUND_READS`, failing if it never finishes.
    #[track_caller]
    pub(crate) fn wait_until(&mut self, why: &str, ready: impl Fn(&SplatRoot) -> bool) {
        assert!(
            self.poll_until(400, |shell| shell.read(&ready)),
            "the wait ran out: {why}"
        );
    }

    /// Another window takes the focus, and the app's window gets it back: the DM came back from
    /// Obsidian or a file manager.
    pub(crate) fn focus_window_again(&mut self) {
        struct Away;
        impl gpui::Render for Away {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
                gpui::Empty
            }
        }
        let away = self
            .cx
            .open_window(size(px(10.0), px(10.0)), |_, cx| cx.new(|_| Away))
            .expect("another window");
        let activate = |cx: &mut HeadlessAppContext, window: AnyWindowHandle| {
            cx.update_window(window, |_, window, _| window.activate_window())
                .expect("the window");
            cx.run_until_parked();
        };
        activate(&mut self.cx, away.into());
        activate(&mut self.cx, self.window);
        self.cx
            .update_window(away.into(), |_, window, _| window.remove_window())
            .expect("the other window");
        self.after_action();
    }

    /// Run `act` in a second window of this app, which draws nothing, then close that window: what
    /// one window holds (an open menu, a dialog) is not another's.
    pub(crate) fn in_another_window<R>(
        &mut self,
        act: impl FnOnce(&mut Window, &mut gpui::App) -> R,
    ) -> R {
        struct Other;
        impl gpui::Render for Other {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
                // A row of tabs, so the window has rows kept for it (`kit::tabs`).
                kit::Segmented::new("elsewhere-tabs", ["One", "Two"], 0)
            }
        }
        let other: AnyWindowHandle = self
            .cx
            .open_window(size(px(10.0), px(10.0)), |_, cx| cx.new(|_| Other))
            .expect("another window")
            .into();
        self.cx.run_until_parked();
        let result = self
            .cx
            .update_window(other, |_, window, cx| act(window, cx))
            .expect("the other window");
        self.cx
            .update_window(other, |_, window, _| window.remove_window())
            .expect("the other window");
        self.after_action();
        result
    }

    /// Read GPUI entities without updating the root, running tasks or drawing.
    pub(crate) fn inspect<R>(&self, read: impl FnOnce(&App) -> R) -> R {
        self.cx.read_entity(&self.root, |_, cx| read(cx))
    }

    pub(crate) fn clipboard_text(&self) -> Option<String> {
        self.inspect(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
    }

    /// Read the root's state.
    pub(crate) fn read<R>(&mut self, read: impl FnOnce(&SplatRoot) -> R) -> R {
        self.cx.read_entity(&self.root, |root, _| read(root))
    }

    /// Inspect the window on the current frame, without dispatching or settling.
    pub(crate) fn read_window<R>(&mut self, read: impl FnOnce(&Window, &App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| read(window, cx))
            .expect("the window")
    }

    pub(crate) fn read_root_window<R>(
        &mut self,
        read: impl FnOnce(&SplatRoot, &Window, &App) -> R,
    ) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| {
                read(self.root.read(cx), window, cx)
            })
            .expect("the window")
    }

    /// Change the root's state as an event does, with no settle: GPUI's test mode draws the
    /// window once as the change's effects end, when it made the window dirty. The frames asked
    /// for before it are delivered first, as the platform would have by then, so `asked_frames`
    /// after it gives only the frames that this change asked for.
    pub(crate) fn update_unsettled<R>(
        &mut self,
        update: impl FnOnce(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) -> R,
    ) -> R {
        self.asked_frames();
        self.update_root(update)
    }

    /// The frames the app asked for, as the platform delivers them: what it scheduled for the
    /// next frame runs, and GPUI's test mode draws the window when that made it dirty; again,
    /// while it asks (at most 8 times). Nothing here refreshes the window, and `settle` delivers
    /// none of these.
    pub(crate) fn asked_frames(&mut self) {
        for _ in 0..8 {
            self.cx.run_until_parked();
            let ran = self
                .cx
                .update_window(self.window, |_, window, cx| window.simulate_next_frame(cx))
                .expect("the window");
            if ran == 0 {
                break;
            }
        }
        self.cx.run_until_parked();
    }

    pub(crate) fn read_app<R>(&mut self, read: impl FnOnce(&crate::Splat) -> R) -> R {
        self.read(|root| read(&root.app))
    }

    // Frequent observations. Each reads the current frame without dispatching events.
    pub(crate) fn page(&mut self) -> crate::Page {
        self.read_app(|app| app.page)
    }

    pub(crate) fn lookup_open(&mut self) -> bool {
        self.read_app(|app| app.lookup.open)
    }

    pub(crate) fn notes_open(&mut self) -> bool {
        self.read_app(|app| app.sessions.notes_open)
    }

    pub(crate) fn due_count(&mut self) -> usize {
        self.read_app(|app| app.trackers.due())
    }

    pub(crate) fn library_dirty(&mut self) -> bool {
        self.read_app(|app| app.library.dirty())
    }

    pub(crate) fn selected_world_note(&mut self) -> Option<uuid::Uuid> {
        self.read_app(|app| app.world_page.selected())
    }

    pub(crate) fn library_source_open(&mut self) -> bool {
        self.read_app(|app| app.library.source_open())
    }

    pub(crate) fn encounter_dirty(&mut self) -> bool {
        self.read_app(|app| app.encounters.encounter_dirty())
    }

    pub(crate) fn encounter_editor_open(&mut self) -> bool {
        self.read_app(|app| app.encounters.editor_open())
    }

    pub(crate) fn library_draft(&mut self) -> String {
        self.read_app(|app| app.library.draft_text().to_owned())
    }

    pub(crate) fn trackers_open(&mut self) -> bool {
        self.read_app(|app| app.lookup.on_trackers())
    }

    pub(crate) fn lookup_query(&mut self) -> String {
        self.read_app(|app| app.lookup.query().to_owned())
    }

    pub(crate) fn library_search(&mut self) -> String {
        self.read_app(|app| app.library.search_text().to_owned())
    }

    pub(crate) fn selected_session(&mut self) -> Option<uuid::Uuid> {
        self.read_app(|app| app.sessions.gv_selected())
    }

    /// The campaign the fixture has open.
    pub(crate) fn campaign(&mut self) -> crate::persistence::Campaign {
        self.read_app(|app| app.campaigns.active_campaign().expect("a campaign is open"))
    }

    pub(crate) fn read_run<R>(&mut self, read: impl FnOnce(&crate::encounter_run::Run) -> R) -> R {
        self.read_app(|app| read(app.encounters.run().expect("an open run")))
    }

    pub(crate) fn lookup_entry_name(&mut self) -> Option<String> {
        self.read_app(|app| {
            let crate::lookup::panel_view::Showing::Entry(at) = app.lookup.showing() else {
                return None;
            };
            app.lookup
                .index()?
                .items
                .get(at)
                .map(|item| item.entry.name.clone())
        })
    }

    #[track_caller]
    pub(crate) fn expect_campaign_content(&mut self) {
        assert!(
            !self.read_app(|app| app.campaign_content.loading()),
            "campaign content is still loading"
        );
    }

    pub(crate) fn target_starting<'a>(&mut self, prefix: impl Into<Query<'a>>) -> String {
        let prefix = prefix.into();
        self.own_frame();
        prefix.starting().unwrap_or_else(|| {
            panic!(
                "no target starts with {prefix:?}. Targets: {:?}",
                kit::probe::names()
            )
        })
    }

    pub(crate) fn click_starting(&mut self, prefix: &str) {
        let name = self.target_starting(prefix);
        self.click(&name);
    }

    /// The accessible name under an attack tile includes its dice and total.
    pub(crate) fn attack_preview(&mut self, attack: &str) -> Option<String> {
        self.own_frame();
        let label = format!(", {attack}: to hit ");
        kit::probe::unique_name(|name| name.contains(&label))
    }

    pub(crate) fn update_app<R>(&mut self, update: impl FnOnce(&mut crate::Splat) -> R) -> R {
        self.update(|root, _, _| update(&mut root.app))
    }

    /// Change the root, notify its observers, then settle the window.
    pub(crate) fn update_and_notify<R>(&mut self, change: impl FnOnce(&mut SplatRoot) -> R) {
        self.update(|root, _, cx| {
            change(root);
            cx.notify();
        });
    }

    /// Change the root's state (a test's setup), then settle.
    pub(crate) fn update<R>(
        &mut self,
        update: impl FnOnce(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) -> R,
    ) -> R {
        let root = self.root.clone();
        self.in_window(|window, cx| root.update(cx, |root, cx| update(root, window, cx)))
    }

    /// Change the root's state in the window, and nothing more.
    fn update_root<R>(
        &mut self,
        update: impl FnOnce(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) -> R,
    ) -> R {
        let root = self.root.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                root.update(cx, |root, cx| update(root, window, cx))
            })
            .expect("the window")
    }

    /// Act in the window as an event does, with no entity held (a kit handle's own act, which
    /// may update the root), then settle. Nothing draws while `act` runs.
    pub(crate) fn in_window<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let (result, sent) = self
            .cx
            .update_window(self.window, |_, window, cx| {
                (act(window, cx), FRAMES.get().drawn)
            })
            .expect("the window");
        self.after_dispatch(sent);
        result
    }

    /// The kit's text the last frame laid out in view (kit text, Markdown words, message
    /// words), in paint order, with the part of its bounds inside its clip and under no dialog.
    /// It proves layout in view, not ink: a check that the DM can see words also reads the
    /// pixels (`screenshot`).
    pub(crate) fn texts(&mut self) -> Vec<(String, Bounds<Pixels>)> {
        self.own_frame();
        kit::probe::texts()
    }

    pub(crate) fn text_bounds(&mut self, matches: impl Fn(&str) -> bool) -> Option<Bounds<Pixels>> {
        self.own_frame();
        kit::probe::text_bounds(matches)
    }

    /// Identify a single run of visible text by its words and position.
    pub(crate) fn unique_text(
        &mut self,
        matches: impl Fn(&str, Bounds<Pixels>) -> bool,
    ) -> Option<(String, Bounds<Pixels>)> {
        self.own_frame();
        kit::probe::unique_text(matches)
    }

    pub(crate) fn expect_text(&mut self, query: Query<'_>) -> Bounds<Pixels> {
        self.own_frame();
        query.text()
    }

    pub(crate) fn visible_words(&mut self) -> impl Iterator<Item = String> + use<> {
        self.texts().into_iter().map(|(words, _)| words)
    }

    /// Whether a whole text part shows these words.
    pub(crate) fn shows_text(&mut self, words: &str) -> bool {
        self.has_text(|text| text == words)
    }

    /// The copy receipt belongs to one row, even when other rows have the same commands.
    #[track_caller]
    pub(crate) fn expect_copied_on(&mut self, name: &str) {
        let row = self.expect_unclipped(name);
        let mut receipts = self
            .texts()
            .into_iter()
            .filter(|(text, _)| text == "Copied");
        let (_, receipt) = receipts.next().expect("the copied row says Copied");
        assert!(receipts.next().is_none(), "only the copied row says Copied");
        assert!(
            receipt.center().y >= row.top() && receipt.center().y <= row.bottom(),
            "Copied is on {name}: {receipt:?} beside {row:?}"
        );
    }

    /// Whether any visible text part matches the predicate.
    pub(crate) fn has_text(&mut self, matches: impl Fn(&str) -> bool) -> bool {
        self.own_frame();
        kit::probe::has_text(matches)
    }

    pub(crate) fn show_preview(&mut self, preview: super::pages::reader::Preview) {
        self.update(|root, _, cx| {
            root.pages.reader.preview = Some(preview);
            cx.notify();
        });
    }

    /// Whether the frame laid out a target with this name.
    pub(crate) fn has_target(&mut self, name: &str) -> bool {
        self.own_frame();
        kit::probe::has_target(name)
    }

    /// Where the target `name` was last laid out (see the module's doc for names).
    pub(crate) fn bounds(&mut self, name: &str) -> Option<Bounds<Pixels>> {
        self.own_frame();
        kit::probe::find(name)
    }

    #[track_caller]
    pub(crate) fn expect_no_target(&mut self, name: &str, reason: &str) {
        assert!(
            !self.has_target(name),
            "{reason}: found target {name:?} among {:?}",
            kit::probe::names()
        );
    }

    #[track_caller]
    pub(crate) fn expect_bounds<'a>(
        &mut self,
        name: impl Into<Query<'a>>,
        reason: &str,
    ) -> Bounds<Pixels> {
        self.own_frame();
        name.into().bounds(reason)
    }

    /// Count complete rows by their target ids. A partly visible row and rows laid out beyond
    /// the scroll view do not count.
    pub(crate) fn whole_rows(&mut self, id_prefix: &str) -> usize {
        self.own_frame();
        let window = Bounds::new(Default::default(), self.size());
        kit::probe::whole_targets(&format!("id:{id_prefix}"), window)
    }

    #[track_caller]
    fn expect_each_size(&self) {
        assert!(
            !self.at_one_size,
            "`layout_resized` prepares the page at one size: check it in `measure`, or use `layout`"
        );
    }

    /// Require the whole control in the current view. Never scroll to make it fit.
    #[track_caller]
    pub(crate) fn expect_unclipped<'a>(&mut self, name: impl Into<Query<'a>>) -> Bounds<Pixels> {
        let name = name.into();
        self.expect_each_size();
        self.own_frame();
        let (bounds, mask) = name.control();
        let room = mask.intersect(&Bounds::new(Default::default(), self.size()));
        assert!(
            kit::probe::layout::unclipped(bounds, room),
            "{name:?} has bounds {bounds:?} in {room:?}, pixels outside [left, top, right, bottom] {:?}",
            kit::probe::layout::overflow(bounds, room)
        );
        bounds
    }

    /// The probe's records are of this shell's window: when another shell on this thread drew
    /// last, this window draws again first. Every read of the records goes through here.
    fn own_frame(&mut self) {
        let window = self.read(|root| root.probe_window);
        if kit::probe::drawn() != Some(window) {
            self.draw();
        }
    }

    /// Press (down and up) the middle of the target `name`, then settle. A target whose middle
    /// its scroll view hides is first scrolled into view with the wheel, as the DM would; one
    /// that no scroll brings into view fails the test, so no test presses what the DM cannot see.
    pub(crate) fn click<'a>(&mut self, name: impl Into<Query<'a>>) {
        let at = self.scroll_into_view(name);
        self.click_at(at);
    }

    /// Follow a path of named controls, settling after each click.
    pub(crate) fn click_through(&mut self, names: &[&str]) {
        for name in names {
            self.click(name);
        }
    }

    pub(crate) fn choose_menu(&mut self, trigger: &str, item: &str) {
        self.click(trigger);
        self.click(Query::menu(item));
    }

    /// Click a field, then type with the selection that the click leaves in it.
    pub(crate) fn type_in(&mut self, name: &str, words: &str) {
        self.click(name);
        self.type_text(words);
    }

    /// Replace a field's contents through its normal keyboard path.
    pub(crate) fn replace_in<'a>(&mut self, name: impl Into<Query<'a>>, words: &str) {
        self.click(name);
        self.press("ctrl-a");
        self.type_text(words);
    }

    /// The middle of the target `name`, scrolled into its view first (see `click`).
    pub(crate) fn scroll_into_view<'a>(&mut self, name: impl Into<Query<'a>>) -> Point<Pixels> {
        self.own_frame();
        let name = name.into();
        let window = self.size();
        let (mut bounds, mut view) = name.control();
        'scrolls: for _ in 0..40 {
            let middle = bounds.center();
            if view.contains(&middle) {
                return middle;
            }
            // A touchpad's scroll by the distance to the target, with the pointer where the DM
            // would put it: in the seen part nearest to the target, one pixel inside. A target
            // clipped away whole has no seen part to point at: then the places up its column,
            // inside the window, are tried until one scrolls it.
            let near = |at: Pixels, from: Pixels, to: Pixels| {
                if at >= to {
                    to - px(1.0)
                } else if at <= from {
                    from + px(1.0)
                } else {
                    at
                }
            };
            let seen = view.size.width > px(1.0)
                && view.size.height > px(1.0)
                && view.intersects(&Bounds::new(point(px(0.0), px(0.0)), window));
            let places: Vec<Point<Pixels>> = if seen {
                vec![point(
                    near(middle.x, view.left(), view.right()),
                    near(middle.y, view.top(), view.bottom()),
                )]
            } else {
                let x = near(middle.x, px(0.0), window.width);
                let from = near(middle.y, px(0.0), window.height);
                (0..)
                    .map(|step| from - px(24.0 * step as f32))
                    .take_while(|y| *y > px(0.0))
                    .map(|y| point(x, y))
                    .collect()
            };
            // The app multiplies a touchpad's scroll by the DM's speed (`gui::touchpad`): ask
            // for the distance over that factor, so the scroll lands on the target.
            let factor = self.read(|root| root.app.touchpad_speed.factor());
            for at in places {
                let by = point((at.x - middle.x) / factor, (at.y - middle.y) / factor);
                self.scroll(at, ScrollDelta::Pixels(by), Modifiers::default());
                let (moved, now) = name.control();
                if moved != bounds {
                    (bounds, view) = (moved, now);
                    continue 'scrolls;
                }
            }
            break;
        }
        panic!(
            "The target {name:?} at {bounds:?} is outside the part of the window it can be seen \
             in ({view:?}), and scrolling does not bring it in: the DM could not press it"
        )
    }

    /// Press the target `name` that closes the window (the close prompt's `Save and close` or
    /// `Close and lose changes`): true when the window is gone after it. No settle follows, as there
    /// is no window left to draw.
    pub(crate) fn click_to_close(&mut self, name: &str) -> bool {
        let at = self.scroll_into_view(name);
        for input in pointer::click(at, MouseButton::Left, Modifiers::default(), 1) {
            let _ = self.cx.update_window(self.window, |_, window, cx| {
                window.dispatch_event(input, cx);
            });
            self.cx.run_until_parked();
        }
        let id = self.window.window_id();
        !self
            .cx
            .update(|cx| cx.windows().iter().any(|window| window.window_id() == id))
    }

    /// The test's own folder: the campaigns, the Library's packages and the settings live in it.
    pub(crate) fn home(&self) -> &std::path::Path {
        self._home.path()
    }

    fn dispatch(&mut self, input: PlatformInput) -> u64 {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.dispatch_event(input, cx);
                FRAMES.get().drawn
            })
            .expect("the window")
    }

    fn after_dispatch(&mut self, sent: u64) {
        self.finish_frames(Settle::Input { sent, typing: None });
    }

    fn send_and_settle(&mut self, input: PlatformInput) {
        let sent = self.dispatch(input);
        self.after_dispatch(sent);
    }

    /// Press at a place in the window, then settle.
    pub(crate) fn click_at(&mut self, position: gpui::Point<Pixels>) {
        self.click_at_with(position, Modifiers::default());
    }

    /// Press at a place in the window with `modifiers` held (a Ctrl+click), then settle.
    pub(crate) fn click_at_with(&mut self, position: gpui::Point<Pixels>, modifiers: Modifiers) {
        self.button_at(position, MouseButton::Left, modifiers);
    }

    /// Stop on the frame GPUI drew in response to the release. No refresh, idle
    /// work or fallback to the previous frame. Call `settle` for the later state.
    #[track_caller]
    pub(crate) fn click_first_frame<'a>(&mut self, name: impl Into<Query<'a>>) {
        let at = self.scroll_into_view(name);
        let sent = self.dispatch_click(at, MouseButton::Left, Modifiers::default());
        assert_eq!(
            (kit::probe::drawn(), FRAMES.get().drawn),
            (Some(self.read(|root| root.probe_window)), sent + 1),
            "expected the first frame after release"
        );
    }

    /// Press and let go `button` at a place in the window (a side button's Back), then settle.
    pub(crate) fn button_at(
        &mut self,
        position: gpui::Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
    ) {
        let sent = self.dispatch_click(position, button, modifiers);
        self.after_dispatch(sent);
    }

    fn dispatch_click(
        &mut self,
        position: gpui::Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
    ) -> u64 {
        let [down, up] = pointer::click(position, button, modifiers, 1);
        self.dispatch(down);
        self.cx.run_until_parked();
        self.dispatch(up)
    }

    /// Files from another program dropped at `at` (`ExternalPaths`), as the platform sends a
    /// drop: they enter the window, move over it (`hold_files`), and land. Then settle.
    pub(crate) fn drop_files(&mut self, at: Point<Pixels>, paths: &[&str]) {
        self.hold_files(at, paths);
        self.release_files(at);
    }

    /// Files from another program held at `at`: they enter the window and move over it. Then
    /// settle.
    pub(crate) fn hold_files(&mut self, at: Point<Pixels>, paths: &[&str]) {
        let paths = gpui::ExternalPaths(paths.iter().map(std::path::PathBuf::from).collect());
        self.file_drop(gpui::FileDropEvent::Entered {
            position: at,
            paths,
        });
        self.file_drop(gpui::FileDropEvent::Pending { position: at });
    }

    /// The held files are released at `at`, with no move there first (a drop from another
    /// program ends so). Then settle.
    pub(crate) fn release_files(&mut self, at: Point<Pixels>) {
        self.file_drop(gpui::FileDropEvent::Submit { position: at });
    }

    /// The held files leave the window with no drop. Then settle.
    pub(crate) fn files_leave(&mut self) {
        self.file_drop(gpui::FileDropEvent::Exited);
    }

    fn file_drop(&mut self, event: gpui::FileDropEvent) {
        self.send_and_settle(PlatformInput::FileDrop(event));
    }

    /// Press at `from`, move to `to` in a few steps with the button held, and let go (a splitter's
    /// drag), then settle.
    pub(crate) fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.drag_with(from, to, Modifiers::default());
    }

    /// As `drag`, with `modifiers` held throughout (a Ctrl+drag that selects words).
    pub(crate) fn drag_with(
        &mut self,
        from: Point<Pixels>,
        to: Point<Pixels>,
        modifiers: Modifiers,
    ) {
        self.hold_and_move_with(from, to, modifiers);
        self.mouse(MouseInput::Up, to, modifiers);
    }

    /// Press at `from` and move to `to` with the button held, without letting go (a drag in
    /// progress), then settle. `release` ends it.
    pub(crate) fn hold_and_move(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.hold_and_move_with(from, to, Modifiers::default());
    }

    fn hold_and_move_with(&mut self, from: Point<Pixels>, to: Point<Pixels>, modifiers: Modifiers) {
        self.mouse(MouseInput::Down, from, modifiers);
        for step in 1..=4 {
            let along = step as f32 / 4.0;
            let position = point(
                from.x + (to.x - from.x) * along,
                from.y + (to.y - from.y) * along,
            );
            self.mouse(MouseInput::Move, position, modifiers);
        }
    }

    /// Several events against one painted frame (a press, its moves and its release quicker than
    /// a frame; the wheel among them; a change of the app's own between two: `Batched`),
    /// then settle.
    pub(crate) fn pointer_batch<E: Into<Batched>>(&mut self, events: Vec<E>) {
        self.in_window(|window, cx| {
            for part in events {
                match part.into() {
                    Batched::Input(input) => {
                        window.dispatch_event(input, cx);
                    }
                    Batched::Then(change) => change(window, cx),
                }
            }
        });
    }

    /// One part of a press with `modifiers` held, then settle: the button goes down at `at`
    /// (`MouseInput::Down`), the pointer moves to `at` with it held (`Move`), leaves the window
    /// (`Exit`), or the button comes up at `at` (`Up`). A test splits a click this way to change things between its parts.
    pub(crate) fn mouse(&mut self, part: MouseInput, at: Point<Pixels>, modifiers: Modifiers) {
        self.send_and_settle(part.event(at, modifiers, MouseButton::Left));
    }

    /// The `count`th press of a quick series (a double press is 2) at `at`: the button goes down
    /// and up with that click count, then settle.
    pub(crate) fn click_at_count(&mut self, at: Point<Pixels>, count: usize) {
        let [down, up] = pointer::click(at, MouseButton::Left, Modifiers::default(), count);
        self.dispatch(down);
        self.send_and_settle(up);
    }

    /// Press the right button (down and up) on the middle of the target `name`, scrolled into
    /// view first as `click` does, then settle: a right-click that opens a row's menu.
    pub(crate) fn right_click(&mut self, name: &str) {
        let at = self.scroll_into_view(name);
        for input in pointer::click(at, MouseButton::Right, Modifiers::default(), 1) {
            self.send_and_settle(input);
        }
    }

    /// Let go of the left button at `at` (the end of `hold_and_move`), then settle.
    pub(crate) fn release(&mut self, at: Point<Pixels>) {
        self.mouse(MouseInput::Up, at, Modifiers::default());
    }

    /// Whether a press on the target `name` and a move with the button held start a drag. The
    /// button comes up where it went down, so nothing is dropped anywhere, then settle.
    pub(crate) fn drag_starts(&mut self, name: &str) -> bool {
        let from = self
            .bounds(name)
            .unwrap_or_else(|| panic!("No target named {name:?}"))
            .center();
        let moved = point(from.x + px(40.0), from.y + px(40.0));
        let modifiers = Modifiers::default();
        self.mouse(MouseInput::Down, from, modifiers);
        self.mouse(MouseInput::Move, moved, modifiers);
        let started = self.cx.update(|cx| cx.has_active_drag());
        self.mouse(MouseInput::Move, from, modifiers);
        self.mouse(MouseInput::Up, from, modifiers);
        started
    }

    /// Drag the target `from` to the middle of the target `to` with the left button (a row or a
    /// group dropped on a list), then settle.
    pub(crate) fn drag_target(&mut self, from: &str, to: &str) {
        let start = self
            .bounds(from)
            .unwrap_or_else(|| panic!("No target named {from:?}"))
            .center();
        let end = self
            .bounds(to)
            .unwrap_or_else(|| panic!("No target named {to:?}"))
            .center();
        self.drag(start, end);
    }

    /// Scroll at `at` by `delta`, as a touchpad (`precise`, in pixels) or a mouse wheel (lines)
    /// reports it, with `modifiers` held, then settle.
    pub(crate) fn scroll(&mut self, at: Point<Pixels>, delta: ScrollDelta, modifiers: Modifiers) {
        let input = PlatformInput::Scroll(ScrollEvent {
            position: at,
            delta,
            modifiers,
            ..Default::default()
        });
        self.send_and_settle(input);
    }

    fn key(&self, text: &str) -> Keystroke {
        let os = self.inspect(|cx| cx.platform_info().os);
        Keystroke::parse_with_os(text, os).unwrap_or_else(|_| panic!("{text:?} is not a keystroke"))
    }

    fn text_key(text: String) -> Keystroke {
        Keystroke {
            modifiers: Modifiers::default(),
            key: text.clone(),
            key_char: Some(text),
        }
    }

    fn dispatch_key(&mut self, keystroke: Keystroke) -> u64 {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.dispatch_keystroke(keystroke, cx);
                FRAMES.get().drawn
            })
            .expect("the window")
    }

    fn release_key(&mut self, keystroke: Keystroke) -> u64 {
        self.dispatch(PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }))
    }

    /// Press keys, as GPUI writes them: `"ctrl-k"`, `"escape"`, `"tab shift-tab"`. Each key goes
    /// down and then up, as a keyboard sends it: Enter or Space on a focused button presses it
    /// as the key comes up.
    pub(crate) fn press(&mut self, keystrokes: &str) {
        for text in keystrokes.split_whitespace() {
            let key = self.key(text);
            self.type_and_settle(|shell| {
                // GPUI activates buttons on Enter or Space release. Other
                // keys act on press, so a draw after key-down counts too.
                let on_release = matches!(key.key.as_str(), "enter" | "space");
                let down = shell.dispatch_key(key.clone());
                shell.cx.run_until_parked();
                let up = shell.release_key(key);
                if on_release { up } else { down }
            });
        }
    }

    /// Change the root's state, then press `keystroke` before any frame is drawn: the key acts on
    /// what the last frame drew, as a key the DM presses just as a sync lands; then settle.
    pub(crate) fn update_then_press(
        &mut self,
        update: impl FnOnce(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>),
        keystroke: &str,
    ) {
        let keystroke = self.key(keystroke);
        let up = PlatformInput::KeyUp(gpui::KeyUpEvent {
            keystroke: keystroke.clone(),
        });
        let root = self.root.clone();
        self.in_window(|window, cx| {
            root.update(cx, |root, cx| update(root, window, cx));
            window.dispatch_keystroke(keystroke, cx);
            window.dispatch_event(up, cx);
        });
    }

    /// Put the key `keystroke` down (as GPUI writes it), without letting it up, then settle.
    pub(crate) fn key_down(&mut self, keystroke: &str) {
        let sent = self.dispatch_key(self.key(keystroke));
        self.after_dispatch(sent);
    }

    /// Let the key `keystroke` up (the end of `key_down`), then settle.
    pub(crate) fn key_up(&mut self, keystroke: &str) {
        let sent = self.release_key(self.key(keystroke));
        self.after_dispatch(sent);
    }

    /// Type words into the focused field, one character at a time.
    pub(crate) fn type_text(&mut self, words: &str) {
        self.type_and_settle(|shell| {
            let mut sent = FRAMES.get().drawn;
            for character in words.chars() {
                sent = shell.dispatch_key(Self::text_key(character.to_string()));
                shell.cx.run_until_parked();
            }
            sent
        });
    }

    /// Type words into the focused field, then press `keystrokes`, with no settle and no task
    /// run between: each letter and each key is its own platform event (down, then up), whose
    /// effects end with it, and the next follows at once; then settle. A field that hands its
    /// words to their owner later than its own change event (in a task) loses the last ones
    /// here.
    ///
    /// It does not hold the draw back: GPUI's test mode draws a dirty window when an event's
    /// effects end, so a frame can come between the last letter and the key. A field that waits
    /// for the next draw cannot be caught through this input.
    pub(crate) fn type_then_press_unsettled(&mut self, words: &str, keystrokes: &str) {
        let send = |shell: &mut Self, key: Keystroke| {
            shell.dispatch_key(key.clone());
            shell.release_key(key);
        };
        for character in words.chars() {
            send(self, Self::text_key(character.to_string()));
        }
        for text in keystrokes.split_whitespace() {
            let key = self.key(text);
            send(self, key);
        }
        self.after_action();
    }

    /// Put words into the focused field in one input, as a paste or an input method gives them:
    /// the field changes once, not once per character.
    pub(crate) fn insert_text(&mut self, words: &str) {
        self.type_and_settle(|shell| shell.dispatch_key(Self::text_key(words.to_owned())));
    }

    /// Set up identical content at several sizes. Exercise typing at the default size.
    pub(crate) fn fixture_text(&mut self, words: &str) {
        let (w, h) = super::WINDOW_SIZE;
        if self.size() == size(px(w), px(h)) {
            self.type_text(words);
        } else {
            self.insert_text(words);
        }
    }

    pub(crate) fn expect_focus_ring(&mut self, picture: &image::RgbaImage, target: &str) {
        self.ring_pixel(picture, target, super::theme::colors().focus, -1.);
    }

    pub(crate) fn expect_ring_color(
        &mut self,
        picture: &image::RgbaImage,
        target: &str,
        color: gpui::Hsla,
    ) {
        self.ring_pixel(picture, target, color, 0.);
    }

    fn ring_pixel(
        &mut self,
        picture: &image::RgbaImage,
        target: &str,
        color: gpui::Hsla,
        offset: f32,
    ) {
        let bounds = self.expect_bounds(target, target);
        let scale = picture.width() as f32 / f32::from(self.size().width);
        // Edge colors the border just outside the probe. A stroke drawn over
        // the control starts on the first pixel inside the probe instead.
        let edge = picture.get_pixel(
            ((f32::from(bounds.left()) + offset) * scale) as u32,
            (f32::from(bounds.center().y) * scale) as u32,
        );
        let ring = gpui::Rgba::from(color);
        let ring = [ring.r, ring.g, ring.b].map(|channel| (channel * 255.0).round() as i32);
        assert!(
            (0..3).all(|at| (i32::from(edge[at]) - ring[at]).abs() <= 8),
            "expected focus color {ring:?} at the edge of {target} ({bounds:?}), found {edge:?}"
        );
    }

    /// Settling can draw extra frames. Take both samples around exactly the requested draws.
    pub(crate) fn sample_frames<T>(&mut self, frames: u32, sample: impl Fn() -> T) -> (T, T) {
        self.settle();
        let before = sample();
        for _ in 0..frames {
            self.draw();
        }
        (before, sample())
    }

    pub(crate) fn frame_work(&mut self, frames: u32, count: impl Fn() -> usize) -> usize {
        let (before, after) = self.sample_frames(frames, count);
        after - before
    }

    /// The mean time of `frames` whole frames with nothing changed (the root's render, layout,
    /// prepaint and paint): what a frame costs while the DM only looks.
    pub(crate) fn frame_cost(&mut self, frames: u32) -> Duration {
        let (start, end) = self.sample_frames(frames, std::time::Instant::now);
        (end - start) / frames.max(1)
    }

    pub(crate) fn index_generation(&mut self) -> Option<u64> {
        self.read_app(|app| app.lookup.index().map(|index| index.generation()))
    }

    /// An action settles all reads it starts, including the check of the files.
    #[track_caller]
    pub(crate) fn expect_index(&mut self) {
        assert!(
            self.read_app(|app| app.lookup.index().is_some() && !app.lookup.busy()),
            "the content index is ready"
        );
    }

    /// Read the campaign again after a fixture edit. Check the generation even when
    /// the note under test was already in the old index.
    #[track_caller]
    pub(crate) fn reload_index(&mut self, id: Option<uuid::Uuid>) {
        let before = self.index_generation();
        self.update_app(|app| app.lookup.refresh());
        assert!(
            self.read_app(|app| app.lookup.index().is_some_and(|index| {
                Some(index.generation()) != before
                    && id.is_none_or(|id| index.position(id).is_some())
            })),
            "expected a new content index with {id:?}"
        );
    }

    /// Read the campaign's content index again, as a saved note or a sync does, and let the new
    /// index land in exactly one frame, with no settle after it: a test then reads that frame.
    /// The read starts in a frame; when it has not landed there, the test blocks on its result
    /// and the next frame takes it. It fails unless exactly one frame was drawn with the new
    /// index.
    pub(crate) fn new_index_in_one_frame(&mut self) {
        let old = self.index_generation();
        self.update_root(|root, _, _| root.app.lookup.refresh());
        // The frame that starts the read: a quick read lands in it.
        self.draw();
        if self.index_generation() == old {
            self.update_root(|root, _, _| root.app.lookup.wait_for_load());
            self.draw();
        }
        assert_ne!(self.index_generation(), old, "a new index landed");
        assert_eq!(
            FRAMES.with(|frames| frames.get().with_index()),
            1,
            "exactly one frame was drawn with the new index"
        );
    }

    /// The window's size now.
    pub(crate) fn size(&mut self) -> Size<Pixels> {
        self.read_window(|window, _| window.viewport_size())
    }
}

/// The frames this thread drew: how many, the index the last one drew with, and the count at the
/// first frame drawn with that index.
#[derive(Clone, Copy, Default)]
struct Frames {
    drawn: u64,
    index: Option<u64>,
    first: u64,
}

impl Frames {
    /// How many frames were drawn with the index of the last one.
    fn with_index(self) -> u64 {
        self.drawn + 1 - self.first
    }
}

thread_local! {
    static FRAMES: std::cell::Cell<Frames> = std::cell::Cell::new(Frames::default());
}

/// The root drew a frame with the content index of generation `index`.
pub(crate) fn drew_frame(index: Option<u64>) {
    FRAMES.with(|frames| {
        let mut now = frames.get();
        now.drawn += 1;
        if now.index != index || now.drawn == 1 {
            now.index = index;
            now.first = now.drawn;
        }
        frames.set(now);
    });
}

/// A read the app runs on its own thread, whose result the next frame takes.
struct BackgroundRead {
    /// Whether it is in flight.
    busy: fn(&SplatRoot) -> bool,
    /// Block until it has its result (its completion signal, never a clock), and hand that to
    /// the next frame.
    wait: fn(&mut SplatRoot),
}

/// The app's reads that `settle` waits for: the one list of them. A new read whose result
/// changes what a page shows goes here.
const BACKGROUND_READS: &[BackgroundRead] = &[
    BackgroundRead {
        busy: |root| root.app.campaigns.checking_folder(),
        wait: |root| root.app.campaigns.wait_for_folder(),
    },
    // Loading Packages can move a button between pointer down and up.
    BackgroundRead {
        busy: |root| {
            root.app.page == crate::Page::Campaign
                && root.app.campaign_tab() == crate::CampaignTab::Packages
                && root
                    .app
                    .campaign_content
                    .reading_packages(&root.app.campaigns)
        },
        wait: |root| root.app.campaign_content.wait_for_packages(),
    },
    // Only the Library page takes its load, in Library::begin when the page draws.
    BackgroundRead {
        busy: |root| root.app.page == crate::Page::Library && root.app.library.busy(),
        wait: |root| root.app.library.wait_for_load(),
    },
    // The party's sheets: the party bar, the run's Sheet tab and the synced roster rows.
    BackgroundRead {
        busy: |root| root.app.party.reader.loading_in_background(),
        wait: |root| root.app.party.reader.wait_for_load(),
    },
    // Lookup's content index and its check of the files: every reader's links resolve in the
    // index, and a new one makes each Markdown view on screen again.
    BackgroundRead {
        busy: |root| root.app.lookup.busy(),
        wait: |root| {
            root.app.lookup.wait_for_load();
        },
    },
    BackgroundRead {
        busy: |root| root.app.world_page.files.checking(),
        wait: |root| root.app.world_page.files.wait(),
    },
    // Removing a newly made note also checks for references off the UI thread.
    BackgroundRead {
        busy: |root| root.app.world_page.creations.checking(),
        wait: |root| root.app.world_page.creations.wait(),
    },
    // A reader's file rename checks the files on its own thread; the frame after writes them.
    BackgroundRead {
        busy: |root| {
            root.app.world_page.reader.rename_busy() || root.app.lookup.reader.rename_busy()
        },
        wait: |root| {
            root.app.world_page.reader.wait_for_rename();
            root.app.lookup.reader.wait_for_rename();
        },
    },
    // The art index: a reader keeps a note's layout by its generation (`art::generation`), so
    // an index that lands after `settle` lays every Markdown view on screen out again.
    BackgroundRead {
        busy: |root| root.app.art.busy(),
        wait: |root| root.app.art.wait_for_load(),
    },
    // The Encounters page's read of its campaign: its lists, the editor's Start fight (which
    // waits while the campaign is read) and the run's Add creature. A read a test holds on
    // purpose (`hold_reads`) stays in flight. A read asked for starts at the next frame, which
    // `settle` draws before it looks again.
    BackgroundRead {
        busy: |root| root.app.encounters.busy() && !root.app.encounters.hold_reads,
        wait: |root| root.app.encounters.wait_for_load(),
    },
];

impl Shell {
    /// Runs `update`, then draws four frames before the executor can deliver an image that is
    /// loading (`settle` would let it arrive).
    pub(crate) fn draw_before_delivery(
        &mut self,
        update: impl FnOnce(&mut SplatRoot, &mut Context<SplatRoot>),
    ) {
        let root = self.root.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                root.update(cx, update);
                for _ in 0..4 {
                    window.refresh();
                    window.draw(cx).clear(cx);
                }
            })
            .expect("window");
    }
}

/// `settle` waits for every background read (`BACKGROUND_READS`): here an art index that lands
/// a while after the settle starts, as one does on a loaded machine. A quiet frame after it
/// then lays out no note again.
#[test]
fn settle_waits_for_the_art_index() {
    let mut shell = Shell::new("settle-art", Seed::Campaign);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let _ = tx.send(splat::content::art::ArtIndex::load(std::iter::empty()));
    });
    // `update` settles after it: the read is in flight from here.
    let generation = shell.read(|root| crate::art::generation(&root.ctx));
    shell.update(|root, _, _| root.app.art.load_from(rx));
    assert!(
        !shell.read(|root| root.app.art.busy())
            && shell.read(|root| crate::art::generation(&root.ctx)) != generation,
        "settle waited for the art index in flight, and it is in use"
    );

    // A quiet follow-up pass needs just one full draw, including checking the result.
    let before = FRAMES.get().drawn;
    shell.settle();
    assert!(!shell.inspect(|cx| shell.root.read(cx).app.art.busy()));
    assert_eq!(
        FRAMES.get().drawn - before,
        1,
        "one quiet draw after the read"
    );

    // A stable layout needs one draw whether GPUI already drew it or
    // the update left the window clean and the harness has to draw it.
    for refresh in [true, false] {
        let before = FRAMES.get().drawn;
        shell.in_window(|window, _| {
            if refresh {
                window.refresh();
            }
        });
        assert_eq!(
            FRAMES.get().drawn - before,
            1,
            "one stable frame after an update (refresh = {refresh})"
        );
    }

    // A session title change asks for another index during routing, after Lookup's poll.
    let before = shell.index_generation();
    shell.update_root(|root, _, _| root.app.sessions.wants_index_refresh = true);
    shell.settle();
    shell.expect_index();
    assert_ne!(
        shell.index_generation(),
        before,
        "settle missed a queued index read"
    );
}

/// Issue 1043: the cache folder of a test process that ended goes; the folder of a running one,
/// whatever its process id says, stays, and so does a folder with no lock (an older harness).
#[test]
fn an_ended_test_process_leaves_no_cache() {
    let temp = tempfile::tempdir().expect("a test folder");
    let (running, _held) = owned_cache(temp.path());
    // The kernel lets go of a lock when its process ends.
    let (ended, lock) = owned_cache(temp.path());
    drop(lock);
    let older = temp.path().join(format!("{CACHE_PREFIX}{}", u32::MAX));
    std::fs::create_dir(&older).expect("a folder");
    remove_ended_caches(temp.path());
    assert_eq!(
        [ended.exists(), running.exists(), older.exists()],
        [false, true, true],
        "the cache of an ended process goes; the folder of the running process and other folders stay"
    );
}

/// The hand-edited list scenarios run at every reader size.
pub(crate) fn list_formats(name: &str, check: impl Fn(&mut Shell, &str)) {
    for (w, h) in [(1200, 800), (960, 1080), (1920, 1080)] {
        let mut shell = Shell::sized(name, Seed::ListFormats, w as f32, h as f32);
        check(&mut shell, &format!("{w}x{h}"));
    }
}

pub(crate) fn list_capture(shell: &mut Shell, size: &str, step: &str) {
    shell.capture(&format!("list-formats__{step}__{size}"));
}
