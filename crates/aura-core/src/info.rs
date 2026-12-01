//! Static plugin metadata (CLAP / VST3 / LV2 focused — no AU/AAX fields).

/// Wire dialect a MIDI port speaks.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub enum MidiDialect {
    #[default]
    Midi1,
    /// Advertise MIDI 2 on the note port. Process sees native packets on
    /// [`crate::ProcessContext::ump`]; a 7-bit image is still mirrored to `midi`.
    Midi2,
    /// Prefer native CLAP notes (`CLAP_NOTE_DIALECT_CLAP`) so hosts send
    /// `CLAP_EVENT_NOTE_*` + note expressions + per-note `PARAM_MOD`.
    /// MIDI 1/2 stay supported; `ump` / `midi` are still filled.
    Clap,
}

/// Broad plugin category for host browsers.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub enum PluginCategory {
    #[default]
    Effect,
    Instrument,
    Analyzer,
    NoteEffect,
}

/// Static metadata about a plugin.
///
/// Format wrappers read this for registration. IDs for formats we do not
/// ship (AU fourcc, AAX) are omitted on purpose.
#[derive(Clone, Debug)]
pub struct PluginInfo {
    pub name: &'static str,
    pub vendor: &'static str,
    pub url: &'static str,
    pub version: &'static str,
    pub category: PluginCategory,
    /// Short id (`bundle_id` / clap-friendly slug).
    pub bundle_id: &'static str,
    pub clap_id: &'static str,
    pub vst3_id: &'static str,
    /// LV2 plugin URI (RFC 3986). Empty → `https://lx-audiolabs.dev/lv2/<bundle_id>`.
    pub lv2_uri: &'static str,
    pub accepts_midi_in: bool,
    pub emits_midi: bool,
    pub midi_input_dialect: MidiDialect,
    pub midi_output_dialect: MidiDialect,
    /// Voices the patch may use. `0` = do not advertise `clap.voice-info`.
    /// Bitwig Voice Stack needs this (`voice_count > 1`) plus overlapping notes.
    pub voice_count: u32,
    /// Allocated voice pool (`voice_count <= voice_capacity`). `0` → same as count.
    pub voice_capacity: u32,
    /// Advertise CLAP `clap.tuning/2` (MTS-ESP / dynamic tuning host support).
    pub supports_tuning: bool,
}

impl PluginInfo {
    /// Minimal constructor — fill format IDs later via struct update.
    #[must_use]
    pub const fn new(
        name: &'static str,
        vendor: &'static str,
        version: &'static str,
        bundle_id: &'static str,
    ) -> Self {
        Self {
            name,
            vendor,
            url: "",
            version,
            category: PluginCategory::Effect,
            bundle_id,
            clap_id: bundle_id,
            vst3_id: "",
            lv2_uri: "",
            accepts_midi_in: false,
            emits_midi: false,
            midi_input_dialect: MidiDialect::Midi1,
            midi_output_dialect: MidiDialect::Midi1,
            voice_count: 0,
            voice_capacity: 0,
            supports_tuning: false,
        }
    }

    /// Host identity for CLAP. OpenGL builds append `-gl` so wgpu and GL
    /// variants can sit in the same plugin folder without colliding.
    #[must_use]
    pub fn clap_id_for(&self, opengl: bool) -> String {
        with_gl_suffix(self.clap_id, opengl)
    }

    /// Host identity for LV2. Empty `lv2_uri` falls back to
    /// `https://lx-audiolabs.dev/lv2/<bundle_id>`, then applies the same `-gl`
    /// suffix rule as [`Self::clap_id_for`].
    #[must_use]
    pub fn lv2_uri_for(&self, opengl: bool) -> String {
        let base = if self.lv2_uri.is_empty() {
            format!("https://lx-audiolabs.dev/lv2/{}", self.bundle_id)
        } else {
            self.lv2_uri.to_string()
        };
        with_gl_suffix(&base, opengl)
    }

    /// Host identity seed for VST3 TUID hashing. Prefers `vst3_id`, else
    /// `clap_id`. OpenGL builds append `-gl` so wgpu/GL get distinct CIDs.
    #[must_use]
    pub fn vst3_id_for(&self, opengl: bool) -> String {
        let base = if self.vst3_id.is_empty() {
            self.clap_id
        } else {
            self.vst3_id
        };
        with_gl_suffix(base, opengl)
    }
}

/// Append `-gl` when `opengl` is set and the id does not already end with it.
#[must_use]
fn with_gl_suffix(id: &str, opengl: bool) -> String {
    if opengl && !id.ends_with("-gl") {
        format!("{id}-gl")
    } else {
        id.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_gl_suffix_only_when_requested() {
        assert_eq!(with_gl_suffix("com.lx.gain", false), "com.lx.gain");
        assert_eq!(with_gl_suffix("com.lx.gain", true), "com.lx.gain-gl");
        assert_eq!(with_gl_suffix("com.lx.gain-gl", true), "com.lx.gain-gl");
    }

    #[test]
    fn clap_id_for_opengl() {
        let info = PluginInfo::new("Gain", "LX", "1", "com.lx.gain");
        assert_eq!(info.clap_id_for(false), "com.lx.gain");
        assert_eq!(info.clap_id_for(true), "com.lx.gain-gl");
    }

    #[test]
    fn lv2_uri_for_opengl_fallback_and_explicit() {
        let mut info = PluginInfo::new("X", "V", "0.1", "my-plug");
        assert_eq!(
            info.lv2_uri_for(false),
            "https://lx-audiolabs.dev/lv2/my-plug"
        );
        assert_eq!(
            info.lv2_uri_for(true),
            "https://lx-audiolabs.dev/lv2/my-plug-gl"
        );
        info.lv2_uri = "https://example.com/lv2/x";
        assert_eq!(info.lv2_uri_for(true), "https://example.com/lv2/x-gl");
    }

    #[test]
    fn vst3_id_for_prefers_vst3_id_then_clap_id() {
        let mut info = PluginInfo::new("Gain", "LX", "1", "com.lx.gain");
        // empty vst3_id → clap_id / bundle_id
        assert_eq!(info.vst3_id_for(false), "com.lx.gain");
        assert_eq!(info.vst3_id_for(true), "com.lx.gain-gl");
        info.vst3_id = "com.lx.gain.vst3";
        assert_eq!(info.vst3_id_for(false), "com.lx.gain.vst3");
        assert_eq!(info.vst3_id_for(true), "com.lx.gain.vst3-gl");
        info.vst3_id = "com.lx.gain.vst3-gl";
        assert_eq!(info.vst3_id_for(true), "com.lx.gain.vst3-gl");
    }
}
