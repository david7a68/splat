//! A capture always prepares the frame and records its clipping report.
//! Fast runs only render images that an assertion consumes.
use super::{Shell, profile};
use crate::gui::kit::probe::layout;
use image::RgbaImage;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Review,
    Fast,
}

static MODE: LazyLock<Mode> = LazyLock::new(|| {
    if std::env::var("SPLAT_GUI_FAST").as_deref() == Ok("1") {
        Mode::Fast
    } else {
        Mode::Review
    }
});

static DIRECTORY: LazyLock<PathBuf> = LazyLock::new(|| {
    let folder = match *MODE {
        Mode::Review => "gpui",
        Mode::Fast => "gpui-fast",
    };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("artifacts/screenshots")
        .join(folder);
    std::fs::create_dir_all(&path).expect("the capture folder");
    path
});

#[allow(
    clippy::disallowed_methods,
    reason = "test images and reports outside the campaign"
)]
pub(super) fn create_output(name: &str) -> std::fs::File {
    let path = DIRECTORY.join(name);
    std::fs::File::create(&path).unwrap_or_else(|error| panic!("cannot create {path:?}: {error}"))
}

fn record(name: &str) {
    static REPORT: LazyLock<Mutex<std::fs::File>> = LazyLock::new(|| {
        let file = match *MODE {
            Mode::Review => "captures.jsonl",
            Mode::Fast => "layout-only.jsonl",
        };
        Mutex::new(create_output(file))
    });
    let row = serde_json::json!({
        "capture": format!("{name}.png"),
        "test": std::thread::current().name(),
        "findings": layout::take()
    });
    writeln!(REPORT.lock().unwrap(), "{row}").expect("write the capture report");
}

fn png(pixels: &RgbaImage) -> Vec<u8> {
    // Adjacent rows of the UI are mostly alike. Subtract the previous row
    // instead of trying every PNG filter on every row.
    let mut bytes = Vec::new();
    pixels
        .write_with_encoder(PngEncoder::new_with_quality(
            &mut bytes,
            CompressionType::Fast,
            FilterType::Up,
        ))
        .expect("encode the capture");
    bytes
}

// A scene contains tile ids from the atlas used to paint it. Attach the
// renderer before settling the frame, while GPUI can still repaint it.
fn prepare_pixels(window: &mut gpui::Window, first_read: bool) {
    let attached = window
        .ensure_headless_renderer(super::renderer::current)
        .expect("a headless renderer for the capture");
    assert_eq!(attached, first_read, "attach only on the first pixel read");
}

impl Shell {
    pub(super) fn prepare_layout(&mut self, name: &str) -> String {
        self.settle();
        let size = self.size();
        format!(
            "{name}__layout__{}x{}",
            f32::from(size.width),
            f32::from(size.height)
        )
    }

    pub(crate) fn capture_layout(&mut self, name: &str) {
        let name = self.prepare_layout(name);
        self.capture(&name);
    }

    /// Inspect pixels without saving a review image or flushing pending edits.
    pub(crate) fn screenshot(&mut self) -> RgbaImage {
        let first_read = self.profile.image_reads == 0;
        self.cx
            .update_window(self.window, |_, window, _| {
                prepare_pixels(window, first_read)
            })
            .expect("the window");
        self.after_action();
        self.render_pixels("screenshot")
    }

    #[track_caller]
    pub(crate) fn expect_layer_thumb(&mut self, picture: &RgbaImage, scroll: &gpui::ScrollHandle) {
        use crate::gui::theme;
        // The panel opens at the top. Look for the thumb inside its right edge.
        let scale = picture.width() as f32 / f32::from(self.size().width);
        let bounds = scroll.bounds();
        let x = bounds.right() - theme::HAIRLINE_WIDTH - theme::SCROLL_BAR_WIDTH / 2.0;
        let y = bounds.top() + theme::L;
        let ink = picture.get_pixel((f32::from(x) * scale) as u32, (f32::from(y) * scale) as u32);
        let color = gpui::Rgba::from(theme::colors().field_border);
        let rgb = [color.r, color.g, color.b].map(|channel| (channel * 255.).round() as i32);
        let thumb = (0..3).all(|i| (i32::from(ink[i]) - rgb[i]).abs() <= 8);
        assert_eq!(
            thumb,
            scroll.max_offset().y > gpui::px(0.),
            "thumb at {x:?}, {y:?} painted {ink:?}"
        );
    }

    fn render_pixels(&mut self, name: &str) -> RgbaImage {
        let started = profile::start();
        let image = self
            .cx
            .capture_screenshot(self.window)
            .unwrap_or_else(|error| panic!("{name}: no screenshot: {error:#}"));
        self.profile.readback_us += profile::micros(started);
        self.profile.image_reads += 1;
        image
    }

    /// Record a frame for review. No assertion depends on the PNG.
    #[track_caller]
    pub(crate) fn capture(&mut self, name: &str) {
        self.capture_frame(name, false);
    }

    /// Check the pixels of this exact frame, even during a fast run.
    #[track_caller]
    pub(crate) fn capture_pixels(&mut self, name: &str) -> RgbaImage {
        self.capture_frame(name, true)
            .expect("a pixel check always renders")
    }

    #[track_caller]
    fn capture_frame(&mut self, name: &str, needs_pixels: bool) -> Option<RgbaImage> {
        layout::reserve(name);
        layout::begin();
        let render = needs_pixels || *MODE == Mode::Review;
        let first_read = self.profile.image_reads == 0;
        self.update(|root, window, cx| {
            if render {
                prepare_pixels(window, first_read);
            }
            // The test clock holds autosaves. A capture shows the saved state.
            // Failed writes still wait for the DM's retry.
            root.app.sessions.save_pending();
            root.app.timeline.save_pending();
            root.app.world_notes.texts().save_pending();
            cx.notify();
        });
        let image = render.then(|| self.render_pixels(name));
        if let (Mode::Review, Some(image)) = (*MODE, &image) {
            let started = profile::start();
            let bytes = png(image);
            self.profile.encode_us += profile::micros(started);
            self.profile.png_bytes += bytes.len();
            self.profile.pngs += 1;
            let started = profile::start();
            create_output(&format!("{name}.png"))
                .write_all(&bytes)
                .unwrap_or_else(|error| panic!("{name}: could not save capture: {error}"));
            self.profile.write_us += profile::micros(started);
        }
        record(name);
        image
    }
}

#[test]
fn review_png_preserves_the_pixels_checked_in_memory() {
    let pixels = RgbaImage::from_fn(7, 5, |x, y| image::Rgba([x as u8, y as u8, 224, 191]));
    let saved =
        image::load_from_memory_with_format(&png(&pixels), image::ImageFormat::Png).unwrap();
    assert_eq!(saved.to_rgba8(), pixels);
}
