use std::sync::Arc;

use egui::{Event as EguiEvent, PointerButton, Pos2, RawInput, Rect, Vec2};
use egui_wgpu::wgpu::{
    self, Adapter, CommandEncoderDescriptor, CurrentSurfaceTexture, Device, DeviceDescriptor,
    Instance, InstanceDescriptor, LoadOp, Operations, PowerPreference, Queue,
    RenderPassColorAttachment, RenderPassDescriptor, RequestAdapterOptions, StoreOp, Surface,
    SurfaceConfiguration, TextureViewDescriptor,
};
use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor};
use tao::event::{ElementState, MouseButton, WindowEvent};
use tao::window::Window;

#[cfg(target_os = "macos")]
use objc2::{MainThreadMarker, rc::Retained};
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView};
#[cfg(target_os = "macos")]
use raw_window_handle::{
    AppKitDisplayHandle, AppKitWindowHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
};
#[cfg(target_os = "macos")]
use std::ptr::NonNull;
#[cfg(target_os = "macos")]
use window_vibrancy::{
    LiquidGlassOptions, NSGlassEffectViewStyle, NSVisualEffectMaterial, NSVisualEffectState,
    apply_liquid_glass, apply_vibrancy,
};

#[derive(Clone)]
pub struct GpuContext {
    instance: Instance,
    adapter: Adapter,
    device: Device,
    queue: Queue,
}

pub struct EguiRenderer {
    // Field drop order is significant: drop GPU/egui resources and the wgpu Surface
    // (which borrows the Metal view's CAMetalLayer) before `_metal_view` and `window`.
    renderer: Renderer,
    surface: Surface<'static>,
    ctx: egui::Context,
    config: SurfaceConfiguration,
    pending_events: Vec<EguiEvent>,
    cursor_pos: Pos2,
    gpu: GpuContext,
    #[cfg(target_os = "macos")]
    _metal_view: Retained<NSView>,
    window: Arc<Window>,
}

impl EguiRenderer {
    pub fn new(window: Arc<Window>, corner_radius: f64) -> Self {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());

        #[cfg(target_os = "macos")]
        let (surface, metal_view) = create_macos_glass_surface(&instance, &window, corner_radius);

        #[cfg(not(target_os = "macos"))]
        let surface = {
            let _ = corner_radius;
            instance
                .create_surface(Arc::clone(&window))
                .expect("failed to create wgpu surface")
        };

        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .expect("no suitable GPU adapter found");

        let (device, queue) =
            pollster::block_on(adapter.request_device(&DeviceDescriptor::default()))
                .expect("failed to create wgpu device");

        let gpu = GpuContext {
            instance,
            adapter,
            device,
            queue,
        };

