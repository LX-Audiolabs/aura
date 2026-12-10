#[cfg(feature = "backend-femtovg-gl")]
use crate::baseview_slint_window_adapter::BaseviewSlintWindowAdapter as Adapter;
#[cfg(feature = "backend-software")]
use crate::blit::BlitPipeline;
#[cfg(feature = "backend-femtovg-wgpu")]
use crate::femtovg_wgpu_window_adapter::FemtovgWgpuWindowAdapter as Adapter;
#[cfg(feature = "backend-femtovg-gl")]
use crate::init_error::InitError;
use crate::platform;
use crate::scale::{EditorScale, RequestResizeFn, SizePolicy, to_physical_px, unpack_size};
#[cfg(feature = "backend-skia")]
use crate::skia_window_adapter::SkiaWindowAdapter as Adapter;
#[cfg(feature = "backend-software")]
use crate::software_renderer::render_to_rgba_if_needed;
use crate::translate::translate_mouse_button;
use baseview::{
    Event, EventStatus, HandlerError, Window, WindowContext, WindowSettings, WindowSize, dpi,
};
#[cfg(feature = "backend-femtovg-wgpu")]
use i_slint_renderer_femtovg::FemtoVGRendererExt;
use keyboard_types::{Code, Key};
#[cfg(feature = "backend-software")]
use raw_window_handle::HasDisplayHandle;
use raw_window_handle::HasWindowHandle;
use slint::{ComponentHandle, LogicalPosition, LogicalSize, PhysicalSize, platform::WindowEvent};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// A portable, `Send`-able raw widget handle.
///
/// `raw_window_handle::RawWindowHandle` is not `Send` on all platforms (e.g.
/// `UIKit` uses `NonNull`), but baseview's window builder closure must be `Send`.
#[derive(Clone, Copy)]
pub enum SlintRawHandle {
    Win32(*mut std::ffi::c_void),
    AppKit(*mut std::ffi::c_void),
    X11(u64),
    Unsupported,
}

// SAFETY: the contained pointers/handles are opaque values, not thread-local refs.
unsafe impl Send for SlintRawHandle {}
unsafe impl Sync for SlintRawHandle {}

impl SlintRawHandle {
    fn from_raw(handle: raw_window_handle::RawWindowHandle) -> Self {
        use raw_window_handle::RawWindowHandle as Rwh;
        match handle {
            Rwh::Win32(h) => SlintRawHandle::Win32(h.hwnd.get() as *mut std::ffi::c_void),
            Rwh::AppKit(h) => SlintRawHandle::AppKit(h.ns_view.as_ptr()),
            Rwh::Xlib(h) => {
                // `c_ulong` is 32-bit on Windows (LLP64), 64-bit elsewhere (LP64).
                let xid = h.window;
                #[cfg(target_os = "windows")]
                let xid = u64::from(xid);
                SlintRawHandle::X11(xid)
            }
            _ => SlintRawHandle::Unsupported,
        }
    }

    /// Convert back to the raw-window-handle enum, if supported.
    #[must_use]
    pub fn to_raw(self) -> Option<raw_window_handle::RawWindowHandle> {
        match self {
            SlintRawHandle::Win32(hwnd) => {
                use raw_window_handle::Win32WindowHandle;
                use std::num::NonZeroIsize;
                NonZeroIsize::new(hwnd as isize)
                    .map(|h| raw_window_handle::RawWindowHandle::Win32(Win32WindowHandle::new(h)))
            }
            SlintRawHandle::AppKit(view) => {
                use raw_window_handle::AppKitWindowHandle;
                std::ptr::NonNull::new(view)
                    .map(|h| raw_window_handle::RawWindowHandle::AppKit(AppKitWindowHandle::new(h)))
            }
            SlintRawHandle::X11(id) => {
                use raw_window_handle::XlibWindowHandle;
                Some(raw_window_handle::RawWindowHandle::Xlib(
                    XlibWindowHandle::new(std::os::raw::c_ulong::try_from(id).unwrap_or(0)),
                ))
            }
            SlintRawHandle::Unsupported => None,
        }
    }
}

/// A parented Slint window together with its native widget handle.
///
/// Some plugin hosts (e.g. LV2 UI) need the concrete widget pointer that was
/// created as a child of the host-provided parent.
pub struct SlintParentedWindow {
    /// Direct native access bypasses the visibility tracking in `show` and `hide`.
    pub window: Window,
    raw_handle: SlintRawHandle,
    visibility: Arc<crate::visibility::Visibility>,
}

impl SlintParentedWindow {
    /// Show the native window and request a fresh frame.
    ///
    /// # Errors
    /// Returns the error from the native window.
    pub fn show(&self) -> Result<(), baseview::Error> {
        self.window.show()?;
        self.visibility.show();
        Ok(())
    }

    /// Hide the native window and suspend rendering.
    ///
    /// # Errors
    /// Returns the error from the native window.
    pub fn hide(&self) -> Result<(), baseview::Error> {
        self.window.hide()?;
        self.visibility.hide();
        Ok(())
    }

    /// Forward to [`Window::close`].
    pub fn close(self) {
        self.window.close();
    }

    /// Native widget handle, if the platform is supported.
    pub fn raw_handle(&self) -> Option<raw_window_handle::RawWindowHandle> {
        self.raw_handle.to_raw()
    }

    /// Pump main-thread callbacks (X11 only; no-op on Windows/macOS).
    pub fn host_main_thread_callback(&mut self) {
        self.window.host_main_thread_callback();
    }
}

impl std::ops::Deref for SlintParentedWindow {
    type Target = Window;

    fn deref(&self) -> &Self::Target {
        &self.window
    }
}

#[cfg(feature = "backend-software")]
use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor};

#[derive(Default, Debug, Clone, PartialEq)]
pub enum KeyCapture {
    #[default]
    CaptureAll,
    IgnoreAll,
    CaptureKeys(Vec<Key>),
    IgnoreKeys(Vec<Key>),
}

