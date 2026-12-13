//! openDAW device-panel feature strings + page→`ParamEventQueue` mapping.
//!
//! FFI (`clap.webview/3`, `opendaw.device-panel/1`) is wired from `lib.rs` on
//! `wasm32` when `PluginLogic::web_device_panel()` opts in.

use aura_core::events::{ParamEvent, ParamEventQueue};
use aura_core::{WebDevicePanel, WebEditor};
use aura_params::Params;
use aura_webclap::{HOVER_NONE, PageMessage, decode_page_message};
use clap_sys::id::CLAP_INVALID_ID;

/// openDAW device-panel height (px).
pub(crate) const OPENDAW_PANEL_HEIGHT: u32 = 176;

/// Descriptor feature: plugin ships an openDAW device panel.
pub(crate) const OPENDAW_FEATURE_DEVICE_PANEL: &str = "opendaw:device-panel";

/// Extension id string for `opendaw.device-panel/1`.
pub(crate) const OPENDAW_EXT_DEVICE_PANEL: &str = "opendaw.device-panel/1";

/// `opendaw:device-panel-width:<w>` for cloud index / pre-size.
#[must_use]
pub(crate) fn opendaw_device_panel_width_feature(width_at_176: u32) -> String {
    format!("opendaw:device-panel-width:{width_at_176}")
}

/// Width at `height` preserving the 176-px reference aspect.
#[must_use]
pub(crate) fn panel_width_at(width_at_176: u32, height: u32) -> u32 {
    if height == 0 || width_at_176 == 0 {
        return 0;
    }
    ((f64::from(height) * f64::from(width_at_176)) / f64::from(OPENDAW_PANEL_HEIGHT)).round() as u32
}

/// `clap.webview` page: editor window, else panel, else `/`.
#[must_use]
pub(crate) fn clap_webview_uri(
    editor: Option<WebEditor>,
    panel: Option<WebDevicePanel>,
) -> &'static str {
    editor
        .map(|e| e.uri)
        .or_else(|| panel.map(|p| p.uri))
        .unwrap_or("/")
}

/// `opendaw.device-panel` page. Never the editor URI.
#[must_use]
pub(crate) fn device_panel_uri(panel: Option<WebDevicePanel>) -> Option<&'static str> {
    panel.map(|p| p.uri)
}

/// Default `clap.gui` size: editor design size, else panel at 176 px high.
#[must_use]
pub(crate) fn web_gui_preferred_size(
    editor: Option<WebEditor>,
    panel: Option<WebDevicePanel>,
) -> (u32, u32) {
    if let Some(e) = editor {
        (e.width.max(1), e.height.max(1))
    } else if let Some(p) = panel {
        (p.width_at_176.max(1), OPENDAW_PANEL_HEIGHT)
    } else {
        (1, 1)
    }
}

/// openDAW Open UI is a floating webview; prefer floating when an editor exists.
#[must_use]
pub(crate) fn wasm_prefers_floating(editor: Option<&WebEditor>) -> bool {
    editor.is_some()
}

/// Resize aspect: editor design, else panel 176-px reference.
#[must_use]
pub(crate) fn web_gui_aspect(
    editor: Option<WebEditor>,
    panel: Option<WebDevicePanel>,
) -> Option<(u32, u32)> {
    if let Some(e) = editor {
        Some((e.width.max(1), e.height.max(1)))
    } else {
        panel.map(|p| (p.width_at_176.max(1), OPENDAW_PANEL_HEIGHT))
    }
}

/// Result of applying a decoded page frame to params + queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageApply {
    /// Truncated / unknown type — no queue mutation; `receive` returns false.
    BadFrame,
    /// Well-formed frame for an unknown param id — no `set_plain` / queue push.
    UnknownParam,
    /// POLL: caller should `encode_status` + `host_webview.send`.
    Poll,
    /// HOVER: pass `param_id` to `clap_host_param_hovered.update` (`CLAP_INVALID_ID` = none).
    Hover(u32),
    /// BEGIN / SET / END applied; `mark_dirty` only on END.
    Param { mark_dirty: bool },
}

