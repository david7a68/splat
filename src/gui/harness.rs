//! The whole app in a headless window over a fixture's state, with real text shaping and the
//! Vulkan renderer, and helpers to press, type and capture.
//!
//! ```ignore
//! let mut shell = Shell::new("library-browse", Seed::Campaign);
//! shell.click("Library");
//! shell.capture("library-browse__01-list"); // artifacts/screenshots/gpui/
//! assert_eq!(shell.read(|root| root.app.page), Page::Library);
//! ```
//!
//! A target has the name the kit gives it (`kit::target`): a control's words, a field's name, or
//! `id:<element id>`.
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

pub(crate) mod capture;
mod exact;
mod fixture;
mod keyboard;
mod pairs;
mod profile;
mod renderer;
mod undo;

pub(crate) use fixture::open as open_fixture;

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

/// The same fixture at each size, with the ids and dice of `name`. Measures the captured frame.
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

/// As `layout`, for steps that make their own captures.
pub(crate) fn layouts<T>(name: &str, seed: Seed, steps: impl Fn(&mut Shell) -> T) -> Layout<T> {
    let at = |(width, height)| {
        let mut shell = Shell::sized(name, seed, width, height);
        steps(&mut shell)
    };
    Layout {
        minimum: at(super::WINDOW_MIN_SIZE),
        narrow: at((960., 1080.)),
        compact: at(super::WINDOW_SIZE),
        desktop: at((1920., 1080.)),
        tall: at((1920., 2160.)),
        full_4k: at((3840., 2160.)),
    }
}

/// One part of `Shell::pointer_batch`: an event, or a change of the app's own between two events.
pub(crate) enum Batched {
    Input(PlatformInput),
    Then(Change),
}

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
    Up,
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
    Input(u64),
}

/// The app in a headless window.
pub(crate) struct Shell {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    root: Entity<SplatRoot>,
    // Drop the app and its campaign readers before releasing the fixture.
    home: fixture::Home,
    profile: profile::Profile,
    acts: undo::Acts,
    keyboard: keyboard::Keyboard,
    hurries: bool,
}

pub(crate) enum Exit {
    Close,
    Quit,
    /// Drop the window without calling the close handler.
    Crash,
}

/// One folder for each test process: `hermetic` takes one cache root.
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

const CACHE_PREFIX: &str = "splat-gpui-cache-";
const CACHE_LOCK: &str = "owner.lock";

/// The kernel lets go of `owner.lock` when the process ends.
#[allow(
    clippy::disallowed_methods,
    reason = "the cache folder of a test process, in the temp folder, outside every campaign"
)]
fn owned_cache(temp: &std::path::Path) -> (PathBuf, std::fs::File) {
    let root = tempfile::Builder::new()
        .prefix(CACHE_PREFIX)
        .tempdir_in(temp)
        .expect("the character cache")
        .keep();
    let lock = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(CACHE_LOCK))
        .expect("the cache lock");
    lock.try_lock().expect("a new lock is free");
    (root, lock)
}

/// A static is never dropped, so the next process removes the folder.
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