/// Wgpu rendering state, created once when the window opens.
#[cfg(feature = "backend-software")]
pub(crate) struct WgpuState {
    slint_window: Rc<MinimalSoftwareWindow>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    surface_config: RefCell<wgpu::SurfaceConfiguration>,
    blit: RefCell<BlitPipeline>,
    /// Scratch buffers reused every frame.
    px_buf: RefCell<Vec<PremultipliedRgbaColor>>,
    rgba_buf: RefCell<Vec<u8>>,
    present: crate::redraw::RedrawState,
    pending_surface_resize: Cell<Option<(u32, u32)>>,
}

pub struct SlintWindow<C, S, U>
where
    C: ComponentHandle + 'static,
    S: Send + 'static,
    U: Fn(&C, &mut S) + Send + 'static,
{
    visibility: Arc<crate::visibility::Visibility>,
    _poll_timer: baseview::TimerHandle,
    pub component: C,
    pub state: RefCell<S>,
    pub update: U,
    #[cfg(any(
        feature = "backend-femtovg-gl",
        feature = "backend-femtovg-wgpu",
        feature = "backend-skia"
    ))]
    pub adapter: Rc<Adapter>,
    #[cfg(all(
        feature = "backend-software",
        not(feature = "backend-femtovg-gl"),
        not(feature = "backend-femtovg-wgpu"),
        not(feature = "backend-skia")
    ))]
    pub(crate) wgpu: WgpuState,
    /// Kept for OS keyboard focus on click (Windows `WS_CHILD`).
    window_ctx: WindowContext,
    pub key_capture: KeyCapture,
    pub last_cursor_pos: RefCell<LogicalPosition>,
    pub pending_clipboard_paste: Cell<bool>,
    /// Self-tracked Control state: some hosts deliver Ctrl+V without the
    /// Control modifier flag on the V event (and drop pure Control keys),
    /// which would otherwise type a literal "v" instead of pasting.
    pub ctrl_held: Cell<bool>,
    /// Content scale: host `set_scale` / explicit policy — **not** raw OS DPI.
    /// CLAP/VST3 report `size() * host_scale` as HWND pixels; the child must
    /// match that, not `size() * GetDpiForWindow` (that mismatch clips the UI
    /// and leaves gray host margins on multi-monitor).
    scale: EditorScale,
    last_applied_scale: Cell<f32>,
    /// When true, baseview OS scale from `Resized` must not overwrite `scale`.
    host_driven_scale: bool,
    /// Current logical size driving the Slint scene (design size; not host HWND).
    logical_size: Cell<(u32, u32)>,
    /// Packed `(w,h)` from `Editor::set_size` only (not host Resized).
    pending_size: Arc<AtomicU64>,
    /// Corrective host resize (logical), issued from `poll`.
    pending_host_correct: Cell<Option<(u32, u32)>>,
    /// Optional host `request_resize(logical_w, logical_h)`.
    request_resize: Option<RequestResizeFn>,
    /// Frame counter for throttled host re-assert (avoid resize spam).
    frames: Cell<u32>,
    /// Consecutive `FemtoVG` `render()` failures (soft-fail path). Resets on success.
    #[cfg(any(feature = "backend-femtovg-gl", feature = "backend-femtovg-wgpu"))]
    render_fail_streak: Cell<u32>,
}

/// Field bundle built by `SlintWindow::init_policy_fields`.
type PolicyFields = (
    EditorScale,
    Cell<f32>,
    bool,
    Cell<(u32, u32)>,
    Arc<AtomicU64>,
    Cell<Option<(u32, u32)>>,
    Option<RequestResizeFn>,
    Cell<u32>,
);