/// Decode `buf` and map into `ParamEventQueue` / `set_plain`. Never panics.
#[must_use]
pub(crate) fn apply_page_bytes(
    buf: &[u8],
    params: &dyn Params,
    queue: &ParamEventQueue,
) -> PageApply {
    let Some(msg) = decode_page_message(buf) else {
        return PageApply::BadFrame;
    };
    apply_page_message(msg, params, queue)
}

fn known_param(params: &dyn Params, id: u32) -> bool {
    params.get_plain(id).is_some()
}

/// Map one [`PageMessage`] into queue / store. Unknown ids skip `set_plain` and queue.
#[must_use]
pub(crate) fn apply_page_message(
    msg: PageMessage,
    params: &dyn Params,
    queue: &ParamEventQueue,
) -> PageApply {
    match msg {
        PageMessage::Poll => PageApply::Poll,
        PageMessage::Hover(id) => {
            let out = if id == HOVER_NONE || !known_param(params, id) {
                CLAP_INVALID_ID
            } else {
                id
            };
            PageApply::Hover(out)
        }
        PageMessage::ParamBegin(id) => {
            if !known_param(params, id) {
                return PageApply::UnknownParam;
            }
            queue.push(ParamEvent::GestureBegin(id));
            PageApply::Param { mark_dirty: false }
        }
        PageMessage::ParamSet { id, value } => {
            if !known_param(params, id) {
                return PageApply::UnknownParam;
            }
            params.set_plain(id, value);
            let plain = params.get_plain(id).unwrap_or(value);
            queue.push(ParamEvent::Value { id, plain });
            PageApply::Param { mark_dirty: false }
        }
        PageMessage::ParamEnd(id) => {
            if !known_param(params, id) {
                return PageApply::UnknownParam;
            }
            queue.push(ParamEvent::GestureEnd(id));
            PageApply::Param { mark_dirty: true }
        }
    }
}

/// Collect `(id, plain)` for every known param (status POLL reply).
pub(crate) fn collect_status_values(params: &dyn Params) -> Vec<(u32, f64)> {
    let infos = params.param_infos();
    let mut out = Vec::with_capacity(infos.len());
    for info in infos {
        if let Some(v) = params.get_plain(info.id) {
            out.push((info.id, v));
        }
    }
    out
}