/// A scenario's first id comes from its name, so ids and dice repeat from run to run.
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
    pub(crate) fn new(name: &str, seed: Seed) -> Self {
        let (width, height) = super::WINDOW_SIZE;
        Self::sized(name, seed, width, height)
    }

    pub(crate) fn small(name: &str, seed: Seed) -> Self {
        let (width, height) = super::WINDOW_MIN_SIZE;
        Self::sized(name, seed, width, height)
    }

    /// The disk has no Trash while `act` runs.
    pub(crate) fn without_trash(&mut self, act: impl FnOnce(&mut Self)) {
        use splat_campaign::file_batch::trash::{TestTrash, set_test_trash};
        set_test_trash(TestTrash::default());
        act(self);
        set_test_trash(TestTrash {
            data: Some(self.home().join(".data")),
            top: None,
        });
    }

    pub(crate) fn sized(name: &str, seed: Seed, width: f32, height: f32) -> Self {
        Self::with_size(name, seed, size(px(width), px(height)))
    }

    pub(crate) fn show_page(&mut self, page: crate::Page) {
        self.update(|root, _, cx| root.show_page(page, cx));
    }

    pub(crate) fn with_size(name: &str, seed: Seed, window: Size<Pixels>) -> Self {
        let started = profile::start();
        crate::hermetic::closed::repeatable_uuids(first_uuid(name));
        crate::hermetic::closed::clear_next_folder();
        let (home, world) = open_fixture(name, seed);
        let app = world.app();
        let fixture = profile::micros(started);
        let mut shell = Self::over(app, home, window);
        shell.profile.fixture_us = fixture;
        shell
    }

    /// The app over a state the test built itself.
    pub(crate) fn over(app: Splat, home: fixture::Home, window: Size<Pixels>) -> Self {
        let started = profile::start();
        // A timer of the frame logic comes due only when the test moves the clock.
        splat_design::frame_clock::hold();
        crate::hermetic::closed::documents_in(home.path().join("Documents"));
        // Never this computer's Trash.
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
        let mut cx = HeadlessAppContext::new(text_system);
        cx.update(super::init);
        let mut root = None;
        let handle = cx
            .open_window(window, |window, cx| {
                let view = cx.new(|cx| SplatRoot::new(app, window, cx));
                root = Some(view.clone());
                cx.new(|cx| gpui_component::Root::new(view, window, cx))
            })
            .expect("a headless window");
        // One device pixel per pixel.
        cx.simulate_window_scale_factor_change(handle.into(), 1.0);
        // gpui-component draws the caret only in the active window.
        cx.update_window(handle.into(), |_, window, _| window.activate_window())
            .expect("the window");
        let mut shell = Self {
            cx,
            window: handle.into(),
            root: root.expect("the root view"),
            home,
            profile: profile::Profile::default(),
            acts: undo::Acts::default(),
            keyboard: keyboard::Keyboard::default(),
            hurries: false,
        };
        shell.profile.window_us = profile::micros(started);
        shell.after_action();
        shell
    }

    /// Close with nothing to lose, then start again over the same folder.
    pub(crate) fn reopen(self, name: &str) -> Self {
        self.restart(name, Exit::Close)
    }

    pub(crate) fn restart(mut self, name: &str, exit: Exit) -> Self {
        let zoom = self.read_window(|window, _| window.content_zoom());
        let window = self.size().map(|side| side * zoom);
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

    /// For a window that a choice in the close prompt has closed.
    pub(crate) fn restart_after_close(self, name: &str, window: Size<Pixels>) -> Self {
        let home = self.into_home();
        let app = World::existing(&home.path().join(name)).app();
        Self::over(app, home, window)
    }

    /// Drop the old app before opening its files again.
    fn into_home(self) -> fixture::Home {
        self.home
    }

    /// Press the platform's close button. A veto can open the save dialog.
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

    /// A sync writes `DM screen.json`. The page must read it at the wake it asked for, before
    /// any frame.
    pub(crate) fn outside_change(&mut self, bytes: &[u8]) {
        let (file, before) = self.read(|root| {
            let screen = &root.app.screen;
            (
                screen.file().expect("a campaign is open"),
                screen.revision(),
            )
        });
        splat_campaign::file_batch::outside::write(&file, bytes).expect("the DM screen file");
        // No settle here: a frame drawn now would read the file before the poll does.
        let (asked, waker) = self
            .update_root(|root, _, _| (root.app.screen.follower_to_its_wake(), root.ctx.waker()));
        assert!(
            asked && waker.come_due_of(crate::screen::ASKS_FOR_ITS_WAKE),
            "the DM screen asked for the frame that reads its file"
        );
        self.cx.advance_clock(super::POLL_EVERY);
        self.cx.run_until_parked();
        assert!(
            self.read(|root| root.app.screen.revision()) != before,
            "the page read its file at the wake it asked for, before any frame"
        );
        self.closed_after_a_frame();
    }

    /// A sync writes `DM screen.json` and nothing has read it yet.
    pub(crate) fn unread_screen_change(root: &SplatRoot, bytes: &[u8]) {
        let file = root.app.screen.file().expect("a campaign is open");
        splat_campaign::file_batch::outside::write(&file, bytes).expect("the DM screen file");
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

    /// A control from GPUI itself, not from the test targets. Call `screen_reader` first.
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

    pub(crate) fn expect_accessible_toggle(&mut self, role: &str, label: &str, state: &str) {
        let control = self.accessible(role, label);
        assert_eq!(control["toggled"], state, "{role} {label}");
    }

    /// The control a screen reader announces, including a list's active item.
    pub(crate) fn expect_accessible_focus(&mut self, label: &str) {
        let tree = self.accessibility_tree();
        let id = tree["active_descendant_focus"]
            .as_str()
            .or_else(|| tree["gpui_focus"].as_str())
            .expect("a focused accessibility node");
        assert_eq!(tree["nodes"][id]["aria"]["label"], label);
    }

    /// The timers of the frame logic come due at the next frame.
    pub(crate) fn advance_clock(&mut self, by: Duration) {
        splat_design::frame_clock::advance(by);
    }

    /// One quiet frame, with the reads it starts.
    pub(crate) fn settle(&mut self) {
        self.finish_frames(Settle::Quiet);
    }

    /// The inputs of a DM who does not wait: between them come only the frames that the app asks for.
    pub(crate) fn hurry(&mut self, inputs: impl FnOnce(&mut Self)) {
        self.hurries = true;
        inputs(self);
        self.hurries = false;
        self.settle();
    }

    /// Paint can set a scroll offset: draw its result, then follow the changes, four frames at
    /// most.
    fn after_action(&mut self) {
        self.finish_frames(Settle::Action);
    }

    fn finish_frames(&mut self, frames: Settle) {
        self.cx.run_until_parked();
        if self.hurries {
            return;
        }
        // The first post-handler draw can settle a stable layout. A dispatch
        // can draw before the event too, so only credit a later frame of this
        // window. A silent update still needs a draw.
        let first = match frames {
            Settle::Quiet => (1, 1),
            Settle::Input(sent)
                if self.read(|root| kit::probe::drawn() == Some(root.probe_window)) =>
            {
                (usize::from(FRAMES.get() <= sent), 4)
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
            let reads = self.read_app(background_reads);
            if reads.iter().all(|(busy, _)| !busy) {
                if matches!(frames, Settle::Input(_)) {
                    self.read_root_window(|root, window, cx| {
                        // Previews can be drawings with no controls. The page itself
                        // accepts fight keys and, after a blank press, words for Notes.
                        if root.pages.reader.preview.is_some() {
                            return;
                        }
                        let page = root.app.page;
                        let focus = window.focused(cx).expect("Input left no keyboard focus");
                        assert!(
                            focus.is_rendered(window)
                                && (focus != root.focus
                                    || page == crate::Page::Run
                                    || super::pages::sessions::note::page_text(root, window)
                                        .is_some()),
                            "Input left no control with the keyboard on {page:?}, {:?}",
                            window.context_stack()
                        );
                    });
                    let mut keyboard = std::mem::take(&mut self.keyboard);
                    self.read_root_window(|root, window, cx| keyboard.check(root, window, cx));
                    self.keyboard = keyboard;
                }
                if let Some(cut) = super::kit::probe::layout::cut_ring() {
                    panic!(
                        "The ring starts before the words, and its box cuts it: {cut}. See `kit::focus::cut_past_ring`"
                    );
                }
                self.new_act_is_in_reach(matches!(frames, Settle::Input(_)));
                return;
            }
            assert!(pass < 10, "background reads did not settle");
            self.update_root(|root, _, _| {
                // The next frame can take this result and start its own work before the others end.
                let next = reads.iter().find(|(busy, _)| *busy);
                next.expect("a read is busy").1(&mut root.app);
            });
            self.cx.run_until_parked();
        }
    }

    /// Nothing settles after `act`.
    fn with_window<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| act(window, cx))
            .expect("the window")
    }

    /// One full draw. No task or display callback runs.
    fn draw(&mut self) {
        let started = profile::start();
        self.with_window(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        self.profile.draw_us += profile::micros(started);
    }

    /// Let `time` pass with no frame drawn by the test; whether the window has closed.
    pub(crate) fn idle_until_closed(&mut self, time: Duration) -> bool {
        self.cx.advance_clock(time);
        self.cx.run_until_parked();
        self.cx.update_window(self.window, |_, _, _| ()).is_err()
    }

    /// A frame's logic can close the window.
    pub(crate) fn closed_after_a_frame(&mut self) -> bool {
        self.cx.run_until_parked();
        let drawn = self.cx.update_window(self.window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        self.cx.run_until_parked();
        drawn.is_err() || self.cx.update_window(self.window, |_, _, _| ()).is_err()
    }

    /// The other tests see each change whole in its first frame.
    pub(crate) fn allow_motion(&mut self) {
        self.cx.update(super::kit::motion::allow_in_test);
    }

    /// Display frames until nothing asks for one. The number of frames that came.
    pub(crate) fn end_motion(&mut self) -> usize {
        for frames in 0..200 {
            let asked = self.with_window(|window, cx| window.simulate_next_frame(cx));
            self.cx.run_until_parked();
            if asked == 0 {
                return frames;
            }
            self.cx.advance_clock(Duration::from_micros(16_667));
            self.cx.run_until_parked();
        }
        panic!("a motion did not end");
    }

    /// Device pixels for each pixel, for a film of a part of the window.
    pub(crate) fn zoom(&mut self, scale: f32) {
        self.cx
            .simulate_window_scale_factor_change(self.window, scale);
        self.after_action();
    }

    /// One input as the platform sends it, with the one frame that it asks for. The other inputs
    /// settle, and that hides a frame that is wrong.
    pub(crate) fn input_frame(&mut self, input: PlatformInput) {
        self.cx.simulate_platform_input(self.window, input);
        self.cx.run_until_parked();
    }

    /// One frame that an animation asked for, `time` after the last.
    pub(crate) fn display_frame(&mut self, time: Duration) {
        self.cx.advance_clock(time);
        self.cx.simulate_frame(self.window);
        self.cx.run_until_parked();
    }

    /// An outside change of the campaign's file `name`, which the app finds when its window gets
    /// the focus back. `took` must hold only for the new bytes.
    pub(crate) fn outside_change_of(
        &mut self,
        name: &str,
        bytes: &[u8],
        took: impl Fn(&SplatRoot) -> bool,
    ) {
        self.changed_on_disk(name, bytes, took, Self::focus_window_again);
    }

    /// As `outside_change_of`, while the DM stays in the window: an open field or menu stays
    /// open.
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

    /// Give a worker real time before the UI clock polls its result.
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

    pub(crate) fn wait(&mut self, time: Duration) {
        self.cx.advance_clock(time);
        self.after_action();
    }

    /// The pointer rests at a place until its hint shows.
    #[track_caller]
    pub(crate) fn hint_at(&mut self, at: Point<Pixels>, words: &str) {
        self.pointer_batch(vec![pointer::hover(at)]);
        self.wait(Duration::from_millis(600));
        self.expect_contains(words);
    }

    /// Wait for a job outside `background_reads`.
    #[track_caller]
    pub(crate) fn wait_until(&mut self, why: &str, ready: impl Fn(&SplatRoot) -> bool) {
        assert!(
            self.poll_until(400, |shell| shell.read(&ready)),
            "the wait ran out: {why}"
        );
    }

    /// The DM comes back from another program.
    pub(crate) fn focus_window_again(&mut self) {
        self.in_another_window(|window, _| window.activate_window());
        self.with_window(|window, _| window.activate_window());
        self.after_action();
    }

    /// What one window holds (an open menu, a dialog) is not another's.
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
        self.cx.run_until_parked();
        self.cx
            .update_window(other, |_, window, _| window.remove_window())
            .expect("the other window");
        self.after_action();
        result
    }

    /// Four frames before the executor can deliver an image that is loading.
    pub(crate) fn draw_before_delivery(
        &mut self,
        update: impl FnOnce(&mut SplatRoot, &mut Context<SplatRoot>),
    ) {
        self.update_root(|root, _, cx| update(root, cx));
        for _ in 0..4 {
            self.draw();
        }
    }

    /// Read entities. Nothing updates, runs or draws.
    pub(crate) fn inspect<R>(&self, read: impl FnOnce(&App) -> R) -> R {
        self.cx.read_entity(&self.root, |_, cx| read(cx))
    }

    pub(crate) fn clip(&mut self, item: impl Into<gpui::ClipboardItem>) {
        let item = item.into();
        self.update(move |_, _, cx| cx.write_to_clipboard(item));
    }

    /// The cursor that the window shows for the place of the pointer.
    pub(crate) fn cursor(&self) -> serde_json::Value {
        self.inspect(|cx| cx.debug_state()["windows"][0]["cursor_style"].clone())
    }

    pub(crate) fn clipboard_text(&self) -> Option<String> {
        self.inspect(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
    }

    pub(crate) fn read<R>(&mut self, read: impl FnOnce(&SplatRoot) -> R) -> R {
        self.cx.read_entity(&self.root, |root, _| read(root))
    }

    pub(crate) fn read_window<R>(&mut self, read: impl FnOnce(&Window, &App) -> R) -> R {
        self.with_window(|window, cx| read(window, cx))
    }

    pub(crate) fn read_root_window<R>(
        &mut self,
        read: impl FnOnce(&SplatRoot, &Window, &App) -> R,
    ) -> R {
        let root = self.root.clone();
        self.with_window(|window, cx| read(root.read(cx), window, cx))
    }

    /// `asked_frames` after this gives only the frames that this change asked for.
    pub(crate) fn update_unsettled<R>(
        &mut self,
        update: impl FnOnce(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) -> R,
    ) -> R {
        self.asked_frames();
        self.update_root(update)
    }

    /// The frames the app asked for, as the platform delivers them. `settle` delivers none.
    pub(crate) fn asked_frames(&mut self) {
        for _ in 0..8 {
            self.cx.run_until_parked();
            let ran = self.with_window(|window, cx| window.simulate_next_frame(cx));
            if ran == 0 {
                break;
            }
        }
        self.cx.run_until_parked();
    }

    pub(crate) fn read_app<R>(&mut self, read: impl FnOnce(&crate::Splat) -> R) -> R {
        self.read(|root| read(&root.app))
    }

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

    /// The rail's line for work that waits is amber: a file took no save.
    pub(crate) fn rail_warns(&mut self) -> bool {
        self.update(|root, _, _| root.unsaved_work().iter().any(|work| work.stuck))
    }

    pub(crate) fn library_dirty(&mut self) -> bool {
        self.read_app(|app| app.library.dirty())
    }

    pub(crate) fn selected_world_note(&mut self) -> Option<uuid::Uuid> {
        self.read_app(|app| app.world_page.at.note)
    }

    pub(crate) fn world_caret(&mut self, campaign: uuid::Uuid, id: uuid::Uuid) -> usize {
        self.update(|root, _, cx| root.pages.world.jump.editor(campaign, id).caret(cx))
    }

    pub(crate) fn library_source_open(&mut self) -> bool {
        self.read_app(|app| app.library.source)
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
        self.read_app(|app| app.library.view.search.clone())
    }

    pub(crate) fn selected_session(&mut self) -> Option<uuid::Uuid> {
        self.read_app(|app| app.sessions.gv_selected())
    }

    pub(crate) fn campaign(&mut self) -> crate::persistence::Campaign {
        self.read_app(|app| app.campaigns.active_campaign().expect("a campaign is open"))
    }

    pub(crate) fn read_run<R>(&mut self, read: impl FnOnce(&crate::encounter_run::Run) -> R) -> R {
        self.read_app(|app| read(app.encounters.run().expect("an open run")))
    }

    #[track_caller]
    pub(crate) fn expect_entry(&mut self, name: &str, why: &str) {
        assert_eq!(self.lookup_entry_name().as_deref(), Some(name), "{why}");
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

    pub(crate) fn update_and_notify<R>(&mut self, change: impl FnOnce(&mut SplatRoot) -> R) {
        self.update(|root, _, cx| {
            change(root);
            cx.notify();
        });
    }

    pub(crate) fn update<R>(
        &mut self,
        update: impl FnOnce(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) -> R,
    ) -> R {
        let root = self.root.clone();
        self.in_window(|window, cx| root.update(cx, |root, cx| update(root, window, cx)))
    }

    fn update_root<R>(
        &mut self,
        update: impl FnOnce(&mut SplatRoot, &mut Window, &mut Context<SplatRoot>) -> R,
    ) -> R {
        let root = self.root.clone();
        self.with_window(|window, cx| root.update(cx, |root, cx| update(root, window, cx)))
    }

    /// Act as an event does, with no entity held, then settle.
    pub(crate) fn in_window<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let newest = crate::design::ResultOrder::latest_with_undo();
        let (result, sent) = self.with_window(|window, cx| (act(window, cx), FRAMES.get()));
        self.acts.inside_app(newest);
        self.after_dispatch(sent);
        result
    }

    /// The words laid out in view, in paint order. It proves layout, not ink.
    pub(crate) fn texts(&mut self) -> Vec<(String, Bounds<Pixels>)> {
        self.own_frame();
        kit::probe::texts()
    }

    pub(crate) fn text_bounds(&mut self, matches: impl Fn(&str) -> bool) -> Option<Bounds<Pixels>> {
        self.own_frame();
        kit::probe::text_bounds(matches)
    }

    pub(crate) fn unique_text(
        &mut self,
        matches: impl Fn(&str, Bounds<Pixels>) -> bool,
    ) -> Option<(String, Bounds<Pixels>)> {
        self.own_frame();
        kit::probe::unique_text(matches)
    }

    /// The labels of a new frame with the words that are drawn: cut words end with `…`.
    pub(crate) fn drawn_words(&mut self) -> Vec<(String, Bounds<Pixels>)> {
        kit::probe::layout::drawn_words(|| self.draw())
    }

    /// The text drawn in a row or label, with each cut as it appears on screen.
    pub(crate) fn drawn_in(&mut self, area: Bounds<Pixels>) -> String {
        self.drawn_words()
            .into_iter()
            .filter_map(|(text, at)| area.contains(&at.center()).then_some(text))
            .collect()
    }

    /// Asks Find for words that a reader draws. The first match is the current one.
    pub(crate) fn finds(&mut self, find: &kit::find::FindHandle, words: &str) -> bool {
        self.in_window(|window, cx| find.excerpt(&typed(words), 0, window, cx));
        self.settle();
        find.current().is_some()
    }

    /// The box of the match that is marked as the current one, from its first word to its last.
    pub(crate) fn current_match(&mut self) -> Option<Bounds<Pixels>> {
        self.own_frame();
        let parts = kit::probe::find_all("Current match").into_iter();
        parts.reduce(|all, part| all.union(&part))
    }

    /// What is wrong with the marks of the current match. They are over all of `words`: each text
    /// has one, from the start of the first text to the end of the last one.
    pub(crate) fn marks_miss(&mut self, words: &str) -> Option<String> {
        let mut texts = self.texts();
        let mut marks = kit::probe::find_all("Current match");
        texts.retain(|(_, at)| marks.iter().any(|mark| mark.intersects(at)));
        let place = |at: &Bounds<Pixels>| (at.top().as_f32() as i32, at.left().as_f32() as i32);
        texts.sort_by_key(|(_, at)| place(at));
        marks.sort_by_key(place);
        let shown: Vec<_> = texts.iter().map(|(text, _)| typed(text)).collect();
        let (shown, words) = (shown.join(" ").to_lowercase(), typed(words).to_lowercase());
        if shown != words {
            // The words can be in a longer text.
            return (!shown.contains(&words)).then(|| format!("the marks are over {shown:?}"));
        }
        // A line of text is at least 14 px high, and the frame of a label is up to 4 px higher.
        let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(5.);
        let ((lead, first), (_, last)) = (texts.first()?, texts.last()?);
        let (from, to) = (marks.first()?, marks.last()?);
        let icon = lead.starts_with(|letter| ('\u{e000}'..='\u{f8ff}').contains(&letter));
        let starts = icon || near(from.left(), first.left());
        let starts = starts && near(from.top(), first.top());
        // The last text has its mark to its last letter. Its box can have more room than words.
        let label = &texts.last()?.0;
        use super::theme::{Type, TypeFace as _};
        let widths = self.in_window(|window, _| {
            let sizes = Type::ALL
                .iter()
                .filter(|size| size.line_px() <= last.size.height);
            // The words come without the hair spaces that a label in capitals has on the screen.
            let widths = sizes.map(|size| match size {
                Type::Label => kit::measure::width(window, *size, &kit::text::tracked(label)),
                _ => kit::measure::width(window, *size, label),
            });
            widths.collect::<Vec<_>>()
        });
        // A title is as high as two small lines. Its words fit in one.
        let title = self.in_window(|window, _| kit::measure::width(window, Type::Display, label));
        let line = to.size.height < px(30.) || title <= last.size.width + px(5.);
        let one_line = line && (texts.len() > 1 || !icon);
        let ends = !one_line || widths.iter().any(|width| near(to.size.width, *width));
        let ends = ends && near(to.bottom(), last.bottom());
        (texts.len() != marks.len() || !starts || !ends)
            .then(|| format!("the marks {marks:?} are not over {texts:?}"))
    }

    /// The texts that Find does not have, or whose match is not whole in view and marked.
    pub(crate) fn not_found(
        &mut self,
        find: &kit::find::FindHandle,
        scroll: &gpui::ScrollHandle,
        texts: &std::collections::BTreeSet<String>,
    ) -> Vec<String> {
        let mut lost = Vec::new();
        for words in texts {
            if !self.finds(find, words) {
                lost.push(format!("no match: {words}"));
                continue;
            }
            let (view, at) = (scroll.bounds(), self.current_match());
            if !at.is_some_and(|at| at.intersect(&view) == at) {
                lost.push(format!("{at:?} is not in {view:?}: {words}"));
            }
            let missed = self.marks_miss(words);
            lost.extend(missed.map(|missed| format!("{words}: {missed}")));
        }
        lost
    }

    pub(crate) fn expect_text(&mut self, query: Query<'_>) -> Bounds<Pixels> {
        self.own_frame();
        query.text()
    }

    pub(crate) fn visible_words(&mut self) -> impl Iterator<Item = String> + use<> {
        self.texts().into_iter().map(|(words, _)| words)
    }

    pub(crate) fn shows_text(&mut self, words: &str) -> bool {
        self.has_text(|text| text == words)
    }

    #[track_caller]
    pub(crate) fn expect_words(&mut self, words: &str) {
        assert!(
            self.shows_text(words),
            "missing text {words:?} among {:?}",
            self.visible_words().collect::<Vec<_>>()
        );
    }

    #[track_caller]
    pub(crate) fn expect_contains(&mut self, words: &str) {
        assert!(
            self.has_text(|text| text.contains(words)),
            "no text contains {words:?} among {:?}",
            self.visible_words().collect::<Vec<_>>()
        );
    }

    /// For a workflow step that repeats at several sizes.
    #[track_caller]
    pub(crate) fn capture_step(&mut self, name: &str) {
        let name = self.step_name(name);
        self.capture(&name);
    }

    fn step_name(&mut self, name: &str) -> String {
        let size = self.size();
        format!(
            "{name}__{}x{}",
            f32::from(size.width),
            f32::from(size.height)
        )
    }

    /// Check the marker beside the message itself, even if the page has other messages.
    #[track_caller]
    pub(crate) fn capture_message(
        &mut self,
        name: &str,
        color: gpui::Hsla,
        matches: impl Fn(&str) -> bool,
    ) {
        self.settle();
        let name = self.step_name(name);
        let image = self.capture_pixels(&name);
        let message = self.text_bounds(matches).unwrap_or_else(|| {
            panic!(
                "{name}: no matching message among {:?}",
                self.visible_words().collect::<Vec<_>>()
            )
        });
        let marker = Bounds::from_corners(
            point(
                message.left() - super::theme::MIN_TARGET * 2.,
                message.top(),
            ),
            point(message.left(), message.bottom()),
        );
        assert!(
            self.paints(&image, marker, color),
            "{name}: the message lacks the expected marker"
        );
    }

    /// Only the row `name` says that it was copied.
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

    pub(crate) fn has_text(&mut self, matches: impl Fn(&str) -> bool) -> bool {
        self.own_frame();
        kit::probe::has_text(matches)
    }

    pub(crate) fn show_preview(&mut self, preview: super::pages::reader::Preview) {
        self.update_and_notify(|root| root.pages.reader.preview = Some(preview));
    }

    pub(crate) fn has_target(&mut self, name: &str) -> bool {
        self.own_frame();
        kit::probe::has_target(name)
    }

    pub(crate) fn bounds(&mut self, name: &str) -> Option<Bounds<Pixels>> {
        self.own_frame();
        kit::probe::find(name)
    }

    #[track_caller]
    pub(crate) fn expect_target(&mut self, name: &str, reason: &str) {
        assert!(
            self.has_target(name),
            "{reason}: missing {name:?} among {:?}",
            kit::probe::names()
        );
    }

    #[track_caller]
    pub(crate) fn expect_clipboard(&self, expected: &str, reason: &str) {
        assert_eq!(self.clipboard_text().as_deref(), Some(expected), "{reason}");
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

    /// The rows that are whole in the view.
    pub(crate) fn whole_rows(&mut self, id_prefix: &str) -> usize {
        self.own_frame();
        let window = Bounds::new(Default::default(), self.size());
        kit::probe::whole_targets(&format!("id:{id_prefix}"), window)
    }

    /// The jump must show the control and give it the keyboard, even after a pointer press.
    #[track_caller]
    pub(crate) fn expect_focus<'a>(&mut self, name: impl Into<Query<'a>>) {
        self.settle();
        let name = name.into();
        let target = name.bounds("the control");
        let focused = kit::probe::focused();
        assert!(
            focused.is_some_and(|(bounds, view)| bounds == target && bounds.intersect(&view) == bounds),
            "{name:?} must have focus in view, got {focused:?} for {target:?}"
        );
    }

    /// The names of the control that has the keyboard.
    pub(crate) fn focused_names(&mut self) -> Vec<String> {
        self.settle();
        let at = kit::probe::focused().map(|(bounds, _)| bounds);
        at.map(kit::probe::names_at).unwrap_or_default()
    }

    /// The whole control is in view. This never scrolls.
    #[track_caller]
    pub(crate) fn expect_unclipped<'a>(&mut self, name: impl Into<Query<'a>>) -> Bounds<Pixels> {
        let name = name.into();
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

    /// The outer edge of a full-width pane leaves just the page gutter before the
    /// window or the visible side panel. Measure both ends independently of page layout.
    #[track_caller]
    pub(crate) fn expect_page_edge(&mut self, right: Pixels, splitter: Option<&str>) {
        let edge = match splitter {
            Some(name) => self.expect_unclipped(name).center().x,
            None => self.size().width,
        };
        assert_eq!(
            right + super::theme::M,
            edge,
            "the pane must reach the page edge (splitter {splitter:?})"
        );
    }

    /// The icon of a button at the text edge starts where the button starts.
    #[track_caller]
    pub(crate) fn expect_flush(&mut self, button: &str, words: &str) {
        let button = self.expect_unclipped(button).left();
        let words = self.expect_unclipped(&format!("label:{words}")).left();
        // The ground of the button starts before its icon.
        let icon = crate::gui::theme::ICON_SLOT + crate::gui::theme::XS;
        assert!(
            (words - button - icon).abs() <= px(1.),
            "{button:?} {words:?}"
        );
    }

    /// Tab from a field until a list has the keyboard: the ring of its active row, whole in view.
    #[track_caller]
    pub(crate) fn tab_to_active_row(&mut self, from: &str) -> Bounds<Pixels> {
        self.click(from);
        let reached = (0..30).any(|_| {
            self.press("tab");
            self.has_target("Keyboard row")
        });
        assert!(reached, "Tab reaches a list from {from}");
        self.expect_unclipped("Keyboard row")
    }

    /// Press Tab until `name` has the keyboard, `most` times at most.
    #[track_caller]
    pub(crate) fn tab_into(&mut self, name: &str, most: usize) {
        let reached = (0..most).any(|_| {
            self.press("tab");
            let focus = kit::probe::focused().map(|(at, _)| at.center());
            self.bounds(name)
                .zip(focus)
                .is_some_and(|(at, focus)| at.contains(&focus))
        });
        assert!(reached, "Tab reaches {name}");
    }

    /// Another shell on this thread can have drawn last: then this window draws again.
    fn own_frame(&mut self) {
        let window = self.read(|root| root.probe_window);
        if kit::probe::drawn() != Some(window) {
            self.draw();
        }
    }

    /// Press the middle of `name`. It scrolls there with the wheel, and fails when no scroll
    /// shows it.
    pub(crate) fn click<'a>(&mut self, name: impl Into<Query<'a>>) {
        let at = self.scroll_into_view(name);
        self.click_at(at);
    }

    pub(crate) fn click_through(&mut self, names: &[&str]) {
        for name in names {
            self.click(name);
        }
    }

    /// Goes to a draft by its row in the rail's menu: its name and its page.
    #[track_caller]
    pub(crate) fn open_draft(&mut self, row: &str) {
        self.update_and_notify(super::SplatRoot::checkpoint);
        self.choose_menu("id:rail-saved-drafts-trigger", row);
    }

    pub(crate) fn choose_menu(&mut self, trigger: &str, item: &str) {
        self.click(trigger);
        self.click(Query::menu(item));
    }

    /// Shows the controls that change the values of the note in Lookup.
    pub(crate) fn edit_fields(&mut self) {
        if !self.read_app(|app| app.lookup.reader.edits_values()) {
            self.choose_menu("id:lookup-world-file-more", "Edit fields");
        }
    }

    /// Type with the selection that the click leaves.
    pub(crate) fn type_in(&mut self, name: &str, words: &str) {
        self.click(name);
        self.type_text(words);
    }

    /// Empty words clear the field.
    pub(crate) fn replace_in<'a>(&mut self, name: impl Into<Query<'a>>, words: &str) {
        self.click(name);
        self.press("ctrl-a");
        match words {
            "" => self.press("delete"),
            words => self.type_text(words),
        }
    }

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
            // Point at the seen part nearest to the target. A target clipped away whole has
            // none: then try the places up and down its column until one scrolls it.
            let near =
                |at: Pixels, from: Pixels, to: Pixels| at.max(from + px(1.0)).min(to - px(1.0));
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
                let step = |row: usize| px(24.0 * row as f32);
                let up = (0..).map(|row| from - step(row));
                let down = (1..).map(|row| from + step(row));
                up.take_while(|y| *y > px(0.0))
                    .chain(down.take_while(|y| *y < window.height))
                    .map(|y| point(x, y))
                    .collect()
            };
            // Move the far edge of a control into the pane when it fits.
            // For a taller target keep aiming for its middle.
            let mut aim = middle;
            if seen && bounds.size.height + px(2.) <= view.size.height {
                if middle.y < view.top() {
                    aim.y = bounds.top();
                } else if middle.y > view.bottom() {
                    aim.y = bounds.bottom();
                }
            }
            // The app multiplies a touchpad's scroll by the DM's speed.
            let factor = self.read(|root| root.app.touchpad_speed.factor());
            for at in places {
                let by = point((at.x - aim.x) / factor, (at.y - aim.y) / factor);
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

    pub(crate) fn click_to_close(&mut self, name: &str) -> bool {
        let at = self.scroll_into_view(name);
        for input in pointer::click(at, MouseButton::Left, Modifiers::default(), 1) {
            let _ = self.cx.update_window(self.window, |_, window, cx| {
                window.dispatch_event(input, cx);
            });
            self.cx.run_until_parked();
        }
        self.cx.update_window(self.window, |_, _, _| ()).is_err()
    }

    pub(crate) fn home(&self) -> &std::path::Path {
        self.home.path()
    }

    fn dispatch(&mut self, input: PlatformInput) -> u64 {
        if matches!(input, PlatformInput::MouseDown(_)) {
            self.acts.gesture();
        }
        self.keyboard.sends(&input);
        self.with_window(|window, cx| {
            window.dispatch_event(input, cx);
            FRAMES.get()
        })
    }

    fn after_dispatch(&mut self, sent: u64) {
        self.finish_frames(Settle::Input(sent));
    }

    fn send_and_settle(&mut self, input: PlatformInput) {
        let sent = self.dispatch(input);
        self.after_dispatch(sent);
    }

    pub(crate) fn click_at(&mut self, position: gpui::Point<Pixels>) {
        self.click_at_with(position, Modifiers::default());
    }

    /// Press where the platform reports it, whatever the size of the text is.
    pub(crate) fn click_on_screen(&mut self, name: &str) {
        let at = self.scroll_into_view(name);
        let zoom = self.read_window(|window, _| window.content_zoom());
        let at = at.map(|side| side * zoom);
        for input in pointer::click(at, MouseButton::Left, Modifiers::default(), 1) {
            self.cx.simulate_platform_input(self.window, input);
        }
        self.settle();
    }

    pub(crate) fn click_at_with(&mut self, position: gpui::Point<Pixels>, modifiers: Modifiers) {
        self.button_at(position, MouseButton::Left, modifiers);
    }

    pub(crate) fn button_at(
        &mut self,
        position: gpui::Point<Pixels>,
        button: MouseButton,
        modifiers: Modifiers,
    ) {
        let [down, up] = pointer::click(position, button, modifiers, 1);
        self.dispatch(down);
        self.cx.run_until_parked();
        self.send_and_settle(up);
    }

    pub(crate) fn drop_files(&mut self, at: Point<Pixels>, paths: &[&str]) {
        self.hold_files(at, paths);
        self.release_files(at);
    }

    /// Files from another program enter the window and move over it.
    pub(crate) fn hold_files(&mut self, at: Point<Pixels>, paths: &[&str]) {
        let paths = gpui::ExternalPaths(paths.iter().map(std::path::PathBuf::from).collect());
        self.file_drop(gpui::FileDropEvent::Entered {
            position: at,
            paths,
        });
        self.file_drop(gpui::FileDropEvent::Pending { position: at });
    }

    pub(crate) fn release_files(&mut self, at: Point<Pixels>) {
        self.file_drop(gpui::FileDropEvent::Submit { position: at });
    }

    pub(crate) fn files_leave(&mut self) {
        self.file_drop(gpui::FileDropEvent::Exited);
    }

    fn file_drop(&mut self, event: gpui::FileDropEvent) {
        self.send_and_settle(PlatformInput::FileDrop(event));
    }

    pub(crate) fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.hold_and_move(from, to);
        self.release(to);
    }

    /// A drag in progress. `release` ends it.
    pub(crate) fn hold_and_move(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.mouse(MouseInput::Down, from, Modifiers::default());
        for step in 1..=4 {
            let along = step as f32 / 4.0;
            let x = from.x + (to.x - from.x) * along;
            let y = from.y + (to.y - from.y) * along;
            self.mouse(MouseInput::Move, point(x, y), Modifiers::default());
        }
    }

    /// Several events against one painted frame.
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

    pub(crate) fn mouse(&mut self, part: MouseInput, at: Point<Pixels>, modifiers: Modifiers) {
        self.send_and_settle(part.event(at, modifiers, MouseButton::Left));
    }

    /// The `count`th press of a quick series (a double press is 2).
    pub(crate) fn click_at_count(&mut self, at: Point<Pixels>, count: usize) {
        let [down, up] = pointer::click(at, MouseButton::Left, Modifiers::default(), count);
        self.dispatch(down);
        self.send_and_settle(up);
    }

    pub(crate) fn right_click(&mut self, name: &str) {
        let at = self.scroll_into_view(name);
        for input in pointer::click(at, MouseButton::Right, Modifiers::default(), 1) {
            self.send_and_settle(input);
        }
    }

    pub(crate) fn release(&mut self, at: Point<Pixels>) {
        self.mouse(MouseInput::Up, at, Modifiers::default());
    }

    /// Whether a press and a move start a drag. Nothing is dropped.
    pub(crate) fn drag_starts(&mut self, name: &str) -> bool {
        let from = self.expect_bounds(name, name).center();
        let moved = point(from.x + px(40.0), from.y + px(40.0));
        let modifiers = Modifiers::default();
        self.mouse(MouseInput::Down, from, modifiers);
        self.mouse(MouseInput::Move, moved, modifiers);
        let started = self.cx.update(|cx| cx.has_active_drag());
        self.mouse(MouseInput::Move, from, modifiers);
        self.mouse(MouseInput::Up, from, modifiers);
        started
    }

    pub(crate) fn drag_target(&mut self, from: &str, to: &str) {
        let start = self.expect_bounds(from, from).center();
        let end = self.expect_bounds(to, to).center();
        self.drag(start, end);
    }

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
            // Each system names this key, and an act can have it.
            key: if text == " " { "space" } else { &text }.to_owned(),
            key_char: Some(text),
        }
    }

    fn dispatch_key(&mut self, keystroke: Keystroke) -> u64 {
        self.acts.gesture();
        self.keyboard.key(&keystroke);
        self.with_window(|window, cx| {
            window.dispatch_keystroke(keystroke, cx);
            FRAMES.get()
        })
    }

    fn release_key(&mut self, keystroke: Keystroke) -> u64 {
        self.dispatch(PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }))
    }

    /// Keys as GPUI writes them: `"tab shift-tab"`. Each goes down, then up.
    pub(crate) fn press(&mut self, keystrokes: &str) {
        for text in keystrokes.split_whitespace() {
            let key = self.key(text);
            let undo = (text == "ctrl-z").then(|| self.before_undo());
            // GPUI activates buttons on Enter or Space release. Other
            // keys act on press, so a draw after key-down counts too.
            let on_release = matches!(key.key.as_str(), "enter" | "space");
            let down = self.dispatch_key(key.clone());
            self.cx.run_until_parked();
            let up = self.release_key(key);
            self.after_dispatch(if on_release { up } else { down });
            if let Some(made) = undo.flatten() {
                self.undo_took(made);
            }
        }
    }

    /// The key acts on what the last frame drew, as when a sync lands with it.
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

    pub(crate) fn key_down(&mut self, keystroke: &str) {
        let sent = self.dispatch_key(self.key(keystroke));
        self.after_dispatch(sent);
    }

    /// An OS repeat after key_down, even if the first press moved focus.
    pub(crate) fn repeat_key(&mut self, key: &str) {
        let sent = self.dispatch(PlatformInput::KeyDown(gpui::KeyDownEvent {
            keystroke: self.key(key),
            is_held: true,
            prefer_character_input: false,
        }));
        self.after_dispatch(sent);
    }

    pub(crate) fn key_up(&mut self, keystroke: &str) {
        let sent = self.release_key(self.key(keystroke));
        self.after_dispatch(sent);
    }

    // A letter can be a command before a text field takes focus. A typed key
    // comes up again, even if its press moved the keyboard to another pane.
    fn type_key(&mut self, key: Keystroke) -> u64 {
        let sent = self.dispatch_key(key.clone());
        self.release_key(key);
        sent
    }

    pub(crate) fn type_text(&mut self, words: &str) {
        let mut sent = FRAMES.get();
        for character in words.chars() {
            sent = self.type_key(Self::text_key(character.to_string()));
            self.cx.run_until_parked();
        }
        self.after_dispatch(sent);
    }

    /// Each letter and key follows at once, with no task between: a field that gives its words to
    /// their owner in a task loses the last ones.
    pub(crate) fn type_then_press_unsettled(&mut self, words: &str, keystrokes: &str) {
        for character in words.chars() {
            self.type_key(Self::text_key(character.to_string()));
        }
        for text in keystrokes.split_whitespace() {
            let key = self.key(text);
            self.type_key(key);
        }
        self.after_action();
    }

    /// One input, as a paste or an input method gives it.
    pub(crate) fn insert_text(&mut self, words: &str) {
        let sent = self.type_key(Self::text_key(words.to_owned()));
        self.after_dispatch(sent);
    }

    /// Type into a search. The call it returns lets the worker finish and runs only the
    /// tasks it woke, without a timer tick, more input or any draw forced by the test.
    pub(crate) fn type_before_answer(
        &mut self,
        text: &str,
    ) -> impl FnOnce(&mut Self) -> (bool, u64) + use<> {
        let release = self.read(|root| root.ctx.hold_next_answer());
        self.type_key(Self::text_key(text.to_owned()));
        self.cx.run_until_parked();
        move |shell| {
            let delivered = release();
            let before = FRAMES.get();
            shell.cx.run_until_parked();
            (delivered, FRAMES.get() - before)
        }
    }

    /// Exercise typing at the default size only.
    pub(crate) fn fixture_text(&mut self, words: &str) {
        let (w, h) = super::WINDOW_SIZE;
        if self.size() == size(px(w), px(h)) {
            self.type_text(words);
        } else {
            self.insert_text(words);
        }
    }

    /// The keyboard frame stays visible in the gutter, clear of the reader's first letters.
    #[track_caller]
    pub(crate) fn expect_reader_frame(&mut self, capture: &str, line: &str) {
        use super::theme::{FOCUS_WIDTH, XS, colors};
        self.expect_focus("Reading area");
        let frame = self.capture_pixels(capture);
        let words = self.expect_text(line.into());
        let edge = point(words.left() - XS + FOCUS_WIDTH / 2., words.center().y);
        let focus = colors().focus;
        assert!(
            self.has_ink(&frame, edge, focus),
            "missing frame at {edge:?}"
        );
        assert!(
            !self.paints(&frame, words, focus),
            "frame over {line} at {words:?}"
        );
    }

    pub(crate) fn expect_ring_color(
        &mut self,
        picture: &image::RgbaImage,
        target: &str,
        color: gpui::Hsla,
    ) {
        let bounds = self.expect_bounds(target, target);
        let edge = point(bounds.left(), bounds.center().y);
        assert!(
            self.has_ink(picture, edge, color),
            "this color is not at the edge of {target} ({bounds:?})"
        );
    }

    /// Whether `picture` of this window has `color` at `at`, give or take 8 of 255.
    pub(crate) fn has_ink(
        &mut self,
        picture: &image::RgbaImage,
        at: Point<Pixels>,
        color: gpui::Hsla,
    ) -> bool {
        let scale = picture.width() as f32 / f32::from(self.size().width);
        let pixel = |at: Pixels| (f32::from(at) * scale) as u32;
        let ink = picture.get_pixel(pixel(at.x), pixel(at.y));
        let color = gpui::Rgba::from(color);
        let color = [color.r, color.g, color.b].map(|channel| channel * 255.0);
        (0..3).all(|part| (f32::from(ink[part]) - color[part]).abs() <= 8.5)
    }

    /// Whether the dots of a link to no note are in this part of the window.
    pub(crate) fn has_missing_mark(&mut self, part: Bounds<Pixels>) -> bool {
        let picture = self.screenshot();
        self.paints(&picture, part, crate::gui::theme::colors().result.warning)
    }

    /// The maximum HP `max`, and the temporary HP after it, stand on the line of the current HP.
    /// Gives how many temporary HP it read.
    #[track_caller]
    pub(crate) fn expect_hp_on_one_line(&mut self, max: &str) -> usize {
        let picture = self.screenshot();
        let texts = self.texts();
        let scale = picture.width() as f32 / f32::from(self.size().width);
        // The part of the bar for temporary HP reaches up to the current HP. On a wide card it goes
        // under the maximum too. The words of the temporary HP have its colour.
        let bar = gpui::Rgba::from(crate::gui::theme::colors().hp.temp);
        let bar = [bar.r, bar.g, bar.b].map(|channel| (channel * 255.0) as u8);
        // The lowest ink of the first digit, below the current HP's line box nothing counts.
        let foot = |at: &Bounds<Pixels>, now: &Bounds<Pixels>, from: f32, is_temp: bool| {
            let pixel = |x: f32, y: f32| picture.get_pixel((x * scale) as u32, (y * scale) as u32);
            let (left, bottom) = (f32::from(at.left()), f32::from(now.bottom()));
            let ground = *pixel(left - 1.0, f32::from(now.top()) + 1.0);
            let ink = |y: f32| {
                (0..8).any(|x| {
                    let ink = pixel(left + from + x as f32, y);
                    let of_bar = !is_temp && (0..3).all(|part| ink[part].abs_diff(bar[part]) < 9);
                    !of_bar && (0..3).any(|part| ink[part].abs_diff(ground[part]) > 90)
                })
            };
            (1..14).map(|up| bottom - up as f32).find(|y| ink(*y))
        };
        let (mut readings, mut temps) = (0, 0);
        for (_, whole) in texts.iter().filter(|(words, _)| words == max) {
            let beside = |at: &&(String, Bounds<Pixels>)| {
                at.0.parse::<i64>().is_ok()
                    && (at.1.right() - whole.left()).abs() < px(1.5)
                    && whole.intersects(&at.1.dilate(px(1.)))
            };
            let Some((_, now)) = texts.iter().find(beside) else {
                continue;
            };
            readings += 1;
            let line = foot(now, now, 1.0, false).expect("the current HP has ink");
            let temp = texts.iter().find(|(words, at)| {
                let gap = at.left() - whole.right();
                words.starts_with('+')
                    && gap > px(-1.)
                    && gap < px(12.)
                    && at.intersects(&now.dilate(px(60.)))
                    && (at.center().y - now.center().y).abs() < px(8.)
            });
            temps += usize::from(temp.is_some());
            let temp = temp.map(|(_, at)| (at, true));
            for (part, is_temp) in [(whole, false)].into_iter().chain(temp) {
                let foot = foot(part, now, 6.0, is_temp).expect("each part has ink");
                assert!(
                    (foot - line).abs() < 1.0,
                    "{max}: {foot} beside {line} at {now:?}"
                );
            }
        }
        assert!(readings > 0, "no HP reading with {max}");
        temps
    }

    /// Whether this part of the picture has `color`.
    pub(crate) fn paints(
        &mut self,
        picture: &image::RgbaImage,
        part: Bounds<Pixels>,
        color: gpui::Hsla,
    ) -> bool {
        let part = part.intersect(&Bounds::new(Point::default(), self.size()));
        let [left, top, right, bottom] =
            [part.left(), part.top(), part.right(), part.bottom()].map(|at| f32::from(at) as u32);
        let mut places = (left..right).flat_map(|x| (top..bottom).map(move |y| (x, y)));
        places.any(|(x, y)| self.has_ink(picture, point(px(x as f32), px(y as f32)), color))
    }

    /// Settling can draw more frames, so take both samples around the draws.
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

    /// The mean time of a frame in which nothing changed.
    pub(crate) fn frame_cost(&mut self, frames: u32) -> Duration {
        let (start, end) = self.sample_frames(frames, std::time::Instant::now);
        (end - start) / frames.max(1)
    }

    pub(crate) fn index_generation(&mut self) -> Option<u64> {
        self.read_app(|app| app.lookup.index().map(|index| index.generation()))
    }

    #[track_caller]
    pub(crate) fn expect_index(&mut self) {
        assert!(
            self.read_app(|app| app.lookup.index().is_some() && !app.lookup.busy()),
            "the content index is ready"
        );
    }

    pub(crate) const RELOADED: &str = "Splat read the files again.";

    /// Press Reload from disk in Settings. Gives the line under it.
    #[track_caller]
    pub(crate) fn reload_from_disk(&mut self) -> String {
        if self.page() != crate::Page::Settings {
            self.click("Settings");
        }
        self.click("id:settings-reload");
        self.reload_line()
    }

    #[track_caller]
    pub(crate) fn reload_line(&mut self) -> String {
        // The next control below the line.
        self.scroll_into_view("id:settings-keys");
        let button = self.expect_bounds("id:settings-reload", "the command");
        let under = |at: &Bounds<Pixels>| at.top() >= button.bottom() && at.right() > button.left();
        let lines = self.texts().into_iter().filter(|(_, at)| under(at));
        let line = lines.min_by_key(|(_, at)| at.top());
        line.expect("a line under Reload from disk").0
    }

    /// Read the campaign again after a fixture edit.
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

    /// The new index lands in exactly one frame, with no settle after it.
    pub(crate) fn new_index_in_one_frame(&mut self) {
        let old = self.index_generation();
        self.update_root(|root, _, _| root.app.lookup.refresh());
        // The frame that starts the read: a quick read lands in it.
        self.draw();
        if self.index_generation() == old {
            self.update_root(|root, _, _| root.app.lookup.wait_for_load());
            let before = FRAMES.get();
            self.draw();
            assert_eq!(FRAMES.get(), before + 1, "one frame with the new index");
        }
        assert_ne!(self.index_generation(), old, "a new index landed");
    }

    pub(crate) fn resize(&mut self, width: f32, height: f32) {
        self.in_window(|window, cx| {
            window.resize(gpui::size(px(width), px(height)));
            window.bounds_changed(cx);
        });
        self.settle();
    }

    pub(crate) fn size(&mut self) -> Size<Pixels> {
        self.read_window(|window, _| window.viewport_size())
    }
}

