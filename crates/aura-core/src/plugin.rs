//! User-facing plugin logic (minimal f32 leaf).

use std::sync::Arc;

use aura_params::Params;

use crate::buffer::AudioBuffer;
use crate::bus::BusLayout;
use crate::config::AudioConfig;
use crate::editor::Editor;
use crate::info::PluginInfo;
use crate::preset::{FactoryPreset, FactoryPresetState};
use crate::process::{ProcessContext, ProcessStatus};
use crate::state::StateContext;

/// One entry in a plugin's custom note-name table (`CLAP_EXT_NOTE_NAME`).
///
/// Set `port`, `channel`, or `key` to `-1` to match any value (wildcard).
pub struct NoteNameEntry {
    pub port: i16,
    pub channel: i16,
    pub key: i16,
    pub name: &'static str,
}

/// One curated CLAP remote-controls page. Hosts may persist `page_id`, so keep
/// it stable. Missing parameter slots remain unassigned.
///
/// `param_ids` lists at most 8 entries (CLAP remote-controls slot count);
/// format wrappers drop extras.
pub struct RemoteControlsPage {
    pub page_id: u32,
    pub section_name: &'static str,
    pub page_name: &'static str,
    pub param_ids: &'static [u32],
    pub is_for_preset: bool,
}

/// One host context-menu action supplied by a plugin.
pub struct ContextMenuEntry {
    pub action_id: u32,
    pub label: &'static str,
    pub is_enabled: bool,
}

/// Opt-in `WebCLAP` / openDAW device-panel descriptor.
///
/// `uri` is the panel document path inside the packed web root (typically
/// `"/index.html"`). `width_at_176` is the preferred width at height 176.
pub struct WebDevicePanel {
    pub uri: &'static str,
    pub width_at_176: u32,
}

/// Opt-in `WebCLAP` Open UI (editor webview) descriptor.
///
/// `uri` is the editor document path inside the packed web root (typically
/// `"/editor.html"`). `width`/`height` are the design size in CSS pixels.
pub struct WebEditor {
    pub uri: &'static str,
    pub width: u32,
    pub height: u32,
}