/// Call `clap_host_param_hovered.update` when the host offers it.
///
/// Missing extension / null `update` is success (same policy as optional
/// `host_state.mark_dirty`). Always returns `true`.
pub(crate) fn notify_param_hovered(
    update: Option<unsafe extern "C" fn(host: *const clap_sys::host::clap_host, id: u32)>,
    host: *const clap_sys::host::clap_host,
    param_id: u32,
) -> bool {
    if let Some(update) = update {
        unsafe { update(host, param_id) };
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use aura_core::{WebDevicePanel, WebEditor};
    use aura_params::{ParamFlags, ParamInfo, ParamRange, ParamUnit, ParamValueKind};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    struct MockParams {
        id: u32,
        plain: AtomicU64,
        set_called: AtomicBool,
    }

    impl MockParams {
        fn new(id: u32, plain: f64) -> Self {
            Self {
                id,
                plain: AtomicU64::new(plain.to_bits()),
                set_called: AtomicBool::new(false),
            }
        }
    }

    impl aura_params::__private::Sealed for MockParams {}

    impl Params for MockParams {
        fn param_infos(&self) -> Vec<ParamInfo> {
            vec![ParamInfo {
                id: self.id,
                name: "Gain",
                short_name: "Gain",
                group: "",
                range: ParamRange::Linear {
                    min: -24.0,
                    max: 24.0,
                },
                default_plain: 0.0,
                flags: ParamFlags::empty(),
                unit: ParamUnit::None,
                kind: ParamValueKind::Float,
                midi_map: None,
                midi_channel: None,
            }]
        }
        fn count(&self) -> usize {
            1
        }
        fn get_plain(&self, id: u32) -> Option<f64> {
            (id == self.id).then(|| f64::from_bits(self.plain.load(Ordering::Relaxed)))
        }
        fn get_normalized(&self, id: u32) -> Option<f64> {
            self.get_plain(id).map(|v| (v + 24.0) / 48.0)
        }
        fn set_plain(&self, id: u32, value: f64) {
            if id != self.id {
                return;
            }
            self.set_called.store(true, Ordering::Relaxed);
            self.plain.store(value.to_bits(), Ordering::Relaxed);
        }
        fn set_normalized(&self, id: u32, value: f64) {
            self.set_plain(id, value * 48.0 - 24.0);
        }
        fn format_value(&self, _: u32, _: f64) -> Option<String> {
            None
        }
        fn parse_value(&self, _: u32, _: &str) -> Option<f64> {
            None
        }
        fn snap_smoothers(&self) {}
        fn set_sample_rate(&self, _: f64) {}
        fn collect_values(&self) -> (Vec<u32>, Vec<f64>) {
            (vec![self.id], vec![self.get_plain(self.id).unwrap_or(0.0)])
        }
        fn restore_values(&self, _: &[(u32, f64)]) {}
    }

    fn encode_begin(id: u32) -> [u8; 8] {
        let mut buf = [0u8; 8];
        buf[0] = 2;
        buf[4..8].copy_from_slice(&id.to_le_bytes());
        buf
    }

    fn encode_set(id: u32, value: f64) -> [u8; 16] {
        let mut buf = [0u8; 16];
        buf[0] = 3;
        buf[4..8].copy_from_slice(&id.to_le_bytes());
        buf[8..16].copy_from_slice(&value.to_le_bytes());
        buf
    }

    fn encode_end(id: u32) -> [u8; 8] {
        let mut buf = [0u8; 8];
        buf[0] = 4;
        buf[4..8].copy_from_slice(&id.to_le_bytes());
        buf
    }

    #[test]
    fn device_panel_feature_strings() {
        assert_eq!(
            opendaw_device_panel_width_feature(70),
            "opendaw:device-panel-width:70"
        );
        assert_eq!(OPENDAW_FEATURE_DEVICE_PANEL, "opendaw:device-panel");
        assert_eq!(OPENDAW_EXT_DEVICE_PANEL, "opendaw.device-panel/1");
    }

    fn panel() -> WebDevicePanel {
        WebDevicePanel {
            uri: "/index.html",
            width_at_176: 120,
        }
    }

    fn editor() -> WebEditor {
        WebEditor {
            uri: "/editor.html",
            width: 320,
            height: 220,
        }
    }

    #[test]
    fn clap_webview_uri_prefers_editor_then_panel() {
        assert_eq!(
            clap_webview_uri(Some(editor()), Some(panel())),
            "/editor.html"
        );
        assert_eq!(clap_webview_uri(None, Some(panel())), "/index.html");
        assert_eq!(clap_webview_uri(Some(editor()), None), "/editor.html");
        assert_eq!(clap_webview_uri(None, None), "/");
    }

    #[test]
    fn device_panel_uri_is_panel_only() {
        assert_eq!(device_panel_uri(Some(panel())), Some("/index.html"));
        assert_eq!(device_panel_uri(None), None);
    }

    #[test]
    fn web_gui_preferred_size_prefers_editor() {
        assert_eq!(
            web_gui_preferred_size(Some(editor()), Some(panel())),
            (320, 220)
        );
        assert_eq!(web_gui_preferred_size(None, Some(panel())), (120, 176));
        assert_eq!(web_gui_preferred_size(Some(editor()), None), (320, 220));
        assert_eq!(web_gui_preferred_size(None, None), (1, 1));
    }

    #[test]
    fn wasm_prefers_floating_when_editor_set() {
        assert!(wasm_prefers_floating(Some(&editor())));
        assert!(!wasm_prefers_floating(None));
    }

    #[test]
    fn page_set_enqueues_gesture_value() {
        let params = MockParams::new(1, 0.0);
        let queue = ParamEventQueue::with_params([1]);

        assert_eq!(
            apply_page_bytes(&encode_begin(1), &params, &queue),
            PageApply::Param { mark_dirty: false }
        );
        assert_eq!(
            apply_page_bytes(&encode_set(1, -6.0), &params, &queue),
            PageApply::Param { mark_dirty: false }
        );
        assert!(params.set_called.load(Ordering::Relaxed));
        assert_eq!(params.get_plain(1), Some(-6.0));
        assert_eq!(
            apply_page_bytes(&encode_end(1), &params, &queue),
            PageApply::Param { mark_dirty: true }
        );

        let drained = queue.drain();
        assert_eq!(
            drained,
            [
                ParamEvent::GestureBegin(1),
                ParamEvent::Value { id: 1, plain: -6.0 },
                ParamEvent::GestureEnd(1),
            ]
        );
    }

    #[test]
    fn truncated_page_set_pushes_nothing() {
        let params = MockParams::new(1, 0.0);
        let queue = ParamEventQueue::with_params([1]);
        // SET header + id only — missing f64 (Task 1 decode contract).
        let truncated = [3u8, 0, 0, 0, 1, 0, 0, 0];
        assert_eq!(
            apply_page_bytes(&truncated, &params, &queue),
            PageApply::BadFrame
        );
        assert!(!params.set_called.load(Ordering::Relaxed));
        assert_eq!(queue.drain(), []);
    }

    #[test]
    fn unknown_param_id_skips_set_plain_and_queue() {
        let params = MockParams::new(1, 0.0);
        let queue = ParamEventQueue::with_params([1]);
        assert_eq!(
            apply_page_bytes(&encode_set(99, 1.0), &params, &queue),
            PageApply::UnknownParam
        );
        assert!(!params.set_called.load(Ordering::Relaxed));
        assert_eq!(queue.drain(), []);
        assert_eq!(
            apply_page_bytes(&encode_begin(99), &params, &queue),
            PageApply::UnknownParam
        );
        assert_eq!(queue.drain(), []);
    }

    #[test]
    fn panel_width_scales_from_176() {
        assert_eq!(panel_width_at(70, 176), 70);
        assert_eq!(panel_width_at(70, 352), 140);
    }

    #[test]
    fn hover_without_host_ext_still_ok() {
        use std::sync::atomic::AtomicU32;
        static LAST: AtomicU32 = AtomicU32::new(0);
        unsafe extern "C" fn record(_host: *const clap_sys::host::clap_host, id: u32) {
            LAST.store(id, Ordering::Relaxed);
        }

        LAST.store(0, Ordering::Relaxed);
        assert!(notify_param_hovered(None, std::ptr::null(), 7));
        assert_eq!(LAST.load(Ordering::Relaxed), 0);

        assert!(notify_param_hovered(Some(record), std::ptr::null(), 7));
        assert_eq!(LAST.load(Ordering::Relaxed), 7);

        let params = MockParams::new(1, 0.0);
        let queue = ParamEventQueue::with_params([1]);
        let mut hover = [0u8; 8];
        hover[0] = 7;
        hover[4..8].copy_from_slice(&1u32.to_le_bytes());
        assert!(matches!(
            apply_page_bytes(&hover, &params, &queue),
            PageApply::Hover(1)
        ));
        // Receive maps Hover → notify_param_hovered(None, …) when host lacks ext.
        assert!(notify_param_hovered(None, std::ptr::null(), 1));
    }
}