thread_local! {
    /// How many frames this thread drew.
    static FRAMES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(crate) fn drew_frame() {
    FRAMES.set(FRAMES.get() + 1);
}

/// The words as the DM types them: no icon, and a plain space.
fn typed(shown: &str) -> String {
    let icon = |letter: &char| ('\u{e000}'..='\u{f8ff}').contains(letter);
    let words: String = shown.chars().filter(|letter| !icon(letter)).collect();
    words.replace('\u{a0}', " ").trim().to_owned()
}

type Wait = fn(&mut crate::Splat);

/// The reads on other threads that `settle` waits for, whether each is in flight, and how to
/// block until the next frame can take its result. A new read whose result changes what a page
/// shows goes here.
fn background_reads(app: &crate::Splat) -> [(bool, Wait); 9] {
    let packages = app.page == crate::Page::Campaign
        && app.campaign_tab() == crate::CampaignTab::Packages
        && app.campaign_content.reading_packages(&app.campaigns);
    // Only the Library page takes its load.
    let library = app.page == crate::Page::Library && app.library.busy();
    let encounters = app.encounters.busy() && !app.encounters.hold_reads;
    let timeline = app.page == crate::Page::Timeline
        && app.campaigns.active_id().is_some()
        && app.timeline_page.building_index();
    [
        (app.campaigns.checking_folder(), |app| {
            app.campaigns.wait_for_folder()
        }),
        (app.campaigns.reading_names(), |app| {
            app.campaigns.wait_for_names()
        }),
        (packages, |app| app.campaign_content.wait_for_packages()),
        (library, |app| app.library.wait_for_load()),
        (app.party.reader.loading_in_background(), |app| {
            app.party.reader.wait_for_load()
        }),
        (app.lookup.busy(), |app| _ = app.lookup.wait_for_load()),
        (app.art.busy(), |app| app.art.wait_for_load()),
        (encounters, |app| app.encounters.wait_for_load()),
        (timeline, |app| app.timeline_page.wait_for_index()),
    ]
}

pub(crate) fn list_formats(name: &str, check: impl Fn(&mut Shell)) {
    for (w, h) in [(1200, 800), (960, 1080), (1920, 1080)] {
        check(&mut Shell::sized(
            name,
            Seed::ListFormats,
            w as f32,
            h as f32,
        ));
    }
}
