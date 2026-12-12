//! Shared scaffold engine for `cargo aura new` / `init` / `add`.
//!
//! Pure template emission: [`files`] returns `(relative path, contents)`
//! pairs; the commands own every filesystem decision (destination dir,
//! overwrite rules, cleanup on failure).

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

/// Plugin kind template (`--kind`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Stereo main I/O gain FX (default).
    Effect,
    /// Mono main I/O gain FX (`BusLayout::mono`).
    EffectMono,
    /// Stereo pass-through with level meters (no FFT — product keeps analysis DSP).
    Analyzer,
    /// Polyphonic synthesizer / instrument (stereo main bus default).
    Instrument,
    /// Note-in / note-out effect (sequencer, arpeggiator, transposer, …).
    NoteEffect,
}

impl Kind {
    pub const SUPPORTED: &'static str = "effect, effect-mono, analyzer, instrument, note-effect";

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "effect" => Ok(Self::Effect),
            "effect-mono" => Ok(Self::EffectMono),
            "analyzer" => Ok(Self::Analyzer),
            "instrument" => Ok(Self::Instrument),
            "note-effect" => Ok(Self::NoteEffect),
            other => Err(format!(
                "unknown kind '{other}' (supported: {})",
                Self::SUPPORTED
            )),
        }
    }

    /// `aura.toml` category string for the scaffolded plugin.
    pub fn category(self) -> &'static str {
        match self {
            Self::Effect | Self::EffectMono => "effect",
            Self::Analyzer => "analyzer",
            Self::Instrument => "instrument",
            Self::NoteEffect => "note-effect",
        }
    }

    /// Rust `PluginCategory::…` token for `PluginLogic::info`.
    fn plugin_category_rs(self) -> &'static str {
        match self {
            Self::Effect | Self::EffectMono => "PluginCategory::Effect",
            Self::Analyzer => "PluginCategory::Analyzer",
            Self::Instrument => "PluginCategory::Instrument",
            Self::NoteEffect => "PluginCategory::NoteEffect",
        }
    }

    /// Optional `bus_layouts()` body inserted into `PluginLogic`.
    fn bus_layouts_fn(self) -> &'static str {
        match self {
            Self::EffectMono => {
                r"
    fn bus_layouts() -> Vec<BusLayout> {
        vec![BusLayout::mono()]
    }
"
            }
            Self::Effect | Self::Analyzer | Self::Instrument | Self::NoteEffect => "",
        }
    }

    fn kind_doc(self) -> &'static str {
        match self {
            Self::Effect => "stereo effect",
            Self::EffectMono => "mono effect",
            Self::Analyzer => "analyzer (meter stub)",
            Self::Instrument => "instrument",
            Self::NoteEffect => "note effect (note-in / note-out stub)",
        }
    }
}

/// Everything the templates need.
pub struct ScaffoldSpec {
    /// Package name (kebab/snake), e.g. `smoke-gain`.
    pub name: String,
    /// Extra formats beyond the always-on CLAP (`vst3`, `lv2`).
    pub formats: Vec<String>,
    /// Path-dep root for AURA (forward slashes, no verbatim prefix).
    pub aura_root: String,
    pub kind: Kind,
    /// `cargo aura new --web`: smoke-shaped optional Slint + wasm link args.
    pub web: bool,
}

impl ScaffoldSpec {
    pub fn crate_name(&self) -> String {
        self.name.replace('-', "_")
    }

    /// Human display name: `smoke-gain` → `Smoke Gain`.
    pub fn display(&self) -> String {
        title_case(&self.name)
    }

    fn struct_name(&self) -> String {
        to_struct_name(&self.crate_name())
    }
}

/// All scaffold files as `(relative path, contents)`. Pure — no I/O.
///
/// Emission is long but linear — splitting it would only obscure it.
#[allow(clippy::too_many_lines)]
pub fn files(spec: &ScaffoldSpec) -> Vec<(String, String)> {
    let name = &spec.name;
    let display = spec.display();
    let struct_name = spec.struct_name();
    let params_name = format!("{struct_name}Params");

    // Format features beyond the always-on CLAP.
    // Package keys are lx-aura-*; Rust lib names stay aura / aura_editor / …
    // wgpu is the default renderer; `--backend gl` rebuilds with backend-gl
    // (`--no-default-features`) so both binaries can coexist.
    let mut feature_lines =
        String::from("default = [\"clap\", \"backend-wgpu\"]\nclap = [\"lx-aura/clap\"]\n");
    let mut human: Vec<&str> = vec!["CLAP"];
    let mut flags = String::from("--clap");
    for f in &spec.formats {
        let _ = writeln!(feature_lines, "{f} = [\"lx-aura/{f}\"]");
        human.push(match f.as_str() {
            "vst3" => "VST3",
            "lv2" => "LV2",
            other => other,
        });
        let _ = write!(flags, " --{f}");
    }
    if spec.web {
        feature_lines.push_str(
            "backend-wgpu = [\"dep:lx-aura-editor\", \"lx-aura-editor/backend-femtovg-wgpu\", \"dep:slint\"]\n",
        );
        feature_lines.push_str(
            "backend-gl = [\"dep:lx-aura-editor\", \"lx-aura-editor/backend-femtovg-gl\", \"lx-aura/backend-gl\", \"dep:slint\"]\n",
        );
    } else {
        feature_lines.push_str("backend-wgpu = [\"lx-aura-editor/backend-femtovg-wgpu\"]\n");
        feature_lines.push_str(
            "backend-gl = [\"lx-aura-editor/backend-femtovg-gl\", \"lx-aura/backend-gl\"]\n",
        );
    }
    let formats_doc = human.join(" + ");

    let (editor_dep, slint_dep) = if spec.web {
        (
            format!(
                r#"lx-aura-editor = {{ path = "{}/crates/aura-editor", default-features = false, optional = true }}"#,
                spec.aura_root
            ),
            r#"slint = { version = "=1.19.1", default-features = false, features = ["std", "raw-window-handle-06", "compat-1-2"], optional = true }"#
                .to_string(),
        )
    } else {
        (
            format!(
                r#"lx-aura-editor = {{ path = "{}/crates/aura-editor", default-features = false }}"#,
                spec.aura_root
            ),
            r#"slint = { version = "=1.17.1", default-features = false, features = ["std", "compat-1-2"] }"#
                .to_string(),
        )
    };

    let mut cargo_toml = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
license = "GPL-3.0-or-later"
description = "{display} — AURA plugin"
publish = false

# Standalone package (not a member of the AURA framework workspace).
[workspace]

[lib]
crate-type = ["cdylib", "lib"]

[features]
{feature_lines}
[dependencies]
lx-aura = {{ path = "{}/crates/aura" }}
{editor_dep}
{slint_dep}

[build-dependencies]
lx-aura-build = {{ path = "{}/crates/aura-build" }}
"#,
        spec.aura_root, spec.aura_root
    );

    if spec.kind == Kind::Instrument {
        let _ = write!(
            cargo_toml,
            r#"
[dev-dependencies]
lx-aura-test = {{ path = "{}/crates/aura-test" }}
"#,
            spec.aura_root
        );
    }

    let build_rs = if spec.web {
        r#"fn main() {
    aura_build::emit_webclap_link_args();
    if std::env::var_os("CARGO_FEATURE_BACKEND_WGPU").is_some()
        || std::env::var_os("CARGO_FEATURE_BACKEND_GL").is_some()
    {
        aura_build::compile("ui/main.slint").expect("slint compile");
    }
}
"#
        .to_string()
    } else {
        r#"fn main() {
    aura_build::compile("ui/main.slint").expect("slint compile");
}
"#
        .to_string()
    };

    let category = spec.kind.category();
    let aura_toml = format!(
        r#"[vendor]
name = "LX Audiolabs"
id = "lx"
url = "https://lx-audiolabs.dev"

[[plugin]]
name = "{display}"
bundle_id = "{name}"
crate = "{name}"
category = "{category}"

# Where `cargo aura install --clap|--vst3|--lv2` copies artifacts.
# `dir` is the base; format subdirs CLAP / VST3 / LV2 are appended.
# Env vars expand: %LOCALAPPDATA%, %COMMONPROGRAMFILES%, $HOME, …
# Per-format full path: clap = "C:\\Program Files\\Common Files\\CLAP"
# Env CLAPINS / VST3INS still override when set.
[install]
dir = "%LOCALAPPDATA%\\Programs\\Common"
"#
    );

    let gitignore = "/target\n*.clap\n*.vst3\n*.lv2\n.DS_Store\n".to_string();

    let main_slint = match spec.kind {
        Kind::Effect | Kind::EffectMono => effect_main_slint(&display),
        Kind::Analyzer => analyzer_main_slint(&display),
        Kind::Instrument => instrument_main_slint(&display),
        Kind::NoteEffect => note_effect_main_slint(&display),
    };

    let mut exports = format!("#[cfg(feature = \"clap\")]\naura::export!({struct_name});");
    for f in &spec.formats {
        let _ = write!(
            exports,
            "\n\n#[cfg(feature = \"{f}\")]\naura::export_{f}!({struct_name});"
        );
    }

    let lib_rs = match spec.kind {
        Kind::Effect | Kind::EffectMono => effect_lib_rs(
            &display,
            name,
            &struct_name,
            &params_name,
            &formats_doc,
            &flags,
            &exports,
            spec.kind,
            spec.web,
        ),
        Kind::Analyzer => analyzer_lib_rs(
            &display,
            name,
            &struct_name,
            &params_name,
            &formats_doc,
            &flags,
            &exports,
            spec.kind,
            spec.web,
        ),
        Kind::Instrument => instrument_lib_rs(
            &display,
            name,
            &struct_name,
            &params_name,
            &formats_doc,
            &flags,
            &exports,
            spec.kind,
            spec.web,
        ),
        Kind::NoteEffect => note_effect_lib_rs(
            &display,
            name,
            &struct_name,
            &params_name,
            &formats_doc,
            &flags,
            &exports,
            spec.web,
        ),
    };

    let mut files = vec![
        ("Cargo.toml".to_string(), cargo_toml),
        ("build.rs".to_string(), build_rs),
        ("aura.toml".to_string(), aura_toml),
        (".gitignore".to_string(), gitignore),
        (
            ".agents/skills/aura-author/SKILL.md".to_string(),
            include_str!("../skills/aura-author/SKILL.md").to_string(),
        ),
        ("ui/main.slint".to_string(), main_slint),
        ("src/lib.rs".to_string(), lib_rs),
    ];

    if spec.kind == Kind::Instrument {
        files.push((
            "src/editor.rs".to_string(),
            instrument_editor_rs(&display, &struct_name, &params_name, spec.web),
        ));
    }

    if spec.web {
        files.push((
            "web/index.html".to_string(),
            web_panel_html(&display, spec.kind),
        ));
    }

    files
}