impl<C, S, U> SlintWindow<C, S, U>
where
    C: ComponentHandle,
    S: Send + 'static,
    U: Fn(&C, &mut S) + Send + 'static,
{
    #[cfg(any(
        feature = "backend-femtovg-gl",
        feature = "backend-femtovg-wgpu",
        feature = "backend-skia"
    ))]
    fn slint_window_ref(&self) -> &slint::Window {
        &self.adapter.slint_window
    }
    #[cfg(all(
        feature = "backend-software",
        not(feature = "backend-femtovg-gl"),
        not(feature = "backend-femtovg-wgpu"),
        not(feature = "backend-skia")
    ))]
    fn slint_window_ref(&self) -> &slint::Window {
        &self.wgpu.slint_window
    }

    /// Desired child HWND size in **physical pixels** = logical × content scale.
    /// Must match what CLAP/VST3 report via `get_size` (logical × `host_scale`).
    fn desired_physical(lw: u32, lh: u32, scale: f64) -> (u32, u32) {
        (to_physical_px(lw, scale), to_physical_px(lh, scale))
    }

    /// Resize the baseview child to an exact physical pixel size.
    /// Using physical (not logical) avoids baseview re-multiplying by OS DPI.
    fn resize_child_physical(&self, phys_w: u32, phys_h: u32) {
        let _ = self
            .window_ctx
            .resize(dpi::PhysicalSize::new(phys_w.max(1), phys_h.max(1)));
    }

    /// Apply logical size + content scale to the Slint window / GPU surface.
    ///
    /// Order matches truce-slint: `ScaleFactorChanged` then `Resized`.
    /// Physical adapter size is always `logical × content_scale` and the
    /// child HWND is forced to the same physical extent.
    #[allow(clippy::cast_precision_loss)] // Window dimensions fit within f32 precision.
    fn apply_geometry(&self, lw: u32, lh: u32, scale: f64) {
        let (phys_w, phys_h) = Self::desired_physical(lw, lh, scale);
        #[allow(clippy::cast_possible_truncation)]
        let scale_f32 = scale as f32;

        // Keep HWND pixel size in lockstep with the renderer (no OS DPI multiply).
        self.resize_child_physical(phys_w, phys_h);

        #[cfg(any(
            all(
                feature = "backend-femtovg-gl",
                not(feature = "backend-femtovg-wgpu"),
                not(feature = "backend-skia"),
                not(feature = "backend-software")
            ),
            all(
                feature = "backend-femtovg-wgpu",
                not(feature = "backend-femtovg-gl"),
                not(feature = "backend-skia"),
                not(feature = "backend-software")
            ),
            all(
                feature = "backend-skia",
                not(feature = "backend-femtovg-gl"),
                not(feature = "backend-femtovg-wgpu"),
                not(feature = "backend-software")
            )
        ))]
        {
            self.adapter.update_size(PhysicalSize::new(phys_w, phys_h));
            self.adapter.slint_window.dispatch_event(
                slint::platform::WindowEvent::ScaleFactorChanged {
                    scale_factor: scale_f32,
                },
            );
            #[allow(clippy::cast_precision_loss)]
            self.adapter
                .slint_window
                .dispatch_event(slint::platform::WindowEvent::Resized {
                    size: LogicalSize::new(lw as f32, lh as f32),
                });
        }
        #[cfg(all(
            feature = "backend-software",
            not(feature = "backend-femtovg-gl"),
            not(feature = "backend-femtovg-wgpu"),
            not(feature = "backend-skia")
        ))]
        {
            self.wgpu.slint_window.dispatch_event(
                slint::platform::WindowEvent::ScaleFactorChanged {
                    scale_factor: scale_f32,
                },
            );
            self.wgpu
                .slint_window
                .dispatch_event(slint::platform::WindowEvent::Resized {
                    size: LogicalSize::new(lw as f32, lh as f32),
                });
            self.wgpu.slint_window.request_redraw();
            self.wgpu.pending_surface_resize.set(Some((phys_w, phys_h)));
        }

        self.logical_size.set((lw, lh));
        self.last_applied_scale.set(scale_f32);
    }

    /// Ask the host (and child) to match design logical size.
    fn queue_host_correct(&self, fitted: (u32, u32)) {
        self.pending_host_correct.set(Some(fitted));
    }

    /// Whether this frame may call host `request_resize` (embed push-back).
    ///
    /// Linux DAWs (esp. Bitwig) often ignore CLAP resize and *grow* the frame
    /// when we push back — a resize fight that clips the footer and makes
    /// knobs/sliders feel stuttery. truce-slint only host-corrects on macOS;
    /// we still correct once at open (`LxSlintEditor`) and re-assert the child.
    #[inline]
    fn host_resize_pushback_allowed() -> bool {
        // Windows: host push-back fixed multi-monitor DPI clips (Bitwig/Reaper).
        // macOS: needed for backing-scale handoff.
        // Linux: child-only re-assert — no host spam.
        !cfg!(target_os = "linux")
    }

    /// Keep child window + Slint geometry on the content scale.
    ///
    /// Critical: do **not** call `apply_geometry` every frame on a physical
    /// mismatch. That re-dispatches `ScaleFactorChanged` + Resized + GL surface
    /// resize every tick → knob/slider jank under Linux embeds where the host
    /// and child disagree for a while (or forever).
    fn reconcile_pending(&self) {
        let n = self.frames.get().wrapping_add(1);
        self.frames.set(n);

        // Editor::set_size may change design logical size (rare for LX).
        let pending = unpack_size(self.pending_size.swap(0, Ordering::Acquire));
        let logical_changed = pending.0 > 0 && pending.1 > 0 && pending != self.logical_size.get();
        if logical_changed {
            self.logical_size.set(pending);
        }

        // Host set_scale_factor writes the shared cell.
        let mut last = self.last_applied_scale.get();
        let scale_changed = self.scale.take_change(&mut last).is_some();
        let scale = self.scale.get();
        let (lw, lh) = self.logical_size.get();
        let (want_w, want_h) = Self::desired_physical(lw, lh, scale);

        let actual = self.window_ctx.size();
        let got_w = actual.physical.width;
        let got_h = actual.physical.height;
        let phys_mismatch = got_w != want_w || got_h != want_h;

        // Full geometry only when content scale or design logical size moved.
        // Physical mismatch alone → child re-assert (aggressive briefly after open).
        if scale_changed || logical_changed {
            self.apply_geometry(lw, lh, scale);
        } else if phys_mismatch {
            // First ~2s (timer ~15ms): every frame. Then ~4 Hz.
            if n <= 120 || n.is_multiple_of(15) {
                self.resize_child_physical(want_w, want_h);
            }
        }

        // Host frame push-back (non-Linux only — see host_resize_pushback_allowed).
        let host_correct = self.pending_host_correct.take();
        // Early open: push host every ~150ms while mismatched; later ~0.5s.
        let retry = phys_mismatch
            && ((n <= 120 && n.is_multiple_of(10)) || (n > 120 && n.is_multiple_of(30)));
        if Self::host_resize_pushback_allowed() && (host_correct.is_some() || retry) {
            if let Some(ref req) = self.request_resize {
                let _ = req(lw, lh);
            }
            self.resize_child_physical(want_w, want_h);
        }
    }

    fn init_policy_fields(
        policy: SizePolicy,
        request_resize: Option<RequestResizeFn>,
        open_scale: f64,
    ) -> PolicyFields {
        #[allow(clippy::cast_possible_truncation)]
        let scale_f32 = open_scale as f32;
        // Content scale is host/policy — never seed from OS DPI here when
        // host-driven (plugin path). Standalone may pass host_driven=false.
        if !policy.host_driven_scale {
            policy.scale.set(open_scale);
        }
        (
            policy.scale,
            Cell::new(scale_f32),
            policy.host_driven_scale,
            Cell::new(policy.design_size),
            policy.pending_size,
            Cell::new(None),
            request_resize,
            Cell::new(0),
        )
    }

    #[cfg(feature = "backend-femtovg-gl")]
    fn open_adapter(
        window: &WindowContext,
        size: PhysicalSize,
    ) -> Result<Rc<Adapter>, HandlerError> {
        // Soft-fail: missing GL context (old/broken GLX, no 3.2 Core) — do not panic.
        let Some(gl_context) = window.gl_context() else {
            return Err(HandlerError::from(InitError::new(
                "LX UI: OpenGL 3.2 Core unavailable or FemtoVG init failed \
                 (no OpenGL context on window — editor left closed)",
            )));
        };
        if let Err(e) = unsafe { gl_context.make_current() } {
            return Err(HandlerError::from(InitError::new(format!(
                "LX UI: OpenGL make_current failed ({e}) — editor left closed"
            ))));
        }
        // SAFETY: context is current on this GUI thread.
        if let Err(e) = unsafe { crate::open_gl_interface::reject_software_gl11(&gl_context) } {
            let _ = unsafe { gl_context.make_not_current() };
            return Err(HandlerError::from(InitError::new(format!(
                "LX UI: {e} — editor left closed"
            ))));
        }
        // Leave GL current on the GUI thread for subsequent FemtoVG frames.
        Adapter::try_new(size, gl_context.clone()).map_err(|e| {
            let _ = unsafe { gl_context.make_not_current() };
            HandlerError::from(e)
        })
    }

    #[cfg(feature = "backend-femtovg-wgpu")]
    fn open_adapter(
        window: &WindowContext,
        size: PhysicalSize,
    ) -> Result<Rc<Adapter>, HandlerError> {
        Adapter::try_new(size, window).map_err(HandlerError::from)
    }

    #[cfg(feature = "backend-skia")]
    #[allow(clippy::unnecessary_wraps)] // same signature as the fallible backends
    fn open_adapter(
        window: &WindowContext,
        size: PhysicalSize,
    ) -> Result<Rc<Adapter>, HandlerError> {
        Ok(Adapter::new(size, window))
    }

    #[cfg(any(
        feature = "backend-femtovg-gl",
        feature = "backend-femtovg-wgpu",
        feature = "backend-skia"
    ))]
    fn new<B>(
        window: &WindowContext,
        mut state: S,
        update: U,
        build: B,
        policy: SizePolicy,
        request_resize: Option<RequestResizeFn>,
        visibility: Arc<crate::visibility::Visibility>,
    ) -> Result<SlintWindow<C, S, U>, HandlerError>
    where
        B: FnOnce(&mut S) -> C + Send + 'static,
    {
        let open_scale = if policy.host_driven_scale {
            policy.scale.get()
        } else {
            window.size().scale_factor
        };
        let (lw, lh) = policy.design_size;
        let phys_w = to_physical_px(lw, open_scale);
        let phys_h = to_physical_px(lh, open_scale);

        // One-shot set_platform + per-open adapter handoff (reopen-safe).
        platform::ensure_platform();
        let adapter = Self::open_adapter(window, PhysicalSize::new(phys_w, phys_h))?;
        platform::set_next_adapter(adapter.clone() as Rc<dyn slint::platform::WindowAdapter>);

        let component = build(&mut state);
        platform::clear_next_adapter();

        // Announce open-time scale + logical size (truce-slint parity).
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        {
            adapter
                .slint_window
                .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                    scale_factor: open_scale as f32,
                });
            adapter
                .slint_window
                .dispatch_event(slint::platform::WindowEvent::Resized {
                    size: LogicalSize::new(lw as f32, lh as f32),
                });
        }

        // Force child HWND to content physical size (not OS-DPI logical).
        let _ = window.resize(dpi::PhysicalSize::new(phys_w, phys_h));

        let (
            scale,
            last_applied_scale,
            host_driven_scale,
            logical_size,
            pending_size,
            pending_host_correct,
            request_resize,
            frames,
        ) = Self::init_policy_fields(policy, request_resize, open_scale);

        // Windows: ask host to match our frame immediately (Bitwig/Reaper/FL
        // often open the parent too small, then clip the child).
        // Skia never did this; kept as-is (behavior-preserving refactor).
        if cfg!(not(feature = "backend-skia")) && Self::host_resize_pushback_allowed() {
            pending_host_correct.set(Some((lw, lh)));
        }

        Ok(SlintWindow {
            visibility,
            _poll_timer: window
                .create_timer(std::time::Duration::from_millis(16))
                .map_err(HandlerError::from)?,
            update,
            last_cursor_pos: RefCell::new(LogicalPosition::new(0.0, 0.0)),
            component,
            state: RefCell::new(state),
            adapter,
            window_ctx: window.clone(),
            key_capture: KeyCapture::default(),
            pending_clipboard_paste: Cell::new(false),
            ctrl_held: Cell::new(false),
            scale,
            last_applied_scale,
            host_driven_scale,
            logical_size,
            pending_size,
            pending_host_correct,
            request_resize,
            frames,
            #[cfg(any(feature = "backend-femtovg-gl", feature = "backend-femtovg-wgpu"))]
            render_fail_streak: Cell::new(0),
        })
    }

    #[cfg(all(
        feature = "backend-software",
        not(feature = "backend-femtovg-gl"),
        not(feature = "backend-femtovg-wgpu"),
        not(feature = "backend-skia")
    ))]
    fn new<B>(
        window: &WindowContext,
        mut state: S,
        update: U,
        build: B,
        policy: SizePolicy,
        request_resize: Option<RequestResizeFn>,
        visibility: Arc<crate::visibility::Visibility>,
    ) -> Result<SlintWindow<C, S, U>, HandlerError>
    where
        B: FnOnce(&mut S) -> C + Send + 'static,
    {
        let open_scale = if policy.host_driven_scale {
            policy.scale.get()
        } else {
            window.size().scale_factor
        };
        let (lw, lh) = policy.design_size;
        let phys_w = to_physical_px(lw, open_scale);
        let phys_h = to_physical_px(lh, open_scale);

        platform::ensure_platform();
        let slint_window = MinimalSoftwareWindow::new(
            slint::platform::software_renderer::RepaintBufferType::NewBuffer,
        );
        platform::set_next_adapter(slint_window.clone() as Rc<dyn slint::platform::WindowAdapter>);

        let component = build(&mut state);
        platform::clear_next_adapter();

        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        {
            slint_window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: open_scale as f32,
            });
            slint_window.set_size(slint::WindowSize::Physical(PhysicalSize::new(
                phys_w, phys_h,
            )));
            slint_window.dispatch_event(slint::platform::WindowEvent::Resized {
                size: LogicalSize::new(lw as f32, lh as f32),
            });
        }

        let (device, queue, surface, surface_config) = match create_wgpu_surface(window) {
            Ok(s) => s,
            Err(e) => {
                return Err(HandlerError::from(std::io::Error::other(format!(
                    "LX UI: wgpu surface init failed ({e}) — editor left closed"
                ))));
            }
        };

        let blit = BlitPipeline::new(&device, surface_config.format, phys_w, phys_h);

        let _ = window.resize(dpi::PhysicalSize::new(phys_w, phys_h));

        let (
            scale,
            last_applied_scale,
            host_driven_scale,
            logical_size,
            pending_size,
            pending_host_correct,
            request_resize,
            frames,
        ) = Self::init_policy_fields(policy, request_resize, open_scale);

        Ok(SlintWindow {
            visibility,
            _poll_timer: window
                .create_timer(std::time::Duration::from_millis(16))
                .map_err(HandlerError::from)?,
            update,
            last_cursor_pos: RefCell::new(LogicalPosition::new(0.0, 0.0)),
            component,
            state: RefCell::new(state),
            wgpu: WgpuState {
                slint_window,
                device,
                queue,
                surface,
                surface_config: RefCell::new(surface_config),
                blit: RefCell::new(blit),
                px_buf: RefCell::new(Vec::new()),
                rgba_buf: RefCell::new(Vec::new()),
                present: crate::redraw::RedrawState::default(),
                pending_surface_resize: Cell::new(None),
            },
            window_ctx: window.clone(),
            key_capture: KeyCapture::default(),
            pending_clipboard_paste: Cell::new(false),
            ctrl_held: Cell::new(false),
            scale,
            last_applied_scale,
            host_driven_scale,
            logical_size,
            pending_size,
            pending_host_correct,
            request_resize,
            frames,
        })
    }

    /// Open a parented window with the default [`SizePolicy`].
    ///
    /// # Errors
    /// Returns `Err` when the OS window cannot be created or shown.
    pub fn open_parented<P, B>(
        parent: &P,
        options: WindowSettings,
        state: S,
        build: B,
        update: U,
    ) -> Result<SlintParentedWindow, baseview::Error>
    where
        B: FnOnce(&mut S) -> C,
        B: 'static + Send,
        P: HasWindowHandle,
    {
        Self::open_parented_with_policy(
            parent,
            options,
            state,
            build,
            update,
            SizePolicy::default(),
            None,
        )
    }

    /// Open a parented window with `HiDPI` / size policy (truce-slint parity).
    ///
    /// # Errors
    /// Returns `Err` when the OS window cannot be created or shown.
    pub fn open_parented_with_policy<P, B>(
        parent: &P,
        options: WindowSettings,
        state: S,
        build: B,
        update: U,
        policy: SizePolicy,
        request_resize: Option<RequestResizeFn>,
    ) -> Result<SlintParentedWindow, baseview::Error>
    where
        B: FnOnce(&mut S) -> C,
        B: 'static + Send,
        P: HasWindowHandle,
    {
        let visibility = Arc::new(crate::visibility::Visibility::default());
        let handler_visibility = Arc::clone(&visibility);
        let options = options.with_parent(Some(parent));
        let raw_slot: Arc<Mutex<SlintRawHandle>> =
            Arc::new(Mutex::new(SlintRawHandle::Unsupported));
        let raw_slot_clone = Arc::clone(&raw_slot);
        let window = Window::create(options, move |w| {
            if let Ok(handle) = w.window_handle()
                && let Ok(mut slot) = raw_slot_clone.lock()
            {
                *slot = SlintRawHandle::from_raw(handle.as_raw());
            }
            // FemtoVG path: Result (soft-fail on GL). Other backends: always Ok.
            SlintWindow::new(
                &w,
                state,
                update,
                build,
                policy,
                request_resize,
                handler_visibility,
            )
        })?;
        window.show()?;
        let raw_handle = raw_slot.lock().map_or(SlintRawHandle::Unsupported, |g| *g);
        Ok(SlintParentedWindow {
            window,
            raw_handle,
            visibility,
        })
    }

    /// Open a standalone window and run the event loop until it closes.
    ///
    /// # Errors
    /// Returns `Err` when the OS window cannot be created.
    pub fn open_blocking<B>(
        options: WindowSettings,
        state: S,
        build: B,
        update: U,
    ) -> Result<(), baseview::Error>
    where
        B: FnOnce(&mut S) -> C + Send + 'static,
    {
        let window = Window::create(options, move |w| {
            SlintWindow::new(
                &w,
                state,
                update,
                build,
                SizePolicy::default(),
                None,
                Arc::new(crate::visibility::Visibility::default()),
            )
        })?;
        window.run_until_closed()
    }

    #[cfg(any(
        feature = "backend-femtovg-gl",
        feature = "backend-femtovg-wgpu",
        feature = "backend-skia",
        feature = "backend-software"
    ))]
    fn flush_pending_clipboard_paste(&self) {
        if self.pending_clipboard_paste.replace(false)
            && let Some(clip) = crate::platform::clipboard_get_retry()
        {
            inject_clipboard_text(self.slint_window_ref(), &clip);
        }
    }

    pub(crate) fn handle_resize(&self, new_size: &WindowSize) {
        // Standalone may mirror OS DPI into content scale. Plugin path
        // (host_driven_scale): content scale is host set_scale only (default
        // 1.0) so child pixels match CLAP/VST3 get_size = size() * host_scale.
        // Never adopt baseview's OS Xft.dpi here on the plugin path — that
        // desyncs mouse (physical / content_scale) from the rendered layout.
        if !self.host_driven_scale {
            self.scale.set(new_size.scale_factor);
        }

        let (lw, lh) = self.logical_size.get();
        let scale = self.scale.get();
        let (want_w, want_h) = Self::desired_physical(lw, lh, scale);
        let got_w = new_size.physical.width;
        let got_h = new_size.physical.height;

        // Never reflow from host HWND size. Re-assert our physical pixel size.
        // Host push-back is deferred to reconcile_pending (and skipped on Linux).
        if got_w != want_w || got_h != want_h {
            self.resize_child_physical(want_w, want_h);
            if Self::host_resize_pushback_allowed() {
                self.queue_host_correct((lw, lh));
            }
        }
    }

    pub fn window(&self) -> &slint::Window {
        self.slint_window_ref()
    }
}