/// What plugin authors implement for realtime DSP + optional GUI factory.
///
/// Format wrappers (CLAP/VST3/LV2) call these methods.
pub trait PluginLogic: 'static {
    type Params: Params + Default;

    /// Mutable per-instance DSP state. Owned by the shell, not `Self`.
    type DspState: Send + 'static;

    /// Static plugin metadata (CLAP id, vendor, …).
    fn info() -> PluginInfo;

    /// Supported bus layouts (first entry is the default).
    ///
    /// Override with [`BusLayout::mono`], [`BusLayout::stereo_and_mono`],
    /// `.with_sidechain` / `.with_aux` as needed. Process must tolerate every
    /// declared width (loop over buffer channels; do not hardcode 2).
    ///
    /// **LV2** uses only the first entry (no runtime layout switch).
    #[must_use]
    fn bus_layouts() -> Vec<BusLayout> {
        vec![BusLayout::stereo()]
    }

    /// Build initial DSP state.
    fn init(params: &Self::Params, sample_rate: f64) -> Self::DspState;

    /// Host (re)prepare — allocate / clear DSP for the new config.
    fn reset(state: &mut Self::DspState, params: &Self::Params, config: &AudioConfig);

    /// Audio thread process.
    ///
    /// **Automation timing differs by format:** CLAP applies `CHUNKED` params
    /// sample-accurately (block splits). VST3 applies the last point per block.
    /// LV2 updates from control ports once per `run`. Write DSP that tolerates
    /// both, or document format-specific behavior in the product.
    fn process(
        state: &mut Self::DspState,
        params: &Self::Params,
        buffer: &mut AudioBuffer<'_, f32>,
        context: &mut ProcessContext,
    ) -> ProcessStatus;

    /// Optional GUI. Default: no editor.
    fn editor(_params: Arc<Self::Params>) -> Option<Box<dyn Editor>> {
        None
    }

    /// Reporting delay in samples (PDC). Default `0` (zero-latency FX).
    ///
    /// Hosts read this via CLAP `clap.latency` / VST3 `getLatencySamples`.
    /// If the value changes after activation, format wrappers notify the host
    /// (restart / latency-changed) so delay compensation stays honest.
    #[must_use]
    fn latency(_state: &Self::DspState) -> u32 {
        0
    }

    /// Processing tail length in samples after input goes silent.
    ///
    /// Hosts read this via CLAP `clap.tail` / VST3 `getTailSamples`.
    /// Default `0` (no tail). Return a large value (e.g. `u32::MAX`) when
    /// the tail is effectively infinite / unknown.
    #[must_use]
    fn tail_length(_state: &Self::DspState) -> u32 {
        0
    }

    /// Bundled factory presets for CLAP host browsers (`preset-discovery`
    /// + `preset-load` PLUGIN location). Empty = no discovery factory.
    #[must_use]
    fn factory_presets() -> &'static [FactoryPreset] {
        &[]
    }

    /// Apply a bundled [`FactoryPreset`]. Values pairs go through
    /// [`Params::restore_values`]; blobs go through
    /// [`Self::load_state_with_context`] with [`StateContext::Preset`].
    fn apply_factory_preset(params: &Self::Params, preset: &FactoryPreset) -> bool {
        match preset.state {
            FactoryPresetState::Values(pairs) => {
                params.restore_values(pairs);
                params.snap_smoothers();
                true
            }
            FactoryPresetState::Blob(blob) => {
                Self::load_state_with_context(params, StateContext::Preset, blob)
            }
        }
    }

    /// Load a host-chosen preset file (CLAP `preset-load` FILE location).
    /// Default: read bytes then [`Self::load_state_with_context`] with
    /// [`StateContext::Preset`].
    ///
    /// On `wasm32` the default rejects filesystem paths — browsers have no
    /// host FS. Hosts should use factory presets or feed bytes through
    /// [`Self::load_state_with_context`] instead.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be read or is not a valid state blob.
    fn load_preset_from_file(params: &Self::Params, path: &std::path::Path) -> Result<(), String> {
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (params, path);
            return Err(
                "preset file load unavailable on wasm32 (no host filesystem); use factory presets or load_state_with_context"
                    .into(),
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            if Self::load_state_with_context(params, StateContext::Preset, &bytes) {
                Ok(())
            } else {
                Err("not a valid state blob".into())
            }
        }
    }

    /// Host tuning pool changed (`clap.tuning`). Audio thread, next block.
    /// **CLAP-oriented**; VST3/LV2 do not call this. Default: no-op.
    fn tuning_changed(_state: &mut Self::DspState, _params: &Self::Params) {}

    /// Custom note names (`CLAP_EXT_NOTE_NAME`). Non-empty activates the
    /// extension. **CLAP-oriented**; unused on VST3/LV2. Default: empty.
    #[must_use]
    fn note_names() -> &'static [NoteNameEntry] {
        &[]
    }

    /// Curated CLAP remote-controls pages. `None` keeps generated group pages;
    /// `Some` replaces them, including `Some(&[])` to expose no pages.
    #[must_use]
    fn remote_control_pages() -> Option<&'static [RemoteControlsPage]> {
        None
    }

    /// Hardware control mapping changed (`CLAP_EXT_PARAM_INDICATION`
    /// `set_mapping`). Main thread. **CLAP-oriented**. Default: no-op.
    fn on_param_mapping(_params: &Self::Params, _param_id: u32, _has_mapping: bool) {}

    /// Automation indication changed (`CLAP_EXT_PARAM_INDICATION`
    /// `set_automation`). Main thread. **CLAP-oriented**. Default: no-op.
    fn on_param_automation(_params: &Self::Params, _param_id: u32, _automation_state: u32) {}

    /// Opt into CLAP state-context callbacks. Default preserves `clap.state` only.
    #[must_use]
    fn state_context_supported() -> bool {
        false
    }

    /// Encode host state (CLAP / VST3 / LV2 project, or CLAP preset/duplicate).
    /// Defaults to the shared AURA blob. Custom codecs must call
    /// [`Params::snap_smoothers`] themselves after restore on load.
    fn save_state_with_context(params: &Self::Params, _context: StateContext) -> Vec<u8> {
        crate::encode_state(params)
    }

    /// Restore host state for any format wrapper / CLAP state context.
    /// Default: [`crate::decode_state`] (snaps smoothers). Overrides that touch
    /// params must snap smoothers themselves to avoid audible ramps.
    fn load_state_with_context(params: &Self::Params, _context: StateContext, blob: &[u8]) -> bool {
        crate::decode_state(params, blob)
    }

    /// Host started the processing stream. DSP exists; audio may begin.
    /// CLAP: `start_processing`. VST3: `IAudioProcessor::setProcessing(true)`.
    fn start_processing(_state: &mut Self::DspState, _params: &Self::Params) {}

    /// Host stopped the processing stream. Copy live registers into persist
    /// fields here. No further `process` until [`Self::start_processing`].
    /// CLAP: `stop_processing`. VST3: `IAudioProcessor::setProcessing(false)`.
    fn stop_processing(_state: &mut Self::DspState, _params: &Self::Params) {}

    /// Host is about to drop DSP. Runs before the wrapper clears `DspState`.
    /// CLAP: `deactivate`. VST3: `IComponent::setActive(false)`.
    fn deactivate(_state: &mut Self::DspState, _params: &Self::Params) {}

    /// Params were restored while DSP still exists (active or suspended).
    /// Inactive load has no DSP — this is not called.
    /// CLAP-only today; VST3 `setState` does not call this (main-thread race).
    fn apply_loaded_state(_state: &mut Self::DspState, _params: &Self::Params) {}

    /// Opt into CLAP parameter context-menu entries.
    #[must_use]
    fn context_menu_supported() -> bool {
        false
    }

    /// Menu entries for a parameter, or `None` for the global plugin menu.
    #[must_use]
    fn context_menu_entries(_param_id: Option<u32>) -> &'static [ContextMenuEntry] {
        &[]
    }

    /// Handle a previously advertised context-menu action on the main thread.
    fn on_context_menu_action(
        _params: &Self::Params,
        _param_id: Option<u32>,
        _action_id: u32,
    ) -> bool {
        false
    }

    /// Opt into a `WebCLAP` / openDAW device panel. Default: none (headless wasm).
    #[must_use]
    fn web_device_panel() -> Option<WebDevicePanel> {
        None
    }

    /// Opt into a `WebCLAP` Open UI editor page. Default: none.
    ///
    /// Independent of [`Self::editor`] (desktop Slint) and of
    /// [`Self::web_device_panel`] (176 px lane).
    #[must_use]
    fn web_editor() -> Option<WebEditor> {
        None
    }

    /// Handle a plugin-specific webview message on the main thread.
    /// Return a reply for the host to forward, or `None` for standard handling.
    /// Only read atomics or bounded UI telemetry here; never access DSP state.
    fn web_message(_params: &Self::Params, _bytes: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use aura_params::{ParamInfo, Params};

    use super::*;
    use crate::buffer::AudioBuffer;
    use crate::config::AudioConfig;
    use crate::info::PluginInfo;
    use crate::process::{ProcessContext, ProcessStatus};

    #[derive(Default)]
    struct EmptyParams;

    impl aura_params::__private::Sealed for EmptyParams {}

    impl Params for EmptyParams {
        fn param_infos(&self) -> Vec<ParamInfo> {
            Vec::new()
        }
        fn count(&self) -> usize {
            0
        }
        fn get_plain(&self, _id: u32) -> Option<f64> {
            None
        }
        fn get_normalized(&self, _id: u32) -> Option<f64> {
            None
        }
        fn set_plain(&self, _id: u32, _value: f64) {}
        fn set_normalized(&self, _id: u32, _value: f64) {}
        fn format_value(&self, _id: u32, _value: f64) -> Option<String> {
            None
        }
        fn parse_value(&self, _id: u32, _text: &str) -> Option<f64> {
            None
        }
        fn snap_smoothers(&self) {}
        fn set_sample_rate(&self, _sample_rate: f64) {}
        fn collect_values(&self) -> (Vec<u32>, Vec<f64>) {
            (Vec::new(), Vec::new())
        }
        fn restore_values(&self, _values: &[(u32, f64)]) {}
    }

    struct PanelPlugin;

    impl PluginLogic for PanelPlugin {
        type Params = EmptyParams;
        type DspState = ();

        fn info() -> PluginInfo {
            PluginInfo::new("Panel", "LX", "0.1.0", "panel")
        }

        fn init(_params: &Self::Params, _sample_rate: f64) -> Self::DspState {}

        fn reset(_state: &mut Self::DspState, _params: &Self::Params, _config: &AudioConfig) {}

        fn process(
            _state: &mut Self::DspState,
            _params: &Self::Params,
            _buffer: &mut AudioBuffer<'_, f32>,
            _context: &mut ProcessContext,
        ) -> ProcessStatus {
            ProcessStatus::Continue
        }

        fn web_device_panel() -> Option<WebDevicePanel> {
            Some(WebDevicePanel {
                uri: "/index.html",
                width_at_176: 70,
            })
        }
    }

    struct EditorPlugin;

    impl PluginLogic for EditorPlugin {
        type Params = EmptyParams;
        type DspState = ();

        fn info() -> PluginInfo {
            PluginInfo::new("Editor", "LX", "0.1.0", "editor")
        }

        fn init(_params: &Self::Params, _sample_rate: f64) -> Self::DspState {}

        fn reset(_state: &mut Self::DspState, _params: &Self::Params, _config: &AudioConfig) {}

        fn process(
            _state: &mut Self::DspState,
            _params: &Self::Params,
            _buffer: &mut AudioBuffer<'_, f32>,
            _context: &mut ProcessContext,
        ) -> ProcessStatus {
            ProcessStatus::Continue
        }

        fn web_editor() -> Option<WebEditor> {
            Some(WebEditor {
                uri: "/editor.html",
                width: 320,
                height: 220,
            })
        }
    }

    #[test]
    fn web_device_panel_opt_in_exposes_uri_and_width() {
        let panel = PanelPlugin::web_device_panel().expect("opt-in panel");
        assert_eq!(panel.uri, "/index.html");
        assert_eq!(panel.width_at_176, 70);
    }

    #[test]
    fn web_editor_default_is_none() {
        assert!(PanelPlugin::web_editor().is_none());
    }

    #[test]
    fn web_editor_opt_in_exposes_uri_and_size() {
        let editor = EditorPlugin::web_editor().expect("opt-in editor");
        assert_eq!(editor.uri, "/editor.html");
        assert_eq!(editor.width, 320);
        assert_eq!(editor.height, 220);
    }
}