fn slint_include_cfg(web: bool) -> &'static str {
    if web {
        "#[cfg(any(feature = \"backend-wgpu\", feature = \"backend-gl\"))]\n"
    } else {
        ""
    }
}

fn editor_fn_cfg(web: bool) -> &'static str {
    if web {
        "    #[cfg(any(feature = \"backend-wgpu\", feature = \"backend-gl\"))]\n    "
    } else {
        "    "
    }
}

fn arc_use(web: bool) -> &'static str {
    if web { "" } else { "use std::sync::Arc;\n\n" }
}

fn editor_params_ty(web: bool) -> &'static str {
    if web {
        "std::sync::Arc<Self::Params>"
    } else {
        "Arc<Self::Params>"
    }
}

/// openDAW mini-panel width at height 176. Analyzer needs 120 (Trim + Peak columns).
fn web_panel_width_at_176(kind: Kind) -> u32 {
    match kind {
        Kind::Analyzer => 120,
        _ => 70,
    }
}

fn web_device_panel_fn(web: bool, kind: Kind) -> String {
    if !web {
        return String::new();
    }
    let width = web_panel_width_at_176(kind);
    format!(
        r#"
    fn web_device_panel() -> Option<WebDevicePanel> {{
        Some(WebDevicePanel {{
            uri: "/index.html",
            width_at_176: {width},
        }})
    }}
"#
    )
}

fn bipolar_plain_param_js(key: &str, id: u32, label: &str, unit: &str) -> String {
    format!(
        r#"        {key}: {{
          id: {id},
          label: "{label}",
          kind: "plain",
          low: -24,
          high: 24,
          bipolar: true,
          default: 0,
          unit: " {unit}",
          format: (v) => `${{v >= 0 ? "+" : ""}}${{v.toFixed(1)}} {unit}`,
        }}"#
    )
}

fn analyzer_peak_param_js(key: &str, id: u32, label: &str) -> String {
    format!(
        r#"        {key}: {{
          id: {id},
          label: "{label}",
          kind: "plain",
          low: 0,
          high: 1,
          default: 0,
          format: (v) => v.toFixed(2),
        }}"#
    )
}

fn web_panel_html(display: &str, kind: Kind) -> String {
    let (params_js, layout_js) = match kind {
        Kind::Effect | Kind::EffectMono | Kind::Instrument => (
            bipolar_plain_param_js("gain", 1, "Gain", "dB"),
            r#"[{ large: "gain" }]"#,
        ),
        Kind::NoteEffect => (
            bipolar_plain_param_js("transpose", 1, "Transpose", "st"),
            r#"[{ large: "transpose" }]"#,
        ),
        Kind::Analyzer => (
            format!(
                "{},\n{},\n{}",
                bipolar_plain_param_js("trim", 1, "Trim", "dB"),
                analyzer_peak_param_js("peakL", 2, "Peak L"),
                analyzer_peak_param_js("peakR", 3, "Peak R"),
            ),
            r#"[{ large: "trim" }, { readouts: ["peakL", "peakR"] }]"#,
        ),
    };
    let width = web_panel_width_at_176(kind);
    format!(
        r#"<!DOCTYPE html>
<html lang="en" translate="no">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{display}</title>
  <link rel="stylesheet" href="./panel.css">
  <script src="./panel.js"></script>
</head>
<body>
  <div id="stage"></div>
  <script>
    AuraPanel.mount({{
      width: {width},
      params: {{
{params_js}
      }},
      layout: {layout_js},
    }});
  </script>
</body>
</html>
"#
    )
}

fn effect_main_slint(display: &str) -> String {
    format!(
        r#"// {display} — AURA + Slint (Material 3–aligned @aura tokens)
import {{ Knob, AuraTheme }} from "@aura";

// AURA standard fonts (bundled via aura-build): import registers them
// compile-time, default-font-family makes text identical across OSes.
import "NotoSans-Regular.ttf";
import "NotoSans-Bold.ttf";

export component AppWindow inherits Window {{
    preferred-width: 320px;
    preferred-height: 220px;
    background: AuraTheme.surface;
    default-font-family: "Noto Sans";

    in-out property <float> gain: 0.0;
    callback gain-changed(float);

    VerticalLayout {{
        padding: 16px;
        spacing: 12px;

        Rectangle {{
            background: AuraTheme.surface-container;
            border-radius: AuraTheme.radius-md;
            border-width: 1px;
            border-color: AuraTheme.outline-variant;
            vertical-stretch: 1;

            VerticalLayout {{
                padding: 16px;
                spacing: 12px;
                alignment: center;

                Text {{
                    text: "{display}";
                    color: AuraTheme.on-surface;
                    font-size: AuraTheme.font-title;
                    font-weight: 600;
                    horizontal-alignment: center;
                }}

                HorizontalLayout {{
                    alignment: center;
                    Knob {{
                        label: "Gain";
                        minimum: -24.0;
                        maximum: 24.0;
                        value <=> root.gain;
                        value-text: round(root.gain * 10) / 10 + " dB";
                        changed(v) => {{ root.gain-changed(v); }}
                    }}
                }}
            }}
        }}
    }}
}}
"#
    )
}

fn instrument_main_slint(display: &str) -> String {
    format!(
        r#"// {display} — AURA instrument (Material 3–aligned @aura tokens)
import {{ Knob, AuraTheme }} from "@aura";

import "NotoSans-Regular.ttf";
import "NotoSans-Bold.ttf";

export component AppWindow inherits Window {{
    preferred-width: 320px;
    preferred-height: 220px;
    background: AuraTheme.surface;
    default-font-family: "Noto Sans";

    in-out property <float> gain: 0.0;
    callback gain-changed(float);

    VerticalLayout {{
        padding: 16px;
        spacing: 12px;

        Rectangle {{
            background: AuraTheme.surface-container;
            border-radius: AuraTheme.radius-md;
            border-width: 1px;
            border-color: AuraTheme.outline-variant;
            vertical-stretch: 1;

            VerticalLayout {{
                padding: 16px;
                spacing: 12px;
                alignment: center;

                Text {{
                    text: "{display}";
                    color: AuraTheme.on-surface;
                    font-size: AuraTheme.font-title;
                    font-weight: 600;
                    horizontal-alignment: center;
                }}

                HorizontalLayout {{
                    alignment: center;
                    Knob {{
                        label: "Gain";
                        minimum: -24.0;
                        maximum: 24.0;
                        value <=> root.gain;
                        value-text: round(root.gain * 10) / 10 + " dB";
                        changed(v) => {{ root.gain-changed(v); }}
                    }}
                }}
            }}
        }}
    }}
}}
"#
    )
}

fn analyzer_main_slint(display: &str) -> String {
    format!(
        r#"// {display} — AURA analyzer stub (meters only; FFT stays product-side)
import {{ Knob, Meter, AuraTheme }} from "@aura";

import "NotoSans-Regular.ttf";
import "NotoSans-Bold.ttf";

export component AppWindow inherits Window {{
    preferred-width: 360px;
    preferred-height: 240px;
    background: AuraTheme.surface;
    default-font-family: "Noto Sans";

    in-out property <float> trim: 0.0;
    in-out property <float> level-left: 0.0;
    in-out property <float> level-right: 0.0;
    callback trim-changed(float);

    VerticalLayout {{
        padding: 16px;
        spacing: 12px;

        Rectangle {{
            background: AuraTheme.surface-container;
            border-radius: AuraTheme.radius-md;
            border-width: 1px;
            border-color: AuraTheme.outline-variant;
            vertical-stretch: 1;

            VerticalLayout {{
                padding: 16px;
                spacing: 12px;
                alignment: center;

                Text {{
                    text: "{display}";
                    color: AuraTheme.on-surface;
                    font-size: AuraTheme.font-title;
                    font-weight: 600;
                    horizontal-alignment: center;
                }}

                HorizontalLayout {{
                    spacing: 20px;
                    alignment: center;

                    Knob {{
                        label: "Trim";
                        minimum: -24.0;
                        maximum: 24.0;
                        value <=> root.trim;
                        value-text: round(root.trim * 10) / 10 + " dB";
                        changed(v) => {{ root.trim-changed(v); }}
                    }}

                    Meter {{
                        level-left: root.level-left;
                        level-right: root.level-right;
                        preferred-height: 120px;
                    }}
                }}
            }}
        }}
    }}
}}
"#
    )
}