impl<C, S, U> baseview::WindowHandler for SlintWindow<C, S, U>
where
    C: ComponentHandle,
    S: Send + 'static,
    U: Fn(&C, &mut S) + Send + 'static,
{
    #[cfg(any(feature = "backend-femtovg-gl", feature = "backend-femtovg-wgpu"))]
    fn draw(&self) -> Result<(), HandlerError> {
        // baseview closes the window on draw Err — swallow transient GL /
        // surface glitches (DAW context steal / driver hiccup) so the editor
        // stays open. FemtoVG-wgpu already reconfigures Lost/Outdated inside
        // begin_rendering; leftover Err (e.g. Validation) is soft-failed here.
        if !self.visibility.visible() {
            return Ok(());
        }
        if self.visibility.take_redraw() {
            // catch-up: host automation while hidden
            self.poll();
            self.adapter.redraw.resume();
        }
        let now = std::time::Instant::now();
        if !self
            .adapter
            .redraw
            .begin_frame(now, self.adapter.slint_window.has_active_animations())
        {
            return Ok(());
        }
        #[cfg(feature = "backend-femtovg-gl")]
        let result = self.adapter.renderer.render().map(|()| true);
        #[cfg(feature = "backend-femtovg-wgpu")]
        let result = self
            .adapter
            .renderer
            .render_transformed(0.0, (0.0, 0.0), self.adapter.slint_window.size())
            .map(|outcome| outcome == i_slint_core::renderer::DrawOutcome::Success);
        self.adapter
            .redraw
            .finish_frame(now, matches!(result, Ok(true)));
        match result {
            Ok(true) => {
                self.render_fail_streak.set(0);
                if self.adapter.slint_window.has_active_animations() {
                    self.window_ctx.request_redraw();
                }
            }
            Ok(false) => {}
            Err(e) => {
                let n = self.render_fail_streak.get().saturating_add(1);
                self.render_fail_streak.set(n);
                // First fail + every ~5s at 60fps so permanent blank stays visible.
                if n == 1 || n.is_multiple_of(300) {
                    eprintln!("LX UI: render failed, frame skipped ({n} consecutive): {e}");
                }
            }
        }
        Ok(())
    }

    #[cfg(all(
        feature = "backend-skia",
        not(feature = "backend-femtovg-gl"),
        not(feature = "backend-femtovg-wgpu"),
        not(feature = "backend-software")
    ))]
    fn draw(&self) -> Result<(), HandlerError> {
        if !self.visibility.visible() {
            return Ok(());
        }
        if self.visibility.take_redraw() {
            // catch-up: host automation while hidden
            self.poll();
            self.adapter.redraw.resume();
        }
        let now = std::time::Instant::now();
        if !self
            .adapter
            .redraw
            .begin_frame(now, self.adapter.slint_window.has_active_animations())
        {
            return Ok(());
        }
        let result = self.adapter.renderer.render();
        self.adapter.redraw.finish_frame(
            now,
            matches!(result, Ok(i_slint_core::renderer::DrawOutcome::Success)),
        );
        if matches!(result, Ok(i_slint_core::renderer::DrawOutcome::Success))
            && self.adapter.slint_window.has_active_animations()
        {
            self.window_ctx.request_redraw();
        }
        result.map(|_| ()).map_err(HandlerError::from)
    }

    #[cfg(all(
        feature = "backend-software",
        not(feature = "backend-femtovg-gl"),
        not(feature = "backend-femtovg-wgpu"),
        not(feature = "backend-skia")
    ))]
    fn draw(&self) -> Result<(), HandlerError> {
        if !self.visibility.visible() {
            return Ok(());
        }
        if self.visibility.take_redraw() {
            // catch-up: host automation while hidden
            self.poll();
            self.wgpu.slint_window.request_redraw();
            self.wgpu.present.resume();
        }
        if let Some((width, height)) = self.wgpu.pending_surface_resize.take() {
            let mut config = self.wgpu.surface_config.borrow_mut();
            config.width = width.max(1);
            config.height = height.max(1);
            self.wgpu.surface.configure(&self.wgpu.device, &config);
            self.wgpu
                .blit
                .borrow_mut()
                .resize(&self.wgpu.device, width, height);
        }
        let sc = self.wgpu.surface_config.borrow();
        let (surf_w, surf_h) = (sc.width, sc.height);
        drop(sc);

        if render_to_rgba_if_needed(
            &self.wgpu.slint_window,
            surf_w,
            surf_h,
            &mut self.wgpu.px_buf.borrow_mut(),
            &mut self.wgpu.rgba_buf.borrow_mut(),
        ) {
            self.wgpu.present.request();
        }
        let now = std::time::Instant::now();
        if !self
            .wgpu
            .present
            .begin_frame(now, self.wgpu.slint_window.has_active_animations())
        {
            return Ok(());
        }

        let surface_texture = match self.wgpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                self.wgpu.present.finish_frame(now, false);
                return Ok(());
            }
            e => {
                return Err(string_err(format!("get_current_texture: {e:?}")));
            }
        };

        let rgba = self.wgpu.rgba_buf.borrow();
        self.wgpu.blit.borrow().update(&self.wgpu.queue, &rgba);
        drop(rgba);

        let view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder =
            self.wgpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("slint-wgpu-frame"),
                });
        let sc = self.wgpu.surface_config.borrow();
        self.wgpu
            .blit
            .borrow()
            .render(&self.wgpu.queue, &mut encoder, &view, sc.width, sc.height);
        drop(sc);
        self.wgpu.queue.submit(std::iter::once(encoder.finish()));
        self.wgpu.queue.present(surface_texture);
        self.wgpu.present.finish_frame(now, true);
        if self.wgpu.slint_window.has_active_animations() {
            self.window_ctx.request_redraw();
        }

        Ok(())
    }

    fn poll(&self) {
        slint::platform::update_timers_and_animations();
        self.flush_pending_clipboard_paste();
        self.reconcile_pending();
        (self.update)(&self.component, &mut *self.state.borrow_mut());
    }

    fn on_timer(&self, _timer: &baseview::TimerHandle) {
        if !self.visibility.visible() {
            return;
        }
        self.poll();
        #[cfg(any(
            feature = "backend-femtovg-gl",
            feature = "backend-femtovg-wgpu",
            feature = "backend-skia"
        ))]
        let needs_draw = self.visibility.redraw_pending()
            || self.adapter.redraw.ready(
                std::time::Instant::now(),
                self.adapter.slint_window.has_active_animations(),
            );
        #[cfg(all(
            feature = "backend-software",
            not(feature = "backend-femtovg-gl"),
            not(feature = "backend-femtovg-wgpu"),
            not(feature = "backend-skia")
        ))]
        let needs_draw = {
            let pending_resize = self.wgpu.pending_surface_resize.get().is_some();
            if !pending_resize {
                let sc = self.wgpu.surface_config.borrow();
                let (surf_w, surf_h) = (sc.width, sc.height);
                drop(sc);
                if render_to_rgba_if_needed(
                    &self.wgpu.slint_window,
                    surf_w,
                    surf_h,
                    &mut self.wgpu.px_buf.borrow_mut(),
                    &mut self.wgpu.rgba_buf.borrow_mut(),
                ) {
                    self.wgpu.present.request();
                }
            }
            pending_resize
                || self.visibility.redraw_pending()
                || self.wgpu.present.ready(
                    std::time::Instant::now(),
                    self.wgpu.slint_window.has_active_animations(),
                )
        };
        if needs_draw {
            self.window_ctx.request_redraw();
        }
    }

    fn damage(&self, _area: baseview::DamageArea) {
        #[cfg(any(
            feature = "backend-femtovg-gl",
            feature = "backend-femtovg-wgpu",
            feature = "backend-skia"
        ))]
        self.adapter.redraw.request();
        #[cfg(all(
            feature = "backend-software",
            not(feature = "backend-femtovg-gl"),
            not(feature = "backend-femtovg-wgpu"),
            not(feature = "backend-skia")
        ))]
        self.wgpu.present.request();
    }
    // ponytail: one big event-dispatch match; splitting it hurts readability.
    #[allow(clippy::too_many_lines)]
    fn on_event(&self, event: Event) -> EventStatus {
        match event {
            Event::Mouse(mouse_event) => {
                let slint_mouse_event = match mouse_event {
                    baseview::MouseEvent::CursorMoved { position, .. } => {
                        // baseview (Win/X11/macOS) delivers child-window pixels
                        // (physical). Slint Pointer* wants logical points =
                        // physical / content scale (host set_scale, default 1.0).
                        // Must use content scale, NOT baseview OS Xft.dpi — those
                        // diverge on Linux HiDPI and make knobs "fight" the cursor.
                        let s = self.last_applied_scale.get().max(0.001);
                        #[allow(clippy::cast_possible_truncation)]
                        let pos =
                            LogicalPosition::new(position.x as f32 / s, position.y as f32 / s);
                        *self.last_cursor_pos.borrow_mut() = pos;
                        WindowEvent::PointerMoved { position: pos }
                    }
                    baseview::MouseEvent::ButtonPressed { button, .. } => {
                        // WS_CHILD plugin windows don't receive WM_KEYDOWN
                        // until focused; baseview doesn't SetFocus on click,
                        // so we do it here. Without this, TextInput never sees
                        // keystrokes on Windows (truce-slint parity).
                        #[cfg(target_os = "windows")]
                        if !self.window_ctx.has_focus() {
                            let _ = self.window_ctx.focus();
                        }
                        let slint_button = translate_mouse_button(button);
                        WindowEvent::PointerPressed {
                            button: slint_button,
                            position: *self.last_cursor_pos.borrow(),
                        }
                    }
                    baseview::MouseEvent::ButtonReleased { button, .. } => {
                        let slint_button = translate_mouse_button(button);
                        WindowEvent::PointerReleased {
                            button: slint_button,
                            position: *self.last_cursor_pos.borrow(),
                        }
                    }
                    baseview::MouseEvent::WheelScrolled { delta, .. } => {
                        // baseview has no position on WheelScrolled; same as
                        // ButtonPressed/Released — use last CursorMoved.
                        let s = self.last_applied_scale.get().max(0.001);
                        let (delta_x, delta_y) = match delta {
                            baseview::ScrollDelta::Lines { x, y } => (x * 20.0, y * 20.0),
                            // Physical pixels from the OS; Slint wants logical.
                            baseview::ScrollDelta::Pixels { x, y } => (x / s, y / s),
                        };
                        WindowEvent::PointerScrolled {
                            position: *self.last_cursor_pos.borrow(),
                            delta_x,
                            delta_y,
                        }
                    }
                    baseview::MouseEvent::CursorLeft => WindowEvent::PointerExited,
                    _ => return EventStatus::Ignored,
                };

                self.slint_window_ref().dispatch_event(slint_mouse_event);
                EventStatus::Captured
            }
            Event::Keyboard(key_event) => {
                use keyboard_types::{Key as KK, KeyState, Modifiers, NamedKey};
                use slint::platform::Key as SK;

                let win = self.slint_window_ref();
                let mods = key_event.modifiers;
                let is_down = matches!(key_event.state, KeyState::Down);
                let is_up = matches!(key_event.state, KeyState::Up);

                // Track Control ourselves: hosts may drop the modifier flag
                // on the character event even while Control is physically held.
                if matches!(&key_event.key, KK::Named(NamedKey::Control)) {
                    self.ctrl_held.set(is_down);
                }
                let ctrl = mods.contains(Modifiers::CONTROL) || self.ctrl_held.get();

                let is_modifier = matches!(
                    &key_event.key,
                    KK::Named(
                        NamedKey::Control
                            | NamedKey::Shift
                            | NamedKey::Alt
                            | NamedKey::Meta
                            | NamedKey::AltGraph
                            | NamedKey::CapsLock
                    )
                );

                // ── Ctrl+V / Paste: capture and defer to poll ───────────
                // Reading the OS clipboard inside WM_KEYDOWN/WM_CHAR fails
                // re-entrantly: the host has the clipboard open while the key
                // message is in flight. Set a flag and read it on the next
                // frame, when the host has closed the clipboard.
                let is_paste_key = match &key_event.key {
                    KK::Named(NamedKey::Paste) => true,
                    KK::Character(s) if s.eq_ignore_ascii_case("v") => true,
                    _ if key_event.code == Code::KeyV => true,
                    _ => false,
                };
                if is_down
                    && !key_event.repeat
                    && is_paste_key
                    && (ctrl || matches!(&key_event.key, KK::Named(NamedKey::Paste)))
                {
                    self.pending_clipboard_paste.set(true);
                    return EventStatus::Captured;
                }

                // Sync Control from event flags (hosts drop pure Control keys).
                if !is_modifier && is_down {
                    if ctrl {
                        win.dispatch_event(WindowEvent::KeyPressed {
                            text: SK::Control.into(),
                        });
                    } else {
                        win.dispatch_event(WindowEvent::KeyReleased {
                            text: SK::Control.into(),
                        });
                    }
                }

                // Ctrl+C / Ctrl+X still go through StandardShortcut + Platform.
                let text: Option<slint::SharedString> = match &key_event.key {
                    KK::Named(NamedKey::Copy) if is_down => {
                        win.dispatch_event(WindowEvent::KeyPressed {
                            text: SK::Control.into(),
                        });
                        Some("c".into())
                    }
                    KK::Named(NamedKey::Cut) if is_down => {
                        win.dispatch_event(WindowEvent::KeyPressed {
                            text: SK::Control.into(),
                        });
                        Some("x".into())
                    }
                    KK::Character(s) if mods.contains(Modifiers::CONTROL) => {
                        Some(s.to_lowercase().into())
                    }
                    other => crate::translate::translate_virtual_key(other),
                };

                if let Some(key) = text {
                    let e = match (key_event.state, key_event.repeat) {
                        (KeyState::Down, true) => WindowEvent::KeyPressRepeated { text: key },
                        (KeyState::Down, false) => WindowEvent::KeyPressed { text: key },
                        (KeyState::Up, _) => WindowEvent::KeyReleased { text: key },
                    };
                    win.dispatch_event(e);
                }

                let _ = is_up;

                match &self.key_capture {
                    KeyCapture::CaptureAll => EventStatus::Captured,
                    KeyCapture::IgnoreAll => EventStatus::Ignored,
                    KeyCapture::CaptureKeys(keys) => {
                        if keys.contains(&key_event.key) {
                            EventStatus::Captured
                        } else {
                            EventStatus::Ignored
                        }
                    }
                    KeyCapture::IgnoreKeys(keys) => {
                        if keys.contains(&key_event.key) {
                            EventStatus::Ignored
                        } else {
                            EventStatus::Captured
                        }
                    }
                }
            }
            _ => EventStatus::Ignored,
        }
    }

    fn resized(&self, new_size: baseview::WindowSize) -> Result<(), HandlerError> {
        self.handle_resize(&new_size);
        Ok(())
    }
}

