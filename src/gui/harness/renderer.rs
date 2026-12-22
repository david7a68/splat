//! Reuse WGPU's pipelines and buffers between headless windows on Linux.
//! Each open window keeps its own renderer and its own glyph and image tiles.

#[cfg(not(target_os = "linux"))]
pub(super) use gpui_platform::current_headless_renderer as current;
#[cfg(target_os = "linux")]
pub(super) use linux::current;

#[cfg(target_os = "linux")]
mod linux {
    use gpui::{DevicePixels, PlatformAtlas, PlatformHeadlessRenderer, Result, Scene, Size};
    use gpui_renderer_wgpu::WgpuHeadlessRenderer;
    use std::sync::{Arc, Mutex};

    static IDLE: Mutex<Vec<WgpuHeadlessRenderer>> = Mutex::new(Vec::new());

    pub(crate) fn current() -> Result<Option<Box<dyn PlatformHeadlessRenderer>>> {
        let idle = IDLE.lock().unwrap().pop();
        let renderer = match idle.filter(ready) {
            Some(renderer) => renderer,
            None => WgpuHeadlessRenderer::new()?,
        };
        Ok(Some(Box::new(Lease(Some(renderer)))))
    }

    // GPUI can drop the renderer before the window's last atlas handle. Only
    // reuse it if the renderer and this local handle are the sole owners.
    fn ready(renderer: &WgpuHeadlessRenderer) -> bool {
        let atlas = renderer.sprite_atlas();
        if Arc::strong_count(&atlas) != 2 || Arc::weak_count(&atlas) != 0 {
            return false;
        }
        // The next window's font and image ids can mean different things.
        atlas.remove_where(&mut |_| true);
        true
    }

    struct Lease(Option<WgpuHeadlessRenderer>);

    impl Drop for Lease {
        fn drop(&mut self) {
            if !std::thread::panicking() {
                IDLE.lock().unwrap().push(self.0.take().unwrap());
            }
        }
    }

    impl PlatformHeadlessRenderer for Lease {
        fn render_scene_to_image(
            &mut self,
            scene: &Scene,
            size: Size<DevicePixels>,
        ) -> Result<image::RgbaImage> {
            self.0.as_mut().unwrap().render_scene_to_image(scene, size)
        }

        /// No one sees a headless window. A capture renders its own scene, so a frame shown to
        /// the display costs no GPU work.
        fn render_scene(&mut self, _: &Scene, _: Size<DevicePixels>) -> Result<()> {
            Ok(())
        }

        fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
            self.0.as_ref().unwrap().sprite_atlas()
        }
    }
}