#[allow(clippy::too_many_arguments)]
fn effect_lib_rs(
    display: &str,
    name: &str,
    struct_name: &str,
    params_name: &str,
    formats_doc: &str,
    flags: &str,
    exports: &str,
    kind: Kind,
    web: bool,
) -> String {
    let category = kind.plugin_category_rs();
    let bus = kind.bus_layouts_fn();
    let kind_doc = kind.kind_doc();
    let slint_cfg = slint_include_cfg(web);
    let editor_cfg = editor_fn_cfg(web);
    let arc_use = arc_use(web);
    let editor_params = editor_params_ty(web);
    let panel = web_device_panel_fn(web, kind);
    format!(
        r#"//! {display} — AURA {kind_doc} ({formats_doc} via `aura-*` wrappers).
//!
//! ```bash
//! cargo aura build {flags} --release
//! cargo aura install {flags} --release
//! ```

{arc_use}use aura::prelude::*;

{slint_cfg}slint::include_modules!();

// Generated by #[derive(Params)] — editor code never hardcodes raw IDs.
{slint_cfg}use {params_name}ParamId as P;

// ---------------------------------------------------------------------------
// Params
// ---------------------------------------------------------------------------

#[derive(Params)]
pub struct {params_name} {{
    // Every param pins an explicit `id = N` (wire-stable; never renumber).
    #[param(id = 1, name = "Gain", range = "linear(-24, 24)", default = 0.0, unit = "db")]
    pub gain: FloatParam,
}}

// ---------------------------------------------------------------------------
// Plugin
// ---------------------------------------------------------------------------

pub struct {struct_name};

pub struct DspState;

impl PluginLogic for {struct_name} {{
    type Params = {params_name};
    type DspState = DspState;

    fn info() -> PluginInfo {{
        let mut info = PluginInfo::new(
            "{display}",
            "LX Audiolabs",
            env!("CARGO_PKG_VERSION"),
            "{name}",
        );
        info.clap_id = "com.lx-audiolabs.{name}";
        info.category = {category};
        info
    }}
{bus}
    fn init(_params: &Self::Params, _sample_rate: f64) -> Self::DspState {{
        DspState
    }}

    fn reset(_state: &mut Self::DspState, _params: &Self::Params, _config: &AudioConfig) {{}}
{panel}
    fn process(
        _state: &mut Self::DspState,
        params: &Self::Params,
        buffer: &mut AudioBuffer<'_, f32>,
        _context: &mut ProcessContext,
    ) -> ProcessStatus {{
        let n = buffer.num_samples();
        #[allow(clippy::cast_possible_truncation)]
        let gain_db = params.gain.raw_target() as f32;
        let lin = 10.0f32.powf(gain_db / 20.0);

        // Channel-agnostic: works for mono and stereo layouts.
        let ch = buffer.num_outputs().min(buffer.num_inputs());
        for c in 0..ch {{
            // Copy input → output with gain (read first: in/out may alias).
            let input: Vec<f32> = buffer.input(c).to_vec();
            let out = buffer.output(c);
            for i in 0..n {{
                out[i] = input[i] * lin;
            }}
        }}
        // Extra outs: silence
        for c in ch..buffer.num_outputs() {{
            buffer.output(c).fill(0.0);
        }}
        ProcessStatus::Continue
    }}

{editor_cfg}fn editor(_params: {editor_params}) -> Option<Box<dyn Editor>> {{
        // Editor skeleton: AuraSlintEditor::new(size, build, sync). @aura widgets; not @material.
        Some(
            aura_editor::AuraSlintEditor::new(
                (320, 200),
                |ctx| {{
                    let ui = AppWindow::new().expect("slint component");
                    let params = ctx.params.clone();
                    ui.on_gain_changed(move |v| params.set_plain(P::Gain.id(), f64::from(v)));
                    ui
                }},
                |ui, ctx| {{
                    #[allow(clippy::cast_possible_truncation)]
                    let v = ctx.params.get_plain(P::Gain.id()).unwrap_or(0.0) as f32;
                    // Guard: don't fight an active drag with per-frame sync.
                    if (v - ui.get_gain()).abs() > 1.0e-4 {{
                        ui.set_gain(v);
                    }}
                }},
            )
            .into_editor(),
        )
    }}
}}

{exports}
"#
    )
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn instrument_lib_rs(
    display: &str,
    name: &str,
    struct_name: &str,
    params_name: &str,
    formats_doc: &str,
    flags: &str,
    exports: &str,
    kind: Kind,
    web: bool,
) -> String {
    let category = kind.plugin_category_rs();
    let kind_doc = kind.kind_doc();
    let slint_cfg = slint_include_cfg(web);
    let editor_cfg = editor_fn_cfg(web);
    let arc_use = arc_use(web);
    let editor_params = editor_params_ty(web);
    let panel = web_device_panel_fn(web, kind);
    format!(
        r#"//! {display} — AURA {kind_doc} ({formats_doc} via `aura-*` wrappers).
//!
//! ```bash
//! cargo aura build {flags} --release
//! cargo aura install {flags} --release
//! ```

{arc_use}use aura::dsp::envelope::Adsr;
use aura::dsp::oscillator::{{Oscillator, Waveform}};
use aura::midi::midi_note_to_freq;
use aura::prelude::*;

{slint_cfg}mod editor;

use {params_name}ParamId as P;

const MAX_VOICES: usize = 16;

// ---------------------------------------------------------------------------
// Params
// ---------------------------------------------------------------------------

#[derive(Params)]
pub struct {params_name} {{
    #[param(
        id = 1,
        name = "Gain",
        range = "linear(-24, 24)",
        default = 0.0,
        unit = "db",
        flags = "automatable | modulatable | modulatable_per_note"
    )]
    pub gain: FloatParam,
}}

// ---------------------------------------------------------------------------
// Plugin
// ---------------------------------------------------------------------------

pub struct {struct_name};

struct Voice {{
    osc: Oscillator,
    env: Adsr,
    gain_mod: f64,
}}

pub struct DspState {{
    table: NoteVoiceTable,
    voices: Vec<Voice>,
    sr: f32,
}}

fn make_voice(sr: f32) -> Voice {{
    Voice {{
        osc: Oscillator::new(Waveform::Sine, 440.0, sr)
            .unwrap_or_else(|_| Oscillator::new(Waveform::Sine, 440.0, 44_100.0).unwrap()),
        env: Adsr::with_sample_rate(0.01, 0.1, 0.7, 0.2, sr)
            .unwrap_or_else(|_| Adsr::new(0.01, 0.1, 0.7, 0.2).unwrap()),
        gain_mod: 0.0,
    }}
}}

impl PluginLogic for {struct_name} {{
    type Params = {params_name};
    type DspState = DspState;

    fn info() -> PluginInfo {{
        let mut info = PluginInfo::new(
            "{display}",
            "LX Audiolabs",
            env!("CARGO_PKG_VERSION"),
            "{name}",
        );
        info.clap_id = "com.lx-audiolabs.{name}";
        info.category = {category};
        info.accepts_midi_in = true;
        info.midi_input_dialect = aura::MidiDialect::Clap;
        info.voice_count = 8;
        info.voice_capacity = 16;
        info
    }}

    fn bus_layouts() -> Vec<BusLayout> {{
        vec![BusLayout::output_only(ChannelConfig::Stereo)]
    }}

    fn init(_params: &Self::Params, sample_rate: f64) -> Self::DspState {{
        #[allow(clippy::cast_possible_truncation)]
        let sr = sample_rate as f32;
        DspState {{
            table: NoteVoiceTable::new(MAX_VOICES),
            voices: (0..MAX_VOICES).map(|_| make_voice(sr)).collect(),
            sr,
        }}
    }}

    fn reset(state: &mut Self::DspState, _params: &Self::Params, config: &AudioConfig) {{
        #[allow(clippy::cast_possible_truncation)]
        let sr = config.sample_rate as f32;
        state.sr = sr;
        for v in &mut state.voices {{
            *v = make_voice(sr);
        }}
        release_all(state, 0);
    }}
{panel}
    fn process(
        state: &mut Self::DspState,
        params: &Self::Params,
        buffer: &mut AudioBuffer<'_, f32>,
        context: &mut ProcessContext,
    ) -> ProcessStatus {{
        ingest(state, &context.notes);
        if context.notes.is_empty() {{
            let mut inbound = NoteBuffer::new();
            inbound.reserve(64);
            midi_to_notes(&context.midi, &mut inbound);
            ingest(state, &inbound);
        }}

        let n = buffer.num_samples();
        let outs = buffer.num_outputs();
        for c in 0..outs {{
            buffer.output(c).fill(0.0);
        }}

        let knob = params.gain.raw_target();
        for i in 0..MAX_VOICES {{
            let tv = state.table.voices()[i];
            let v = &mut state.voices[i];
            if !tv.is_occupied() && !v.env.is_active() {{
                continue;
            }}
            if tv.is_occupied() {{
                let key = u8::try_from(tv.key.clamp(0, 127)).unwrap_or(69);
                let hz = midi_note_to_freq(key) * 2.0f32.powf(tv.tuning / 12.0);
                let _ = v.osc.set_frequency(hz);
            }}
            let gain_plain = knob;
            #[allow(clippy::cast_possible_truncation)]
            let gain_db = (gain_plain + v.gain_mod) as f32;
            let vel = if tv.is_occupied() {{ tv.velocity }} else {{ 1.0 }};
            let volume = if tv.is_occupied() {{ tv.volume }} else {{ 1.0 }};
            let pressure = if tv.is_occupied() {{ tv.pressure }} else {{ 1.0 }};
            let lin = 10.0f32.powf(gain_db / 20.0)
                * vel.clamp(0.0, 1.0)
                * volume.clamp(0.0, 4.0)
                * pressure.clamp(0.0, 1.0);

            for s in 0..n {{
                let sample = v.osc.next_sample() * v.env.next_value() * lin;
                if outs >= 2 {{
                    buffer.output(0)[s] += sample * 0.5;
                    buffer.output(1)[s] += sample * 0.5;
                }} else {{
                    buffer.output(0)[s] += sample;
                }}
            }}
        }}

        #[allow(clippy::cast_possible_truncation)]
        let end_at = n.saturating_sub(1) as u32;
        for (i, voice) in state.voices.iter().enumerate() {{
            if !voice.env.is_active() {{
                state.table.mark_silent(i, end_at);
            }}
        }}
        state.table.flush_ends(&mut context.notes_out);
        ProcessStatus::Continue
    }}

{editor_cfg}fn editor(params: {editor_params}) -> Option<Box<dyn Editor>> {{
        editor::create_editor(params)
    }}
}}

fn release_all(state: &mut DspState, sample_offset: u32) {{
    for v in &mut state.voices {{
        v.env.gate_off();
    }}
    state.table.mark_all_silent(sample_offset);
}}

fn midi_to_notes(midi: &MidiBuffer, dest: &mut NoteBuffer) {{
    for ev in midi.iter() {{
        let msg = ev.message;
        if let Some(note) = msg.note_number() {{
            let key = i16::from(note);
            let note_id = i32::from(note);
            if msg.is_note_on() {{
                dest.push(NoteEvent::on(
                    ev.sample_offset,
                    note_id,
                    key,
                    f64::from(msg.data2) / 127.0,
                ));
            }} else if msg.is_note_off() {{
                dest.push(NoteEvent::off(ev.sample_offset, note_id, key, 0.0));
            }}
        }}
    }}
}}

fn ingest(state: &mut DspState, notes: &NoteBuffer) {{
    for ev in notes.iter() {{
        if matches!(ev.kind, NoteEventKind::Off {{ .. }} | NoteEventKind::Choke) {{
            release_matching(state, ev);
        }}
    }}
    state.table.apply(notes);
    for ev in notes.iter() {{
        if let NoteEventKind::On {{ velocity: _ }} = ev.kind {{
            if let Some(i) = find_slot(&state.table, ev) {{
                let tv = state.table.voices()[i];
                start_voice(&mut state.voices[i], tv.key, tv.tuning, state.sr);
            }}
        }}
    }}
    for ev in notes.iter() {{
        match ev.kind {{
            NoteEventKind::ParamMod {{ param_id, amount }} => {{
                if param_id == P::Gain.id() {{
                    for (i, tv) in state.table.voices().iter().enumerate() {{
                        if tv.is_occupied() && ev.matches_voice(tv.note_id, tv.key) {{
                            state.voices[i].gain_mod = amount;
                        }}
                    }}
                }}
            }}
            NoteEventKind::ParamValue {{ param_id, plain: _ }} => {{
                let _ = param_id;
            }}
            NoteEventKind::Expression {{ id, value }} => {{
                let _ = (id, value);
            }}
            _ => {{}}
        }}
    }}
}}

fn find_slot(table: &NoteVoiceTable, ev: NoteEvent) -> Option<usize> {{
    table
        .voices()
        .iter()
        .position(|v| v.is_occupied() && ev.matches_voice(v.note_id, v.key))
}}

fn release_matching(state: &mut DspState, ev: NoteEvent) {{
    for i in 0..MAX_VOICES {{
        let tv = state.table.voices()[i];
        if tv.is_occupied() && ev.matches_voice(tv.note_id, tv.key) {{
            state.voices[i].env.gate_off();
        }}
    }}
}}

fn start_voice(v: &mut Voice, key: i16, tuning_semis: f32, sr: f32) {{
    let key = u8::try_from(key.clamp(0, 127)).unwrap_or(69);
    let hz = midi_note_to_freq(key) * 2.0f32.powf(tuning_semis / 12.0);
    let _ = v.osc.set_frequency(hz);
    v.env = Adsr::with_sample_rate(0.01, 0.1, 0.7, 0.2, sr)
        .unwrap_or_else(|_| Adsr::new(0.01, 0.1, 0.7, 0.2).unwrap());
    v.env.gate_on();
    v.gain_mod = 0.0;
}}

{exports}
"#
    )
}

