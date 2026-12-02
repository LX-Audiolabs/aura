//! Host-facing editor trait (windowing: `aura-baseview`; adapter: `aura-editor`).

use std::sync::Arc;

use aura_params::Params;

/// Raw platform window handle for GUI parenting.
#[derive(Clone, Copy, Debug)]
pub enum RawWindowHandle {
    AppKit(*mut std::ffi::c_void),
    Win32(*mut std::ffi::c_void),
    X11(u64),
    /// Wayland / other — opaque for now.
    Other(*mut std::ffi::c_void),
}

// SAFETY: handles are only used on the UI thread by format wrappers / editor.
unsafe impl Send for RawWindowHandle {}

/// Bridge editor ↔ host / param store (minimal).
///
/// Format wrappers will implement this; `aura-editor` adapter calls it.
pub trait EditorBridge: Send + Sync {
    fn begin_edit(&self, id: u32);
    fn set_param(&self, id: u32, normalized: f64);
    /// Notify the host of an ordered editor edit without changing the parameter
    /// mirror. Products with their own command queue apply the edit separately.
    /// `plain` is the actual value, not normalized. Default: no notification.
    fn notify_param_edit(&self, _id: u32, _plain: f64) {}
    fn end_edit(&self, id: u32);
    fn get_param(&self, id: u32) -> f64;
    fn get_param_plain(&self, id: u32) -> f64;

    /// Current host track metadata, queried on the editor/main thread.
    fn track_info(&self) -> Option<HostTrackInfo> {
        None
    }
    fn request_resize(&self, w: u32, h: u32) -> bool {
        let _ = (w, h);
        false
    }

    /// Content-scale hint the editor discovered itself — e.g. the real OS DPI
    /// on Windows when the host never called the format's `set_scale` (Bitwig
    /// on Win32 sizes the embed frame from OS DPI, not `clap gui.set_scale`).
    ///
    /// Wrappers store it in the same cell `get_size` reads, so the reported
    /// host frame becomes `logical × hint` and matches the rendered child.
    /// Default: no-op (host owns the scale).
    fn set_scale_hint(&self, scale: f64) {
        let _ = scale;
    }

    /// Ask the host to invalidate cached parameter values without automation.
    /// Default: no-op. CLAP delivers `CLAP_PARAM_RESCAN_VALUES` on the main thread.
    fn request_param_rescan(&self) {}
}

/// Track name and color supplied by a plugin host.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostTrackInfo {
    pub name: Option<String>,
    /// Red, green, blue, alpha.
    pub color: Option<[u8; 4]>,
}

/// Context passed to [`Editor::open`].
#[derive(Clone)]
pub struct PluginContext {
    pub params: Arc<dyn Params>,
    pub bridge: Option<Arc<dyn EditorBridge>>,
    pub sample_rate: f64,
}

impl PluginContext {
    #[must_use]
    pub fn new(params: Arc<dyn Params>) -> Self {
        Self {
            params,
            bridge: None,
            sample_rate: 44_100.0,
        }
    }

    #[must_use]
    pub fn with_bridge(mut self, bridge: Arc<dyn EditorBridge>) -> Self {
        self.bridge = Some(bridge);
        self
    }

    #[must_use]
    pub fn with_sample_rate(mut self, sr: f64) -> Self {
        self.sample_rate = sr;
        self
    }
}

/// Plugin GUI editor — host open/close/idle/resize.
///
/// Concrete UIs: window stack in `aura-baseview`; host adapter in `aura-editor`.
pub trait Editor: Send {
    fn size(&self) -> (u32, u32);

    fn open(&mut self, parent: RawWindowHandle, context: PluginContext);

    fn close(&mut self);

    /// Show the editor window (CLAP `gui.show`). Default: no-op.
    fn show(&mut self) {}

    /// Hide the editor window without destroying it (CLAP `gui.hide`).
    fn hide(&mut self) {}

    fn idle(&mut self) {}

    fn set_size(&mut self, _width: u32, _height: u32) -> bool {
        false
    }

    fn can_resize(&self) -> bool {
        false
    }

    fn min_size(&self) -> (u32, u32) {
        (1, 1)
    }

    fn max_size(&self) -> (u32, u32) {
        (u32::MAX, u32::MAX)
    }

    fn set_scale(&mut self, _scale: f64) {}

    fn state_changed(&mut self) {}

    /// Native widget handle for hosts that require it (e.g. LV2 UI).
    ///
    /// `None` means the toolkit did not expose a handle, or the editor is
    /// closed. The pointer is only valid while the editor is open.
    fn native_handle(&self) -> Option<RawWindowHandle> {
        None
    }
}

/// Box a concrete editor into `Box<dyn Editor>`.
pub trait IntoEditor {
    fn into_editor(self) -> Box<dyn Editor>;
}

impl<E: Editor + 'static> IntoEditor for E {
    fn into_editor(self) -> Box<dyn Editor> {
        Box::new(self)
    }
}
