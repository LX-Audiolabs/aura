//! Page↔plugin binary frames (openDAW / open-webclap LE layout).

use std::path::PathBuf;

/// Page → plugin: poll for status.
pub const PAGE_POLL: u8 = 1;
/// Page → plugin: gesture begin (`clap_id` at +4).
pub const PAGE_PARAM_BEGIN: u8 = 2;
/// Page → plugin: param set (`clap_id` at +4, `f64` value at +8).
pub const PAGE_PARAM_SET: u8 = 3;
/// Page → plugin: gesture end (`clap_id` at +4).
pub const PAGE_PARAM_END: u8 = 4;
/// Page → plugin: hover (`clap_id` at +4; [`HOVER_NONE`] = clear).
pub const PAGE_HOVER: u8 = 7;

/// Plugin → page: status reply type byte.
pub const PLUGIN_STATUS: u8 = 1;

/// Hover id meaning "none" (`0xffff_ffff`).
pub const HOVER_NONE: u32 = 0xffff_ffff;

/// Decoded page → plugin frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PageMessage {
    Poll,
    ParamBegin(u32),
    ParamSet { id: u32, value: f64 },
    ParamEnd(u32),
    Hover(u32),
}

/// Decode one LE page frame. Truncated / unknown → `None`.
///
/// Layout (open-webclap): type at byte 0; `u32` id at offset 4; SET value
/// `f64` at offset 8. Bytes 1..=3 are padding.
#[must_use]
pub fn decode_page_message(buf: &[u8]) -> Option<PageMessage> {
    let typ = *buf.first()?;
    match typ {
        PAGE_POLL => Some(PageMessage::Poll),
        PAGE_PARAM_BEGIN => {
            let id = read_u32_at(buf, 4)?;
            Some(PageMessage::ParamBegin(id))
        }
        PAGE_PARAM_SET => {
            let id = read_u32_at(buf, 4)?;
            let value = read_f64_at(buf, 8)?;
            Some(PageMessage::ParamSet { id, value })
        }
        PAGE_PARAM_END => {
            let id = read_u32_at(buf, 4)?;
            Some(PageMessage::ParamEnd(id))
        }
        PAGE_HOVER => {
            let id = read_u32_at(buf, 4)?;
            Some(PageMessage::Hover(id))
        }
        _ => None,
    }
}

/// Encode plugin → page status: `PLUGIN_STATUS`, `u8` count, then
/// `count * (u32 id LE + f64 LE)`. Clears `out` then writes. Count capped at 255.
pub fn encode_status(ids_values: &[(u32, f64)], out: &mut Vec<u8>) {
    out.clear();
    let count = u8::try_from(ids_values.len()).unwrap_or(u8::MAX);
    out.push(PLUGIN_STATUS);
    out.push(count);
    for &(id, value) in ids_values.iter().take(usize::from(count)) {
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(&value.to_le_bytes());
    }
}

/// Path to this crate's `assets/` (panel.js / panel.css) via `CARGO_MANIFEST_DIR`.
#[must_use]
pub fn assets_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")
}

fn read_u32_at(buf: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let bytes: [u8; 4] = buf.get(offset..end)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_f64_at(buf: &[u8], offset: usize) -> Option<f64> {
    let end = offset.checked_add(8)?;
    let bytes: [u8; 8] = buf.get(offset..end)?.try_into().ok()?;
    Some(f64::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_poll() {
        assert!(matches!(decode_page_message(&[1]), Some(PageMessage::Poll)));
    }

    #[test]
    // Exact LE round-trip of -6.0; float_cmp OK for bit-identical payload.
    #[allow(clippy::float_cmp)]
    fn decode_set_le() {
        let mut buf = [0u8; 16];
        buf[0] = 3;
        buf[4..8].copy_from_slice(&7u32.to_le_bytes());
        buf[8..16].copy_from_slice(&(-6.0f64).to_le_bytes());
        assert!(matches!(
            decode_page_message(&buf),
            Some(PageMessage::ParamSet { id: 7, value }) if value == -6.0
        ));
    }

    #[test]
    fn decode_truncated_set_is_none() {
        assert!(decode_page_message(&[3, 0, 0, 0, 1, 0, 0, 0]).is_none());
    }

    #[test]
    fn encode_status_roundtrip_layout() {
        let mut out = Vec::new();
        encode_status(&[(1, 0.5)], &mut out);
        assert_eq!(out[0], PLUGIN_STATUS);
        assert_eq!(out[1], 1);
        assert_eq!(u32::from_le_bytes(out[2..6].try_into().unwrap()), 1);
    }
}