fn instrument_editor_rs(display: &str, struct_name: &str, params_name: &str, web: bool) -> String {
    let _ = struct_name;
    let slint_cfg = slint_include_cfg(web);
    format!(
        r#"//! {display} editor.

use std::sync::Arc;

use aura::prelude::*;
use aura_editor::AuraSlintEditor;

use crate::{{{params_name} as Params, {params_name}ParamId as P}};

{slint_cfg}slint::include_modules!();

pub fn create_editor(_params: Arc<Params>) -> Option<Box<dyn Editor>> {{
    // Editor skeleton: AuraSlintEditor::new(size, build, sync). @aura widgets; not @material.
    Some(
        AuraSlintEditor::new(
            (320, 200),
            |ctx| {{
                let ui = AppWindow::new().expect("slint component");
                let params = ctx.params.clone();
                ui.on_gain_changed(move |v| params.set_plain(P::Gain.id(), f64::from(v)));
                ui
            }},
            |ui, ctx| {{
                #[allow(clippy::cast_possible_truncation)]
                let v = ctx.params.get_plain(P::Gain.id()).unwrap_or(0.0) as f32;
                if (v - ui.get_gain()).abs() > 1.0e-4 {{
                    ui.set_gain(v);
                }}
            }},
        )
        .into_editor(),
    )
}}
"#
    )
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn analyzer_lib_rs(
    display: &str,
    name: &str,
    struct_name: &str,
    params_name: &str,
    formats_doc: &str,
    flags: &str,
    exports: &str,
    kind: Kind,
    web: bool,
) -> String {
    let category = kind.plugin_category_rs();
    let kind_doc = kind.kind_doc();
    let slint_cfg = slint_include_cfg(web);
    let editor_cfg = editor_fn_cfg(web);
    let arc_use = arc_use(web);
    let editor_params = editor_params_ty(web);
    let panel = web_device_panel_fn(web, kind);
    format!(
        r#"//! {display} — AURA {kind_doc} ({formats_doc} via `aura-*` wrappers).
//!
//! Peak meters only. FFT / spectrum DSP stays in product crates (`lx-analysis`).
//!
//! ```bash
//! cargo aura build {flags} --release
//! cargo aura install {flags} --release
//! ```

{arc_use}use aura::prelude::*;

{slint_cfg}slint::include_modules!();

use {params_name}ParamId as P;

// ---------------------------------------------------------------------------
// Params
// ---------------------------------------------------------------------------

#[derive(Params)]
pub struct {params_name} {{
    #[param(id = 1, name = "Trim", range = "linear(-24, 24)", default = 0.0, unit = "db")]
    pub trim: FloatParam,
    // Peak levels written from process; host-readonly display params.
    #[param(id = 2, name = "Peak L", range = "linear(0, 1)", default = 0.0, flags = "readonly")]
    pub peak_l: FloatParam,
    #[param(id = 3, name = "Peak R", range = "linear(0, 1)", default = 0.0, flags = "readonly")]
    pub peak_r: FloatParam,
}}

// ---------------------------------------------------------------------------
// Plugin
// ---------------------------------------------------------------------------

pub struct {struct_name};

pub struct DspState;

impl PluginLogic for {struct_name} {{
    type Params = {params_name};
    type DspState = DspState;

    fn info() -> PluginInfo {{
        let mut info = PluginInfo::new(
            "{display}",
            "LX Audiolabs",
            env!("CARGO_PKG_VERSION"),
            "{name}",
        );
        info.clap_id = "com.lx-audiolabs.{name}";
        info.category = {category};
        info
    }}

    fn init(_params: &Self::Params, _sample_rate: f64) -> Self::DspState {{
        DspState
    }}

    fn reset(_state: &mut Self::DspState, _params: &Self::Params, _config: &AudioConfig) {{}}
{panel}
    fn process(
        _state: &mut Self::DspState,
        params: &Self::Params,
        buffer: &mut AudioBuffer<'_, f32>,
        _context: &mut ProcessContext,
    ) -> ProcessStatus {{
        let n = buffer.num_samples();
        #[allow(clippy::cast_possible_truncation)]
        let trim_db = params.trim.raw_target() as f32;
        let lin = 10.0f32.powf(trim_db / 20.0);

        let ch = buffer.num_outputs().min(buffer.num_inputs());
        let mut peak = [0.0f32; 2];
        for c in 0..ch {{
            let input: Vec<f32> = buffer.input(c).to_vec();
            let out = buffer.output(c);
            let mut ch_peak = 0.0f32;
            for i in 0..n {{
                let s = input[i] * lin;
                out[i] = s;
                ch_peak = ch_peak.max(s.abs());
            }}
            if c < 2 {{
                peak[c] = ch_peak;
            }}
        }}
        for c in ch..buffer.num_outputs() {{
            buffer.output(c).fill(0.0);
        }}
        // Mono: mirror peak to both meters.
        if ch == 1 {{
            peak[1] = peak[0];
        }}
        params.set_plain(P::PeakL.id(), f64::from(peak[0].clamp(0.0, 1.0)));
        params.set_plain(P::PeakR.id(), f64::from(peak[1].clamp(0.0, 1.0)));
        ProcessStatus::Continue
    }}

{editor_cfg}fn editor(_params: {editor_params}) -> Option<Box<dyn Editor>> {{
        // Editor skeleton: AuraSlintEditor::new(size, build, sync). @aura widgets; not @material.
        Some(
            aura_editor::AuraSlintEditor::new(
                (360, 220),
                |ctx| {{
                    let ui = AppWindow::new().expect("slint component");
                    let params = ctx.params.clone();
                    ui.on_trim_changed(move |v| params.set_plain(P::Trim.id(), f64::from(v)));
                    ui
                }},
                |ui, ctx| {{
                    #[allow(clippy::cast_possible_truncation)]
                    let trim = ctx.params.get_plain(P::Trim.id()).unwrap_or(0.0) as f32;
                    if (trim - ui.get_trim()).abs() > 1.0e-4 {{
                        ui.set_trim(trim);
                    }}
                    #[allow(clippy::cast_possible_truncation)]
                    let pl = ctx.params.get_plain(P::PeakL.id()).unwrap_or(0.0) as f32;
                    #[allow(clippy::cast_possible_truncation)]
                    let pr = ctx.params.get_plain(P::PeakR.id()).unwrap_or(0.0) as f32;
                    ui.set_level_left(pl);
                    ui.set_level_right(pr);
                }},
            )
            .into_editor(),
        )
    }}
}}

{exports}
"#
    )
}

fn note_effect_main_slint(display: &str) -> String {
    format!(
        r#"// {display} — AURA + Slint (Material 3–aligned @aura tokens)
import {{ Knob, AuraTheme }} from "@aura";

import "NotoSans-Regular.ttf";
import "NotoSans-Bold.ttf";

export component AppWindow inherits Window {{
    preferred-width: 320px;
    preferred-height: 200px;
    background: AuraTheme.surface;
    default-font-family: "Noto Sans";

    in-out property <float> transpose: 0.0;
    callback transpose-changed(float);

    VerticalLayout {{
        padding: 16px;
        spacing: 12px;

        Rectangle {{
            background: AuraTheme.surface-container;
            border-radius: AuraTheme.radius-md;
            border-width: 1px;
            border-color: AuraTheme.outline-variant;
            vertical-stretch: 1;

            VerticalLayout {{
                padding: 16px;
                spacing: 12px;
                alignment: center;

                Text {{
                    text: "{display}";
                    color: AuraTheme.on-surface;
                    font-size: AuraTheme.font-title;
                    font-weight: 600;
                    horizontal-alignment: center;
                }}

                HorizontalLayout {{
                    alignment: center;
                    spacing: 24px;

                    VerticalLayout {{
                        alignment: center;
                        spacing: 6px;
                        Knob {{
                            value: root.transpose;
                            minimum: -24.0;
                            maximum: 24.0;
                            changed(v) {{ root.transpose-changed(v); }}
                        }}
                        Text {{
                            text: "Transpose";
                            color: AuraTheme.on-surface-variant;
                            font-size: AuraTheme.font-label;
                            horizontal-alignment: center;
                        }}
                    }}
                }}
            }}
        }}
    }}
}}
"#
    )
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn note_effect_lib_rs(
    display: &str,
    name: &str,
    struct_name: &str,
    params_name: &str,
    formats_doc: &str,
    flags: &str,
    exports: &str,
    web: bool,
) -> String {
    let slint_cfg = slint_include_cfg(web);
    let editor_cfg = editor_fn_cfg(web);
    let arc_use = arc_use(web);
    let editor_params = editor_params_ty(web);
    let panel = web_device_panel_fn(web, Kind::NoteEffect);
    format!(
        r#"//! {display} — AURA note effect ({formats_doc} via `aura-*` wrappers).
//!
//! Note-in / note-out stub: passes notes through both CLAP-native and MIDI-1
//! dialects. Extend process() with sequencer / arpeggiator / transpose logic.
//!
//! ```bash
//! cargo aura build {flags} --release
//! cargo aura install {flags} --release
//! ```

{arc_use}use aura::prelude::*;

{slint_cfg}slint::include_modules!();

{slint_cfg}use {params_name}ParamId as P;

// ---------------------------------------------------------------------------
// Params
// ---------------------------------------------------------------------------

#[derive(Params)]
pub struct {params_name} {{
    #[param(id = 1, name = "Transpose", range = "linear(-24, 24)", default = 0.0, unit = "st")]
    pub transpose: FloatParam,
}}

// ---------------------------------------------------------------------------
// Plugin
// ---------------------------------------------------------------------------

pub struct {struct_name};

pub struct DspState;

impl PluginLogic for {struct_name} {{
    type Params = {params_name};
    type DspState = DspState;

    fn info() -> PluginInfo {{
        let mut info = PluginInfo::new(
            "{display}",
            "LX Audiolabs",
            env!("CARGO_PKG_VERSION"),
            "{name}",
        );
        info.clap_id = "com.lx-audiolabs.{name}";
        info.category = PluginCategory::NoteEffect;
        info.accepts_midi_in = true;
        info.emits_midi = true;
        // Bitwig Note FX forwards MIDI dialect more reliably than CLAP notes.
        info.midi_input_dialect = MidiDialect::Midi1;
        info.midi_output_dialect = MidiDialect::Midi1;
        info
    }}

    fn init(_params: &Self::Params, _sample_rate: f64) -> Self::DspState {{
        DspState
    }}

    fn reset(_state: &mut Self::DspState, _params: &Self::Params, _config: &AudioConfig) {{}}
{panel}
    fn process(
        _state: &mut Self::DspState,
        params: &Self::Params,
        buffer: &mut AudioBuffer<'_, f32>,
        context: &mut ProcessContext,
    ) -> ProcessStatus {{
        // Audio pass-through (note effects typically have no audio processing).
        let n = buffer.num_samples();
        let ch = buffer.num_outputs().min(buffer.num_inputs());
        for c in 0..ch {{
            for i in 0..n {{
                buffer.output(c)[i] = buffer.input(c)[i];
            }}
        }}
        for c in ch..buffer.num_outputs() {{
            buffer.output(c).fill(0.0);
        }}

        #[allow(clippy::cast_possible_truncation)]
        let transpose = params.transpose.raw_target() as i32;

        // Dual-dialect: prefer CLAP notes when present; fall back to MIDI-1.
        // Emitting both dialects can cause duplicate events in some hosts.
        if context.notes.is_empty() {{
            for ev in context.midi.iter() {{
                let msg = ev.message;
                let out_msg = if msg.is_note_on() || msg.is_note_off() {{
                    let note = msg.note_number().map_or(msg.data1, |note| {{
                        u8::try_from((i32::from(note) + transpose).clamp(0, 127)).unwrap_or(0)
                    }});
                    MidiMessage::raw(msg.status_byte(), note, msg.data2)
                }} else {{
                    msg
                }};
                context.midi_out.push(ev.sample_offset, out_msg);
            }}
        }} else {{
            for ev in context.notes.iter() {{
                let mut out = ev;
                if out.key >= 0 {{
                    out.key =
                        i16::try_from((i32::from(out.key) + transpose).clamp(0, 127)).unwrap_or(0);
                }}
                context.notes_out.push(out);
            }}
        }}

        ProcessStatus::Continue
    }}

{editor_cfg}fn editor(_params: {editor_params}) -> Option<Box<dyn Editor>> {{
        // Editor skeleton: AuraSlintEditor::new(size, build, sync). @aura widgets; not @material.
        Some(
            aura_editor::AuraSlintEditor::new(
                (320, 200),
                |ctx| {{
                    let ui = AppWindow::new().expect("slint component");
                    let params = ctx.params.clone();
                    ui.on_transpose_changed(move |v| params.set_plain(P::Transpose.id(), f64::from(v)));
                    ui
                }},
                |ui, ctx| {{
                    #[allow(clippy::cast_possible_truncation)]
                    let t = ctx.params.get_plain(P::Transpose.id()).unwrap_or(0.0) as f32;
                    if (t - ui.get_transpose()).abs() > 1.0e-4 {{
                        ui.set_transpose(t);
                    }}
                }},
            )
            .into_editor(),
        )
    }}
}}

{exports}
"#
    )
}

/// Scaffold paths for `cargo aura add` (crate only — no root `aura.toml`).
///
/// Drops the empty `[workspace]` table from `files()`: `add` registers the crate
/// as a workspace member of the catalog root. Nested workspace roots make Cargo
/// refuse the whole tree (`multiple workspace roots`).
pub fn plugin_crate_files(spec: &ScaffoldSpec) -> Vec<(String, String)> {
    files(spec)
        .into_iter()
        .filter(|(p, _)| p != "aura.toml")
        .map(|(p, c)| {
            if p == "Cargo.toml" {
                (p, strip_standalone_workspace(&c))
            } else {
                (p, c)
            }
        })
        .collect()
}

fn strip_standalone_workspace(cargo: &str) -> String {
    const COMMENT: &str = "# Standalone package (not a member of the AURA framework workspace).";
    let mut out = String::new();
    let mut prev_blank = false;
    for line in cargo.lines() {
        let t = line.trim();
        if t == "[workspace]" || t == COMMENT {
            continue;
        }
        if t.is_empty() {
            if prev_blank {
                continue;
            }
            prev_blank = true;
        } else {
            prev_blank = false;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------------------
// add-ui: shared Slint UI crate scaffold
// ---------------------------------------------------------------------------

/// Scaffold files for `cargo aura add-ui <name>` — a shared Slint component
/// library under `crates/<name>/`.
///
/// Emits a minimal theme + barrel; product widgets (knobs, meters, …) are
/// added by the author.
pub fn ui_crate_files(name: &str, aura_root: &str) -> Vec<(String, String)> {
    let display = title_case(name);

    let cargo_toml = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
license = "GPL-3.0-or-later"
description = "{display} — shared Slint UI components"
publish = false

[dependencies]
slint = {{ version = "=1.17.1", default-features = false, features = ["std", "compat-1-2"] }}

[build-dependencies]
lx-aura-build = {{ path = "{aura_root}/crates/aura-build" }}
"#
    );

    let build_rs = format!(
        r#"fn main() {{
    aura_build::compile("ui/{name}.slint").expect("slint compile");
}}
"#
    );

    let lib_rs = format!(
        r#"//! {display} — shared Slint UI components.
//!
//! Plugin crates import the `.slint` files directly:
//! ```text
//! import {{ {struct_name} }} from "../../../crates/{name}/ui/{name}.slint";
//! ```
//!
//! This crate compiles the barrel root so the module graph stays buildable
//! in isolation and can host future Rust helpers.

slint::include_modules!();
"#,
        struct_name = to_struct_name(&name.replace('-', "_"))
    );

    let barrel_slint = format!(
        r#"// {display} — shared Slint component barrel.
//
// Import from a plugin (path relative to plugin ui/main.slint):
//   import {{ {struct_name} }} from "../../../crates/{name}/ui/{name}.slint";
//
// Add your shared components below and re-export them here.

import "NotoSans-Regular.ttf";
import "NotoSans-Bold.ttf";

import {{ {struct_name} }} from "{name}-theme.slint";

export {{ {struct_name} }}
"#,
        struct_name = to_struct_name(&name.replace('-', "_"))
    );

    let theme_slint = format!(
        r"// {display} — design tokens and theme.
//
// Override these values to match your brand. Plugin UIs reference them via
// `{struct_name}.surface`, `{struct_name}.radius-md`, etc.

export struct {struct_name} {{
    // ---- Palette ----
    out property <color> surface: #1E1E2E;
    out property <color> surface-container: #282840;
    out property <color> on-surface: #E0E0F0;
    out property <color> primary: #7C8AFF;
    out property <color> on-primary: #FFFFFF;
    out property <color> outline-variant: #3A3A50;

    // ---- Radius ----
    out property <length> radius-sm: 4px;
    out property <length> radius-md: 8px;

    // ---- Typography ----
    out property <length> font-title: 14px;
    out property <length> font-body: 12px;

    // ---- Spacing ----
    out property <length> spacing-xs: 4px;
    out property <length> spacing-sm: 8px;
    out property <length> spacing-md: 12px;
    out property <length> spacing-lg: 16px;
}}
",
        struct_name = to_struct_name(&name.replace('-', "_"))
    );

    vec![
        ("Cargo.toml".to_string(), cargo_toml),
        ("build.rs".to_string(), build_rs),
        ("src/lib.rs".to_string(), lib_rs),
        (format!("ui/{name}.slint"), barrel_slint),
        (format!("ui/{name}-theme.slint"), theme_slint),
    ]
}

/// `[[plugin]]` table to append to a workspace `aura.toml`.
pub fn plugin_table_block(display: &str, name: &str, category: &str, crate_path: &str) -> String {
    format!(
        r#"
[[plugin]]
name = "{display}"
bundle_id = "{name}"
crate = "{crate_path}"
category = "{category}"
"#
    )
}

/// Whether `aura.toml` text already lists `bundle_id = "…"`.
pub fn aura_toml_has_bundle(text: &str, bundle_id: &str) -> bool {
    let needle = format!("bundle_id = \"{bundle_id}\"");
    text.lines().any(|l| l.trim() == needle)
}

/// Insert `path` into `[workspace] members` of a root `Cargo.toml`.
///
/// Line-scan only (no toml crate). Preserves original line endings.
/// Creates `[workspace]` / `members` when missing. Idempotent if `path` is listed.
pub fn insert_workspace_member(text: &str, path: &str) -> Result<String, String> {
    if path.is_empty() {
        return Err("empty workspace member path".into());
    }
    let quoted = format!("\"{path}\"");
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let newline_at_end = text.ends_with('\n');
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();

    let Some(ws_idx) = lines.iter().position(|l| l.trim() == "[workspace]") else {
        let mut out = format!("[workspace]{nl}members = [{nl}    {quoted},{nl}]{nl}");
        if !text.is_empty() {
            out.push_str(nl);
            out.push_str(text);
            if !newline_at_end && out.ends_with('\n') {
                out.pop();
                if out.ends_with('\r') {
                    out.pop();
                }
            }
        }
        return Ok(out);
    };

    let table_end = lines[ws_idx + 1..]
        .iter()
        .position(|l| {
            let t = l.trim();
            t.starts_with('[')
        })
        .map_or(lines.len(), |p| ws_idx + 1 + p);

    let members_idx = lines[ws_idx + 1..table_end].iter().position(|l| {
        toml_code(l)
            .trim()
            .strip_prefix("members")
            .is_some_and(|rest| rest.trim_start().starts_with('='))
    });

    let Some(members_idx) = members_idx.map(|p| ws_idx + 1 + p) else {
        lines.insert(ws_idx + 1, "members = [".to_string());
        lines.insert(ws_idx + 2, format!("    {quoted},"));
        lines.insert(ws_idx + 3, "]".to_string());
        return Ok(join_toml_lines(&lines, nl, newline_at_end));
    };

    if members_array_contains(&lines, members_idx, table_end, path) {
        return Ok(text.to_string());
    }

    let trimmed = toml_code(&lines[members_idx]).trim().to_string();
    if trimmed.contains(']') {
        lines[members_idx] = insert_into_single_line_array(&lines[members_idx], &quoted)?;
        return Ok(join_toml_lines(&lines, nl, newline_at_end));
    }

    let close_idx = lines[members_idx + 1..table_end]
        .iter()
        .position(|l| {
            let t = toml_code(l).trim();
            t == "]" || t.starts_with(']')
        })
        .map(|p| members_idx + 1 + p)
        .ok_or_else(|| "Cargo.toml: [workspace] members array has no closing ]".to_string())?;

    let indent = lines[members_idx + 1..close_idx]
        .iter()
        .rev()
        .find(|l| l.contains('"'))
        .map_or_else(|| "    ".to_string(), |l| leading_ws(l));

    if let Some(prev) = (members_idx + 1..close_idx)
        .rev()
        .find(|&i| lines[i].contains('"'))
    {
        let code = toml_code(&lines[prev]).trim_end();
        if !code.ends_with(',') {
            lines[prev] = add_trailing_comma(&lines[prev]);
        }
    }

    lines.insert(close_idx, format!("{indent}{quoted},"));
    Ok(join_toml_lines(&lines, nl, newline_at_end))
}

fn toml_code(line: &str) -> &str {
    line.split('#').next().unwrap_or(line)
}

fn leading_ws(line: &str) -> String {
    line.chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

fn add_trailing_comma(line: &str) -> String {
    match line.find('#') {
        Some(i) => {
            let (code, rest) = line.split_at(i);
            format!("{}, {}", code.trim_end(), rest)
        }
        None => format!("{},", line.trim_end()),
    }
}

fn join_toml_lines(lines: &[String], nl: &str, newline_at_end: bool) -> String {
    let mut out = lines.join(nl);
    if newline_at_end {
        out.push_str(nl);
    }
    out
}

fn members_array_contains(
    lines: &[String],
    members_idx: usize,
    table_end: usize,
    path: &str,
) -> bool {
    let needle = format!("\"{path}\"");
    let first = toml_code(&lines[members_idx]);
    if first.contains(&needle) {
        return true;
    }
    lines[members_idx + 1..table_end]
        .iter()
        .take_while(|l| {
            let t = toml_code(l).trim();
            t != "]" && !t.starts_with(']')
        })
        .any(|l| toml_code(l).contains(&needle))
}

fn insert_into_single_line_array(line: &str, quoted: &str) -> Result<String, String> {
    let close = line
        .rfind(']')
        .ok_or_else(|| "Cargo.toml: members = [...] has no closing ]".to_string())?;
    let before = line[..close].trim_end();
    let after = &line[close..];
    if before.ends_with('[') {
        Ok(format!("{before}{quoted}{after}"))
    } else {
        Ok(format!("{before}, {quoted}{after}"))
    }
}

/// Append a `[[plugin]]` block; ensures a trailing newline before it.
pub fn append_plugin_table(text: &str, block: &str) -> String {
    let mut out = text.to_string();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    // Separate tables with a blank line when the file doesn't already end empty.
    if !out.ends_with("\n\n") {
        out.push('\n');
    }
    out.push_str(block.trim_start_matches('\n'));
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Write `files` under `dest`, creating parent dirs as needed.
pub fn write_files(dest: &Path, files: &[(String, String)]) -> io::Result<()> {
    for (rel, contents) in files {
        let path = dest.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, contents)?;
    }
    Ok(())
}

pub fn is_valid_crate_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn title_case(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut c = s.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn to_struct_name(crate_name: &str) -> String {
    crate_name
        .split('_')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let mut c = s.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(name: &str, formats: &[&str]) -> ScaffoldSpec {
        ScaffoldSpec {
            name: name.to_string(),
            formats: formats.iter().map(|s| (*s).to_string()).collect(),
            aura_root: "L:/LX-Audiolabs/AURA".to_string(),
            kind: Kind::Effect,
            web: false,
        }
    }

    fn sample_spec() -> ScaffoldSpec {
        spec("smoke-gain", &[])
    }

    fn file_map(files: &[(String, String)]) -> std::collections::HashMap<String, String> {
        files.iter().cloned().collect()
    }

    fn file<'a>(files: &'a [(String, String)], rel: &str) -> &'a str {
        files
            .iter()
            .find(|(p, _)| p == rel)
            .unwrap_or_else(|| panic!("missing scaffold file {rel}"))
            .1
            .as_str()
    }

    #[test]
    fn web_scaffold_cargo_makes_slint_optional() {
        let mut s = sample_spec();
        s.web = true;
        let cargo = file_map(&files(&s)).get("Cargo.toml").unwrap().clone();
        assert!(cargo.contains("optional = true"), "{cargo}");
        assert!(
            cargo.contains("emit_webclap")
                || file_map(&files(&s))["build.rs"].contains("emit_webclap_link_args")
        );
        assert!(cargo.contains("dep:slint"), "{cargo}");
        assert!(cargo.contains("dep:lx-aura-editor"), "{cargo}");
        assert!(cargo.contains("=1.19.1"), "{cargo}");
    }

    #[test]
    fn non_web_scaffold_unchanged_slint_required() {
        let s = sample_spec(); // web false
        let cargo = file_map(&files(&s)).get("Cargo.toml").unwrap().clone();
        assert!(!cargo.contains("optional = true"), "{cargo}");
        assert!(
            cargo.contains("lx-aura-editor = {") && cargo.contains("slint = {"),
            "{cargo}"
        );
        let build = file_map(&files(&s)).get("build.rs").unwrap().clone();
        assert!(
            build.contains("aura_build::compile") && !build.contains("emit_webclap_link_args"),
            "{build}"
        );
    }

    fn web_spec(name: &str, kind: Kind) -> ScaffoldSpec {
        let mut s = spec(name, &[]);
        s.kind = kind;
        s.web = true;
        s
    }

    const WEB_KINDS: [Kind; 5] = [
        Kind::Effect,
        Kind::EffectMono,
        Kind::Analyzer,
        Kind::Instrument,
        Kind::NoteEffect,
    ];

    #[test]
    fn web_scaffold_emits_panel_page() {
        for kind in WEB_KINDS {
            let out = files(&web_spec("web-plug", kind));
            let paths: Vec<&str> = out.iter().map(|(p, _)| p.as_str()).collect();
            assert!(paths.contains(&"web/index.html"), "{kind:?} {paths:?}");
            let html = file(&out, "web/index.html");
            assert!(
                html.contains("./panel.js") && html.contains("./panel.css"),
                "{html}"
            );
            assert!(html.contains("kind: \"plain\""), "{html}");
            assert!(html.contains("AuraPanel.mount"), "{html}");
            match kind {
                Kind::NoteEffect => {
                    assert!(html.contains("label: \"Transpose\""), "{html}");
                    assert!(html.contains("large: \"transpose\""), "{html}");
                }
                Kind::Analyzer => {
                    assert!(html.contains("label: \"Trim\""), "{html}");
                    assert!(html.contains("large: \"trim\""), "{html}");
                }
                Kind::Effect | Kind::EffectMono | Kind::Instrument => {
                    assert!(html.contains("label: \"Gain\""), "{html}");
                    assert!(html.contains("large: \"gain\""), "{html}");
                }
            }
            let lib = file(&out, "src/lib.rs");
            assert!(lib.contains("fn web_device_panel()"), "{lib}");
            assert!(lib.contains("uri: \"/index.html\""), "{lib}");
            let slint_src = if kind == Kind::Instrument {
                file(&out, "src/editor.rs")
            } else {
                lib
            };
            assert!(
                slint_src.contains(
                    "#[cfg(any(feature = \"backend-wgpu\", feature = \"backend-gl\"))]\nslint::include_modules!()"
                ),
                "{slint_src}"
            );
            assert!(
                lib.contains(
                    "#[cfg(any(feature = \"backend-wgpu\", feature = \"backend-gl\"))]\n    fn editor"
                ),
                "{lib}"
            );
        }
        let out = files(&spec("web-plug", &[]));
        let paths: Vec<&str> = out.iter().map(|(p, _)| p.as_str()).collect();
        assert!(!paths.contains(&"web/index.html"), "{paths:?}");
        let lib = file(&out, "src/lib.rs");
        assert!(!lib.contains("web_device_panel"), "{lib}");
        assert!(lib.contains("slint::include_modules!();"), "{lib}");
        assert!(
            !lib.contains("#[cfg(any(feature = \"backend-wgpu\", feature = \"backend-gl\"))]"),
            "{lib}"
        );
    }

    #[test]
    fn analyzer_web_page_has_trim_not_peak_knobs() {
        let out = files(&web_spec("peak-view", Kind::Analyzer));
        let html = file(&out, "web/index.html");
        assert!(html.contains("label: \"Trim\""), "{html}");
        assert!(html.contains("id: 1"), "{html}");
        assert!(html.contains("large: \"trim\""), "{html}");
        assert!(html.contains("Peak L") && html.contains("id: 2"), "{html}");
        assert!(html.contains("Peak R") && html.contains("id: 3"), "{html}");
        assert!(html.contains("readouts:"), "{html}");
        assert!(!html.contains("large: \"peak"), "{html}");
        assert!(!html.contains("knobs:"), "{html}");
    }

    #[test]
    fn web_device_panel_width_matches_kind() {
        for kind in WEB_KINDS {
            let expected = web_panel_width_at_176(kind);
            let out = files(&web_spec("w70", kind));
            let lib = file(&out, "src/lib.rs");
            assert!(
                lib.contains(&format!("width_at_176: {expected}")),
                "{kind:?} {lib}"
            );
            let html = file(&out, "web/index.html");
            assert!(
                html.contains(&format!("width: {expected}")),
                "{kind:?} {html}"
            );
        }
    }

    #[test]
    fn clap_only_file_set() {
        let files = files(&spec("smoke-gain", &[]));
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(
            paths,
            [
                "Cargo.toml",
                "build.rs",
                "aura.toml",
                ".gitignore",
                ".agents/skills/aura-author/SKILL.md",
                "ui/main.slint",
                "src/lib.rs",
            ]
        );
        let lib = file(&files, "src/lib.rs");
        assert!(lib.contains("aura::export!(SmokeGain);"), "{lib}");
        assert!(!lib.contains("export_vst3"), "{lib}");
        assert!(!lib.contains("export_lv2"), "{lib}");
    }

    #[test]
    fn multi_format_exports_and_features() {
        let files = files(&spec("my-plug", &["vst3", "lv2"]));
        let lib = file(&files, "src/lib.rs");
        assert!(lib.contains("aura::export_vst3!(MyPlug);"), "{lib}");
        assert!(lib.contains("aura::export_lv2!(MyPlug);"), "{lib}");
        let cargo = file(&files, "Cargo.toml");
        assert!(cargo.contains("vst3 = [\"lx-aura/vst3\"]"), "{cargo}");
        assert!(cargo.contains("lv2 = [\"lx-aura/lv2\"]"), "{cargo}");
        assert!(cargo.contains("lx-aura = {"), "{cargo}");
        assert!(cargo.contains("lx-aura-editor = {"), "{cargo}");
        assert!(cargo.contains("lx-aura-build = {"), "{cargo}");
        assert!(cargo.contains("name = \"my-plug\""), "{cargo}");
        assert!(
            cargo.contains("backend-wgpu = [\"lx-aura-editor/backend-femtovg-wgpu\"]"),
            "{cargo}"
        );
        assert!(cargo.contains("lx-aura/backend-gl"), "{cargo}");
        assert!(cargo.contains("default-features = false"), "{cargo}");
        assert!(
            cargo.contains("default = [\"clap\", \"backend-wgpu\"]"),
            "{cargo}"
        );
    }

    #[test]
    fn names_validate_and_convert() {
        assert!(is_valid_crate_name("smoke-gain"));
        assert!(is_valid_crate_name("aether_2"));
        assert!(!is_valid_crate_name("9lives"));
        assert!(!is_valid_crate_name("has space"));
        assert!(!is_valid_crate_name(""));

        let s = spec("smoke-gain", &[]);
        assert_eq!(s.crate_name(), "smoke_gain");
        assert_eq!(s.display(), "Smoke Gain");
        assert_eq!(s.struct_name(), "SmokeGain");
    }

    #[test]
    fn kind_parse() {
        assert_eq!(Kind::parse("effect"), Ok(Kind::Effect));
        assert_eq!(Kind::parse("effect-mono"), Ok(Kind::EffectMono));
        assert_eq!(Kind::parse("analyzer"), Ok(Kind::Analyzer));
        assert_eq!(Kind::parse("instrument"), Ok(Kind::Instrument));
        assert_eq!(Kind::parse("note-effect"), Ok(Kind::NoteEffect));
    }

    #[test]
    fn note_effect_template_category_and_note_io() {
        let mut s = spec("my-arp", &[]);
        s.kind = Kind::NoteEffect;
        let out = files(&s);
        let lib = file(&out, "src/lib.rs");
        let aura = file(&out, "aura.toml");
        assert!(lib.contains("PluginCategory::NoteEffect"), "{lib}");
        assert!(lib.contains("accepts_midi_in = true"), "{lib}");
        assert!(lib.contains("emits_midi = true"), "{lib}");
        assert!(lib.contains("notes_out.push"), "{lib}");
        assert!(lib.contains("midi_out.push"), "{lib}");
        assert!(aura.contains("category = \"note-effect\""), "{aura}");
        assert!(!lib.contains("BusLayout::mono()"), "{lib}");
    }

    #[test]
    fn instrument_template_category_and_no_bus_override() {
        let mut s = spec("smoke-synth", &[]);
        s.kind = Kind::Instrument;
        let out = files(&s);
        let lib = file(&out, "src/lib.rs");
        let aura = file(&out, "aura.toml");
        assert!(lib.contains("PluginCategory::Instrument"), "{lib}");
        assert!(aura.contains("category = \"instrument\""), "{aura}");
        assert!(!lib.contains("BusLayout::mono()"), "{lib}");
    }

    #[test]
    fn effect_mono_declares_mono_bus() {
        let mut s = spec("mono-gain", &[]);
        s.kind = Kind::EffectMono;
        let out = files(&s);
        let lib = file(&out, "src/lib.rs");
        let aura = file(&out, "aura.toml");
        assert!(lib.contains("BusLayout::mono()"), "{lib}");
        assert!(aura.contains("category = \"effect\""), "{aura}");
        // Process must not hardcode stereo.
        assert!(
            lib.contains("num_outputs().min(buffer.num_inputs())"),
            "{lib}"
        );
    }

    #[test]
    fn analyzer_template_meters_and_category() {
        let mut s = spec("peak-view", &[]);
        s.kind = Kind::Analyzer;
        let files = files(&s);
        let lib = file(&files, "src/lib.rs");
        let slint = file(&files, "ui/main.slint");
        let aura = file(&files, "aura.toml");
        assert!(lib.contains("PluginCategory::Analyzer"), "{lib}");
        assert!(lib.contains("PeakL"), "{lib}");
        assert!(lib.contains("set_level_left"), "{lib}");
        assert!(slint.contains("Meter"), "{slint}");
        assert!(aura.contains("category = \"analyzer\""), "{aura}");
        assert!(!lib.contains("BusLayout::mono()"), "{lib}");
    }

    #[test]
    fn plugin_crate_files_skip_root_manifests() {
        let out = plugin_crate_files(&spec("extra", &[]));
        let paths: Vec<&str> = out.iter().map(|(p, _)| p.as_str()).collect();
        assert!(!paths.contains(&"aura.toml"));
        assert!(paths.contains(&"src/lib.rs"));
        assert!(paths.contains(&"Cargo.toml"));
        let cargo = file(&out, "Cargo.toml");
        assert!(!cargo.contains("[workspace]"), "{cargo}");
        assert!(cargo.contains("name = \"extra\""), "{cargo}");
        assert!(cargo.contains("[lib]"), "{cargo}");
    }

    #[test]
    fn ui_crate_files_emits_minimal_scaffold() {
        let out = ui_crate_files("my-ui", "L:/LX-Audiolabs/AURA");
        let paths: Vec<&str> = out.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(
            paths,
            [
                "Cargo.toml",
                "build.rs",
                "src/lib.rs",
                "ui/my-ui.slint",
                "ui/my-ui-theme.slint",
            ]
        );
        let cargo = out
            .iter()
            .find(|(p, _)| p == "Cargo.toml")
            .unwrap()
            .1
            .as_str();
        assert!(cargo.contains("name = \"my-ui\""), "{cargo}");
        assert!(cargo.contains("lx-aura-build"), "{cargo}");
        let barrel = out
            .iter()
            .find(|(p, _)| p == "ui/my-ui.slint")
            .unwrap()
            .1
            .as_str();
        assert!(
            barrel.contains("import { MyUi } from \"my-ui-theme.slint\""),
            "{barrel}"
        );
        assert!(barrel.contains("export { MyUi }"), "{barrel}");
        let theme = out
            .iter()
            .find(|(p, _)| p == "ui/my-ui-theme.slint")
            .unwrap()
            .1
            .as_str();
        assert!(theme.contains("export struct MyUi"), "{theme}");
        assert!(theme.contains("property <color> surface:"), "{theme}");
    }

    #[test]
    fn append_plugin_detects_bundle_and_appends() {
        let base = r#"[vendor]
name = "LX"

[[plugin]]
name = "First"
bundle_id = "first"
crate = "first"
category = "effect"
"#;
        assert!(aura_toml_has_bundle(base, "first"));
        assert!(!aura_toml_has_bundle(base, "second"));
        let block = plugin_table_block("Second", "second", "analyzer", "plugins/second");
        let merged = append_plugin_table(base, &block);
        assert!(merged.contains("bundle_id = \"second\""));
        assert!(merged.contains("crate = \"plugins/second\""));
        assert!(merged.contains("category = \"analyzer\""));
        // Original plugin still present.
        assert!(merged.contains("bundle_id = \"first\""));
    }

    #[test]
    fn insert_member_into_catalog_style_list() {
        let base = "\
[workspace]\r
members = [\r
    \"crates/lx-ui-slint\",\r
    # AURA cutover: all plugins migrated.\r
    \"plugins/meridian\",\r
    \"plugins/aether\",\r
]\r
resolver = \"3\"\r
";
        let out = insert_workspace_member(base, "plugins/loom").unwrap();
        assert!(out.contains("\r\n"), "{out:?}");
        assert!(out.contains("\"plugins/aether\",\r\n    \"plugins/loom\",\r\n]"));
        // Idempotent.
        let again = insert_workspace_member(&out, "plugins/loom").unwrap();
        assert_eq!(out, again);
    }

    #[test]
    fn insert_member_into_empty_workspace_table() {
        let base = "\
[package]
name = \"foo\"

[workspace]

[lib]
crate-type = [\"cdylib\", \"lib\"]
";
        let out = insert_workspace_member(base, "plugins/bar").unwrap();
        assert!(
            out.contains("members = [\n    \"plugins/bar\",\n]"),
            "{out}"
        );
        assert!(out.contains("[package]"), "{out}");
        assert!(out.contains("[lib]"), "{out}");
    }

    #[test]
    fn insert_member_into_single_line_array() {
        let base = "[workspace]\nmembers = [\"a\", \"b\"]\n";
        let out = insert_workspace_member(base, "plugins/c").unwrap();
        assert_eq!(
            out,
            "[workspace]\nmembers = [\"a\", \"b\", \"plugins/c\"]\n"
        );
    }

    #[test]
    fn insert_member_creates_workspace_table() {
        let base = "[package]\nname = \"foo\"\n";
        let out = insert_workspace_member(base, "plugins/bar").unwrap();
        assert!(out.starts_with("[workspace]\nmembers = [\n    \"plugins/bar\",\n]\n"));
        assert!(out.contains("[package]"), "{out}");
    }
}
