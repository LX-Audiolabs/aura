//! **aura-webclap** — openDAW page↔plugin frame codec and panel asset shell.
//!
//! Standalone: no clap / aura crate deps. Kit assets live under `assets/`.

#![forbid(unsafe_code)]

mod frames;

pub use frames::{
    HOVER_NONE, PAGE_HOVER, PAGE_PARAM_BEGIN, PAGE_PARAM_END, PAGE_PARAM_SET, PAGE_POLL,
    PLUGIN_STATUS, PageMessage, assets_dir, decode_page_message, encode_status,
};
