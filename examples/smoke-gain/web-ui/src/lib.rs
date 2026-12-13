//! smoke-gain Open UI — Slint in the browser, frames to `module.wasm`.
//! Not linked into the CLAP module.

#![cfg(target_arch = "wasm32")]
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::cell::Cell;
use std::rc::Rc;

use js_sys::Uint8Array;
use slint::{ComponentHandle, Timer, TimerMode};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

slint::include_modules!();

const PAGE_POLL: u8 = 1;
const PAGE_PARAM_BEGIN: u8 = 2;
const PAGE_PARAM_SET: u8 = 3;
const PAGE_PARAM_END: u8 = 4;
const PAGE_HOVER: u8 = 7;
const PLUGIN_STATUS: u8 = 1;
const GAIN_ID: u32 = 1;
const HOVER_NONE: u32 = 0xffff_ffff;

fn post_bytes(bytes: &[u8]) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(Some(parent)) = window.parent() else {
        return;
    };
    let arr = Uint8Array::new_with_length(bytes.len() as u32);
    arr.copy_from(bytes);
    let _ = parent.post_message(&arr.buffer().into(), "*");
}

fn send_param(ty: u8, id: u32, value: Option<f64>) {
    let mut buf = [0u8; 16];
    buf[0] = ty;
    buf[4..8].copy_from_slice(&id.to_le_bytes());
    let n = if let Some(v) = value {
        buf[8..16].copy_from_slice(&v.to_le_bytes());
        16
    } else {
        8
    };
    post_bytes(&buf[..n]);
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    let ui = AppWindow::new().expect("slint");
    let dragging = Rc::new(Cell::new(false));

    {
        let dragging = Rc::clone(&dragging);
        ui.on_gain_changed(move |v| {
            if !dragging.get() {
                send_param(PAGE_PARAM_BEGIN, GAIN_ID, None);
                dragging.set(true);
            }
            send_param(PAGE_PARAM_SET, GAIN_ID, Some(f64::from(v)));
        });
    }

    {
        let weak = ui.as_weak();
        if let Some(window) = web_sys::window() {
            let dragging_up = Rc::clone(&dragging);
            let on_up = Closure::<dyn FnMut()>::new(move || {
                if dragging_up.get() {
                    dragging_up.set(false);
                    send_param(PAGE_PARAM_END, GAIN_ID, None);
                }
            });
            let _ = window.set_onpointerup(Some(on_up.as_ref().unchecked_ref()));
            on_up.forget();

            send_param(PAGE_HOVER, GAIN_ID, None);
            let on_leave = Closure::<dyn FnMut()>::new(move || {
                send_param(PAGE_HOVER, HOVER_NONE, None);
            });
            let _ = window.set_onpointerleave(Some(on_leave.as_ref().unchecked_ref()));
            on_leave.forget();

            let dragging_poll = Rc::clone(&dragging);
            let on_msg = Closure::<dyn FnMut(_)>::new(move |ev: web_sys::MessageEvent| {
                if dragging_poll.get() {
                    return;
                }
                let Some(buf) = ev.data().dyn_ref::<js_sys::ArrayBuffer>().cloned() else {
                    return;
                };
                let bytes = Uint8Array::new(&buf).to_vec();
                if bytes.len() < 2 || bytes[0] != PLUGIN_STATUS {
                    return;
                }
                let count = usize::from(bytes[1]);
                let mut off = 2usize;
                for _ in 0..count {
                    if off + 12 > bytes.len() {
                        break;
                    }
                    let id = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
                    off += 4;
                    let bits = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
                    off += 8;
                    if id == GAIN_ID
                        && let Some(ui) = weak.upgrade()
                    {
                        #[allow(clippy::cast_possible_truncation)]
                        ui.set_gain(f64::from_bits(bits) as f32);
                    }
                }
            });
            let _ =
                window.add_event_listener_with_callback("message", on_msg.as_ref().unchecked_ref());
            on_msg.forget();
        }
    }

    let poll = Timer::default();
    poll.start(
        TimerMode::Repeated,
        std::time::Duration::from_millis(33),
        || {
            post_bytes(&[PAGE_POLL]);
        },
    );
    std::mem::forget(poll);

    ui.run().expect("slint run");
}
