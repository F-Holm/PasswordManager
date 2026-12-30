//! Wiping ordinary memory when it is freed.
//!
//! Secrets belong in guarded memory, but the terminal library copies the
//! descriptions it draws and the keys it reads into buffers of its own. This
//! keeps those copies from outliving the buffers.
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::mem::MaybeUninit;
use std::slice;

use zeroize::Zeroize;

/// The system allocator, except that it wipes every block before freeing it.
pub(crate) struct WipingAllocator;

// SAFETY: every block comes from `System` and goes back to it with the layout
// it was requested with. `realloc` keeps its default implementation, which
// moves the contents to a new block and wipes the old one through `dealloc`.
unsafe impl GlobalAlloc for WipingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds the contract of `alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds the contract of `alloc_zeroed`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: the caller hands over a live block of `layout.size()` bytes
        // that nothing else uses. They may be uninitialized, which
        // `MaybeUninit` allows.
        let bytes =
            unsafe { slice::from_raw_parts_mut(block.cast::<MaybeUninit<u8>>(), layout.size()) };
        bytes.zeroize();
        // SAFETY: the block came from `System` with this layout.
        unsafe { System.dealloc(block, layout) }
    }
}