/// Paste into the focused `TextInput` without `Platform::clipboard_text`:
/// clear Control, Select-All, then type each character.
fn inject_clipboard_text(win: &slint::Window, text: &str) {
    use slint::platform::Key as SK;
    // Ensure Control is not held (would turn letters into shortcuts).
    win.dispatch_event(WindowEvent::KeyReleased {
        text: SK::Control.into(),
    });
    // Select all so we replace the current field contents (path fields).
    win.dispatch_event(WindowEvent::KeyPressed {
        text: SK::Control.into(),
    });
    win.dispatch_event(WindowEvent::KeyPressed { text: "a".into() });
    win.dispatch_event(WindowEvent::KeyReleased {
        text: SK::Control.into(),
    });
    for ch in text.chars() {
        // Skip control chars (CR/LF from multi-line copies).
        if ch.is_control() {
            continue;
        }
        let t: slint::SharedString = ch.to_string().into();
        win.dispatch_event(WindowEvent::KeyPressed { text: t.clone() });
        win.dispatch_event(WindowEvent::KeyReleased { text: t });
    }
}

// --- wgpu surface creation ---

#[cfg(feature = "backend-software")]
fn string_err(s: impl Into<String>) -> HandlerError {
    HandlerError::from(std::io::Error::other(s.into()))
}

