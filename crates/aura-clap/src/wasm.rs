//! `WebCLAP` heap helpers. Host scratch buffers live in plugin linear memory.
//!
//! `malloc`/`free` are exported only on `wasm32`. The helpers are compiled
//! everywhere so native tests can cover alignment and the size header.

#![cfg_attr(not(any(test, target_arch = "wasm32")), allow(dead_code))]

use std::alloc::{Layout, alloc, dealloc};
use std::ptr;

const ALIGN: usize = 16;
const HEADER: usize = 16;

/// Allocate `size` bytes, 16-byte aligned. `size == 0` acts as `1`.
///
/// A 16-byte header in front of the user pointer stores the total layout size
/// so [`wasm_dealloc`] can reconstruct `Layout` from the pointer alone.
#[must_use]
pub(crate) unsafe fn wasm_alloc(size: usize) -> *mut u8 {
    let size = size.max(1);
    let Some(total) = HEADER.checked_add(size) else {
        return ptr::null_mut();
    };
    let Ok(layout) = Layout::from_size_align(total, ALIGN) else {
        return ptr::null_mut();
    };
    let raw = unsafe { alloc(layout) };
    if raw.is_null() {
        return ptr::null_mut();
    }
    unsafe {
        raw.cast::<usize>().write(total);
        raw.add(HEADER)
    }
}

/// Free a pointer from [`wasm_alloc`]. `null` is a no-op.
///
/// shortcut: no canary — host must pass malloc results only (`WebCLAP` contract).
/// Upgrade if a host double-frees or passes interior pointers.
pub(crate) unsafe fn wasm_dealloc(ptr: *mut u8) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        let raw = ptr.sub(HEADER);
        let total = raw.cast::<usize>().read();
        let layout = Layout::from_size_align_unchecked(total, ALIGN);
        dealloc(raw, layout);
    }
}

#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn malloc(size: usize) -> *mut u8 {
    unsafe { wasm_alloc(size) }
}

#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(ptr: *mut u8) {
    unsafe { wasm_dealloc(ptr) }
}

#[cfg(test)]
mod tests {
    use super::{wasm_alloc, wasm_dealloc};

    #[test]
    fn wasm_alloc_is_16_byte_aligned() {
        for size in [1usize, 15, 16, 17, 64] {
            let ptr = unsafe { wasm_alloc(size) };
            assert!(!ptr.is_null(), "alloc({size}) returned null");
            assert_eq!(
                ptr as usize % 16,
                0,
                "alloc({size}) not 16-byte aligned: {ptr:p}"
            );
            unsafe { wasm_dealloc(ptr) };
        }
    }

    #[test]
    fn wasm_alloc_zero_acts_as_one() {
        let ptr = unsafe { wasm_alloc(0) };
        assert!(!ptr.is_null());
        assert_eq!(ptr as usize % 16, 0);
        unsafe { wasm_dealloc(ptr) };
    }

    #[test]
    fn wasm_dealloc_null_is_noop() {
        unsafe { wasm_dealloc(core::ptr::null_mut()) };
    }

    #[test]
    fn wasm_alloc_roundtrip_write() {
        let ptr = unsafe { wasm_alloc(32) };
        assert!(!ptr.is_null());
        unsafe {
            for i in 0..32 {
                *ptr.add(i) = i as u8;
            }
            for i in 0..32 {
                assert_eq!(*ptr.add(i), i as u8);
            }
            wasm_dealloc(ptr);
        }
    }
}