        Self::from_surface(
            gpu,
            window,
            surface,
            #[cfg(target_os = "macos")]
            metal_view,
        )
    }

    /// Creates a renderer for an additional window reusing an existing GPU device & queue.
    pub fn with_gpu(gpu: GpuContext, window: Arc<Window>, corner_radius: f64) -> Self {
        #[cfg(target_os = "macos")]
        let (surface, metal_view) =
            create_macos_glass_surface(&gpu.instance, &window, corner_radius);

        #[cfg(not(target_os = "macos"))]
        let surface = {
            let _ = corner_radius;
            gpu.instance
                .create_surface(Arc::clone(&window))
                .expect("failed to create wgpu surface")
        };

        Self::from_surface(
            gpu,
            window,
            surface,
            #[cfg(target_os = "macos")]
            metal_view,
        )
    }

    pub fn gpu(&self) -> GpuContext {
        self.gpu.clone()
    }

    fn from_surface(
        gpu: GpuContext,
        window: Arc<Window>,
        surface: Surface<'static>,
        #[cfg(target_os = "macos")] _metal_view: Retained<NSView>,
    ) -> Self {
        let size = window.inner_size();
        let caps = surface.get_capabilities(&gpu.adapter);
        // egui expects a non-sRGB (gamma-space) target format
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);

        // On Metal, wgpu-hal only calls `render_layer.setOpaque(false)` for PostMultiplied.
        let alpha_mode = caps
            .alpha_modes
            .iter()
            .copied()
            .find(|m| *m == wgpu::CompositeAlphaMode::PostMultiplied)
            .or_else(|| {
                caps.alpha_modes
                    .iter()
                    .copied()
                    .find(|m| *m == wgpu::CompositeAlphaMode::PreMultiplied)
            })
            .unwrap_or(caps.alpha_modes[0]);

        let config = SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            present_mode: caps.present_modes[0],
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
            ..surface
                .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
                .expect("surface unsupported by adapter")
        };
        surface.configure(&gpu.device, &config);

        let ctx = egui::Context::default();
        configure_fonts(&ctx);
        let renderer = Renderer::new(&gpu.device, format, RendererOptions::default());

        Self {
            renderer,
            surface,
            ctx,
            config,
            pending_events: Vec::new(),
            cursor_pos: Pos2::ZERO,
            gpu,
            #[cfg(target_os = "macos")]
            _metal_view,
            window,
        }
    }

    pub fn clear_hover(&mut self) {
        self.pending_events.clear();
        self.pending_events.push(EguiEvent::PointerGone);
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 && (width != self.config.width || height != self.config.height) {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&self.gpu.device, &self.config);
        }
    }

    fn sync_surface_size(&mut self) {
        let size = self.window.inner_size();
        self.resize(size.width, size.height);
    }

    pub fn handle_window_event(&mut self, event: &WindowEvent<'_>) {
        let scale = (self.window.scale_factor() as f32).max(1.0);
        match event {
            WindowEvent::Resized(size) => {
                self.resize(size.width, size.height);
            }
            WindowEvent::ScaleFactorChanged { new_inner_size, .. } => {
                self.resize(new_inner_size.width, new_inner_size.height);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = Pos2::new(position.x as f32 / scale, position.y as f32 / scale);
                self.pending_events
                    .push(EguiEvent::PointerMoved(self.cursor_pos));
            }
            WindowEvent::CursorLeft { .. } => {
                self.pending_events.push(EguiEvent::PointerGone);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Right => PointerButton::Secondary,
                    MouseButton::Middle => PointerButton::Middle,
                    _ => return,
                };
                self.pending_events.push(EguiEvent::PointerButton {
                    pos: self.cursor_pos,
                    button,
                    pressed: *state == ElementState::Pressed,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            _ => {}
        }
    }

    /// Pre-parse fonts, stabilize egui's initial layout pass, and upload the font atlas
    /// to the GPU at startup so the first popover open renders instantaneously.
    pub fn warmup(&mut self, mut run_ui: impl FnMut(&mut egui::Ui)) {
        self.sync_surface_size();
        let scale = (self.window.scale_factor() as f32).max(1.0);
        let screen_size_points = Vec2::new(
            self.config.width as f32 / scale,
            self.config.height as f32 / scale,
        );

        for _ in 0..2 {
            let mut raw_input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen_size_points)),
                ..Default::default()
            };
            raw_input
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(scale);

            let mut full_output = self.ctx.run_ui(raw_input, &mut run_ui);
            for (id, image_deltas) in full_output.textures_delta.set.drain() {
                for image_delta in image_deltas {
                    self.renderer.update_texture(
                        &self.gpu.device,
                        &self.gpu.queue,
                        id,
                        &image_delta,
                    );
                }
            }
            for id in full_output.textures_delta.free.drain() {
                self.renderer.free_texture(&id);
            }
        }
    }

    pub fn render(&mut self, run_ui: impl FnMut(&mut egui::Ui)) {
        self.sync_surface_size();
        let scale = (self.window.scale_factor() as f32).max(1.0);
        let screen_size_points = Vec2::new(
            self.config.width as f32 / scale,
            self.config.height as f32 / scale,
        );

        let mut raw_input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen_size_points)),
            events: std::mem::take(&mut self.pending_events),
            ..Default::default()
        };
        raw_input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale);

        let mut full_output = self.ctx.run_ui(raw_input, run_ui);
        let needs_repaint = full_output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|vo| vo.repaint_delay.is_zero());

        let paint_jobs = self
            .ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);

        let screen_descriptor = ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: full_output.pixels_per_point,
        };

        for (id, image_deltas) in full_output.textures_delta.set.drain() {
            for image_delta in image_deltas {
                self.renderer
                    .update_texture(&self.gpu.device, &self.gpu.queue, id, &image_delta);
            }
        }
        let textures_to_free: Vec<_> = full_output.textures_delta.free.drain().collect();

        let output = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(tex) | CurrentSurfaceTexture::Suboptimal(tex) => tex,
            CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Lost => {
                for id in &textures_to_free {
                    self.renderer.free_texture(id);
                }
                self.surface.configure(&self.gpu.device, &self.config);
                if self.window.is_visible() {
                    self.window.request_redraw();
                }
                return;
            }
            // Do not re-request a redraw when occluded/timed out/invalid, or hidden/occluded
            // windows will spin in a tight 100% CPU RedrawRequested loop.
            CurrentSurfaceTexture::Occluded
            | CurrentSurfaceTexture::Timeout
            | CurrentSurfaceTexture::Validation => {
                for id in &textures_to_free {
                    self.renderer.free_texture(id);
                }
                return;
            }
        };

        let view = output
            .texture
            .create_view(&TextureViewDescriptor::default());

        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("egui_encoder"),
            });

        self.renderer.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut encoder,
            &paint_jobs,
            &screen_descriptor,
        );

        {
            let render_pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("egui_render_pass"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            self.renderer.render(
                &mut render_pass.forget_lifetime(),
                &paint_jobs,
                &screen_descriptor,
            );
        }

        self.gpu.queue.submit(std::iter::once(encoder.finish()));
        self.gpu.queue.present(output);

        for id in &textures_to_free {
            self.renderer.free_texture(id);
        }

        if needs_repaint && self.window.is_visible() {
            self.window.request_redraw();
        }
    }
}