#[cfg(feature = "backend-software")]
fn create_wgpu_surface(
    window: &WindowContext,
) -> Result<
    (
        wgpu::Device,
        wgpu::Queue,
        wgpu::Surface<'static>,
        wgpu::SurfaceConfiguration,
    ),
    String,
> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        #[cfg(feature = "backend-wgpu-vulkan")]
        backends: wgpu::Backends::VULKAN,
        #[cfg(not(feature = "backend-wgpu-vulkan"))]
        backends: wgpu::Backends::all(),
        flags: wgpu::InstanceFlags::default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        backend_options: wgpu::BackendOptions::default(),
        display: None,
    });

    // SAFETY: WindowContext is valid for the handler's lifetime.
    let surface = unsafe {
        let rwh = window
            .window_handle()
            .map_err(|e| format!("window_handle: {e}"))?;
        let rdh = window
            .display_handle()
            .map_err(|e| format!("display_handle: {e}"))?;
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: Some(rdh.as_raw()),
            raw_window_handle: rwh.as_raw(),
        })
    }
    .map_err(|e| format!("create_surface: {e}"))?;

    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    }))
    .map_err(|e| format!("no wgpu adapter: {e}"))?;

    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("slint-baseview-wgpu"),
        required_features: wgpu::Features::empty(),
        required_limits: adapter.limits(),
        experimental_features: wgpu::ExperimentalFeatures::default(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|e| format!("request_device: {e}"))?;

    let caps = surface.get_capabilities(&adapter);
    let format = caps
        .formats
        .iter()
        .find(|f| f.is_srgb())
        .copied()
        .unwrap_or(caps.formats[0]);

    let phys = window.size().physical;
    let surface_config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width: phys.width.max(1),
        height: phys.height.max(1),
        present_mode: wgpu::PresentMode::AutoVsync,
        desired_maximum_frame_latency: 2,
        alpha_mode: wgpu::CompositeAlphaMode::Auto,
        view_formats: vec![],
        color_space: wgpu::SurfaceColorSpace::Auto,
    };
    surface.configure(&device, &surface_config);

    Ok((device, queue, surface, surface_config))
}