pub(crate) fn font_regular(size: f32) -> egui::FontId {
    egui::FontId::proportional(size)
}

pub(crate) fn font_medium(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("medium".into()))
}

pub(crate) fn font_semibold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("semibold".into()))
}

#[cfg(target_os = "macos")]
struct MmapRegion {
    ptr: NonNull<u8>,
    len: usize,
}

// SAFETY: `MmapRegion` holds a read-only (`PROT_READ | MAP_PRIVATE`) mapping whose bytes
// are immutable for the lifetime of the region.
#[cfg(target_os = "macos")]
unsafe impl Send for MmapRegion {}
#[cfg(target_os = "macos")]
unsafe impl Sync for MmapRegion {}

#[cfg(target_os = "macos")]
impl MmapRegion {
    fn map_readonly(path: &std::path::Path) -> Option<Self> {
        use std::ffi::{c_int, c_void};
        use std::os::fd::AsRawFd;

        const PROT_READ: c_int = 0x0001;
        const MAP_PRIVATE: c_int = 0x0002;

        unsafe extern "C" {
            fn mmap(
                addr: *mut c_void,
                len: usize,
                prot: c_int,
                flags: c_int,
                fd: c_int,
                offset: i64,
            ) -> *mut c_void;
        }

        let file = std::fs::File::open(path).ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() {
            return None;
        }
        let len = usize::try_from(metadata.len()).ok()?;
        if len == 0 || len > isize::MAX as usize {
            return None;
        }

        // SAFETY: `fd` is a valid open regular file descriptor, `len` is non-zero and
        // <= `isize::MAX`, `offset` is 0, and `PROT_READ | MAP_PRIVATE` creates a
        // read-only private file-backed mapping.
        let ptr = unsafe {
            mmap(
                std::ptr::null_mut(),
                len,
                PROT_READ,
                MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        // POSIX guarantees that closing the file descriptor does not invalidate the mapping.
        drop(file);

        let map_failed = std::ptr::without_provenance_mut::<c_void>(usize::MAX);
        if ptr == map_failed {
            return None;
        }
        let ptr = NonNull::new(ptr.cast::<u8>())?;
        Some(Self { ptr, len })
    }

    fn as_slice(&self) -> &[u8] {
        // SAFETY: `self.ptr` is a valid non-null read-only mmap of `self.len` bytes
        // (`0 < len <= isize::MAX`). For `/System/Library/Fonts/SFNS.ttf`, the file lives
        // on macOS's sealed, read-only Signed System Volume and cannot be truncated.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

#[cfg(target_os = "macos")]
impl Drop for MmapRegion {
    fn drop(&mut self) {
        use std::ffi::{c_int, c_void};
        unsafe extern "C" {
            fn munmap(addr: *mut c_void, len: usize) -> c_int;
        }
        // SAFETY: `self.ptr` and `self.len` came directly from a successful `mmap` call.
        unsafe {
            let _ = munmap(self.ptr.as_ptr().cast::<c_void>(), self.len);
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn sf_font_bytes() -> Option<&'static [u8]> {
    use std::path::Path;
    use std::sync::OnceLock;

    static FONT_MMAP: OnceLock<Option<MmapRegion>> = OnceLock::new();
    FONT_MMAP
        .get_or_init(|| MmapRegion::map_readonly(Path::new("/System/Library/Fonts/SFNS.ttf")))
        .as_ref()
        .map(MmapRegion::as_slice)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn sf_font_bytes() -> Option<&'static [u8]> {
    None
}

fn configure_fonts(ctx: &egui::Context) {
    if let Some(bytes) = sf_font_bytes() {
        let make_sf = |wght: f32| {
            let mut data = egui::FontData::from_static(bytes);
            data.tweak = egui::FontTweak {
                coords: egui::epaint::text::VariationCoords::new([
                    (b"wght", wght),
                    (b"opsz", 17.0),
                ]),
                ..Default::default()
            };
            Arc::new(data)
        };

        let mut fonts = egui::FontDefinitions::empty();
        fonts.font_data.insert("sf_regular".into(), make_sf(430.0));
        fonts.font_data.insert("sf_medium".into(), make_sf(520.0));
        fonts.font_data.insert("sf_semibold".into(), make_sf(600.0));

        fonts
            .families
            .insert(egui::FontFamily::Proportional, vec!["sf_regular".into()]);
        fonts
            .families
            .insert(egui::FontFamily::Monospace, vec!["sf_regular".into()]);
        fonts.families.insert(
            egui::FontFamily::Name("medium".into()),
            vec!["sf_medium".into()],
        );
        fonts.families.insert(
            egui::FontFamily::Name("semibold".into()),
            vec!["sf_semibold".into()],
        );

        ctx.set_fonts(fonts);
    } else {
        // Ensure custom weight families always exist so UI rendering never panics if SFNS.ttf is unavailable.
        let mut fonts = egui::FontDefinitions::default();
        let fallback = fonts
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts
            .families
            .insert(egui::FontFamily::Name("medium".into()), fallback.clone());
        fonts
            .families
            .insert(egui::FontFamily::Name("semibold".into()), fallback);
        ctx.set_fonts(fonts);
    }
}

/// Disables AppKit's `NSTextInputContext` on tao's `TaoView` subclass so macOS does not
/// spawn the ~13 MB `AutoFill (GlassCal)` ViewBridge helper when a window gains focus.
/// GlassCal has no text fields; raw `keyDown:`/`keyUp:` and menu shortcuts continue to work.
#[cfg(target_os = "macos")]
fn disable_text_input_context(root_view: &NSView) {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{ClassType, ffi, sel};
    use std::sync::Once;

    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        unsafe extern "C" fn nil_input_context(_this: *mut AnyObject, _cmd: Sel) -> *mut AnyObject {
            std::ptr::null_mut()
        }

        unsafe extern "C" fn noop_interpret_key_events(
            _this: *mut AnyObject,
            _cmd: Sel,
            _events: *mut AnyObject,
        ) {
        }

        let obj: &AnyObject = root_view.as_ref();
        let cls: &AnyClass = obj.class();
        // Only patch tao's NSView subclass, never NSView itself.
        if cls == NSView::class() {
            return;
        }
        let cls_ptr = cls as *const AnyClass as *mut AnyClass;
        unsafe {
            let input_ctx_imp: Imp = std::mem::transmute::<
                unsafe extern "C" fn(*mut AnyObject, Sel) -> *mut AnyObject,
                Imp,
            >(nil_input_context);
            ffi::class_replaceMethod(cls_ptr, sel!(inputContext), input_ctx_imp, c"@@:".as_ptr());

            let interpret_imp: Imp = std::mem::transmute::<
                unsafe extern "C" fn(*mut AnyObject, Sel, *mut AnyObject),
                Imp,
            >(noop_interpret_key_events);
            ffi::class_replaceMethod(
                cls_ptr,
                sel!(interpretKeyEvents:),
                interpret_imp,
                c"v@:@".as_ptr(),
            );
        }
    });
}

#[cfg(target_os = "macos")]
fn create_macos_glass_surface(
    instance: &Instance,
    window: &Window,
    corner_radius: f64,
) -> (Surface<'static>, Retained<NSView>) {
    let mtm = MainThreadMarker::new().expect("EguiRenderer must be created on the main thread");

    let root_view: &NSView = match window
        .window_handle()
        .expect("window handle unavailable")
        .as_raw()
    {
        RawWindowHandle::AppKit(handle) => unsafe { handle.ns_view.cast::<NSView>().as_ref() },
        _ => panic!("expected an AppKit window handle on macOS"),
    };

    disable_text_input_context(root_view);

    // Host wgpu's CAMetalLayer inside a child NSView so native glass/vibrancy
    // inserted below it renders behind our UI instead of covering it.
    let metal_view = NSView::initWithFrame(mtm.alloc(), root_view.bounds());
    metal_view.setWantsLayer(true);
    metal_view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    if corner_radius > 0.0
        && let Some(layer) = metal_view.layer()
    {
        layer.setCornerRadius(corner_radius);
        layer.setMasksToBounds(true);
    }
    root_view.addSubview(&metal_view);

    // Apply macOS 26+ Liquid Glass behind `metal_view`, falling back to vibrancy on older macOS.
    let glass_options = LiquidGlassOptions::new(NSGlassEffectViewStyle::Regular)
        .radius(corner_radius)
        .tint_color((18, 20, 26, 65));
    if apply_liquid_glass(window, glass_options).is_err() {
        let _ = apply_vibrancy(
            window,
            NSVisualEffectMaterial::HudWindow,
            Some(NSVisualEffectState::Active),
            (corner_radius > 0.0).then_some(corner_radius),
        );
    }

    let surface = unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(RawDisplayHandle::AppKit(AppKitDisplayHandle::new())),
            raw_window_handle: RawWindowHandle::AppKit(AppKitWindowHandle::new(
                NonNull::from(&*metal_view).cast(),
            )),
        })
    }
    .expect("failed to create wgpu surface");

    (surface, metal_view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_font_families_are_registered() {
        let ctx = egui::Context::default();
        configure_fonts(&ctx);
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let title = ui.painter().layout_no_wrap(
                "Dec 2026".into(),
                font_semibold(13.5),
                egui::Color32::WHITE,
            );
            let day =
                ui.painter()
                    .layout_no_wrap("Mo".into(), font_medium(10.5), egui::Color32::WHITE);
            assert!(!title.is_empty());
            assert!(!day.is_empty());
        });
        out.textures_delta.clear();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn sf_font_bytes_uses_readonly_mmap() {
        let first = sf_font_bytes().expect("SFNS.ttf should map on macOS");
        let second = sf_font_bytes().expect("repeated sf_font_bytes should succeed");
        assert!(std::ptr::eq(first.as_ptr(), second.as_ptr()));
        assert_eq!(first.len(), second.len());

        let disk_len = std::fs::metadata("/System/Library/Fonts/SFNS.ttf")
            .expect("SFNS.ttf metadata")
            .len() as usize;
        assert_eq!(first.len(), disk_len);
        assert!(first.len() > 1024);
        // TrueType / OpenType / TTC header magic
        assert!(
            matches!(
                &first[..4],
                [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"ttcf"
            ),
            "unexpected font magic bytes: {:?}",
            &first[..4]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mmap_region_handles_valid_empty_missing_and_dir() {
        let dir = std::env::temp_dir().join(format!("glasscal_mmap_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");

        // Directory should be rejected
        assert!(MmapRegion::map_readonly(&dir).is_none());

        // Missing file should be rejected
        assert!(MmapRegion::map_readonly(&dir.join("missing.bin")).is_none());

        // Empty file should be rejected
        let empty = dir.join("empty.bin");
        std::fs::write(&empty, b"").expect("write empty file");
        assert!(MmapRegion::map_readonly(&empty).is_none());

        // Non-empty file should map accurately and unmap on Drop
        let valid = dir.join("valid.bin");
        let payload = b"GlassCal mmap verification payload 0123456789";
        std::fs::write(&valid, payload).expect("write valid file");
        {
            let region = MmapRegion::map_readonly(&valid).expect("map valid file");
            assert_eq!(region.as_slice(), payload);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
