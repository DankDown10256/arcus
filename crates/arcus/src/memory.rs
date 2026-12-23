//! Keeps the main process small on Linux.
//!
//! glibc keeps big blocks once they are freed, between small ones that are still used, and can't give them back.
//! `prepare` has it take each one from the system instead, and return it at once. That is slow for frames, which come
//! 60 times a second, so this keeps a few big blocks of Arcus's own to use again.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::{Mutex, MutexGuard},
};

/// From this size a block is worth keeping. A frame is a few megabytes.
const BIG: usize = 1 << 20;
const MOST_KEPT: usize = 4;

pub struct Recycler {
    /// The oldest first, with the empty places at the end.
    kept: Mutex<[Option<Block>; MOST_KEPT]>,
}

struct Block {
    start: *mut u8,
    layout: Layout,
}

// SAFETY: nobody else has a kept block, so any thread may take it.
unsafe impl Send for Block {}

impl Recycler {
    pub const fn new() -> Self {
        Recycler { kept: Mutex::new([const { None }; MOST_KEPT]) }
    }

    fn kept(&self) -> MutexGuard<'_, [Option<Block>; MOST_KEPT]> {
        self.kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn take(&self, layout: Layout) -> Option<Block> {
        let mut kept = self.kept();
        let at = kept.iter().position(|block| block.as_ref().is_some_and(|block| block.layout == layout))?;
        let block = kept[at].take();
        kept[at..].rotate_left(1);
        block
    }

    /// Keeps a block, and says which one has to go for it.
    fn keep(&self, block: Block) -> Option<Block> {
        let mut kept = self.kept();
        if let Some(free) = kept.iter_mut().find(|place| place.is_none()) {
            *free = Some(block);
            return None;
        }
        kept.rotate_left(1);
        kept[MOST_KEPT - 1].replace(block)
    }

    fn clear(&self) {
        let kept = std::mem::take(&mut *self.kept());
        for block in kept.into_iter().flatten() {
            // SAFETY: it came from `System` with this layout, and it was only here.
            unsafe { System.dealloc(block.start, block.layout) };
        }
    }
}

// SAFETY: every block comes from `System` and goes back to it with the layout it was made with. A kept one belongs to
// nobody until `take` gives it away, once.
unsafe impl GlobalAlloc for Recycler {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= BIG
            && let Some(block) = self.take(layout)
        {
            return block.start;
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // Fresh from the system, a big block is zeros already.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, start: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        unsafe { System.realloc(start, layout, size) }
    }

    unsafe fn dealloc(&self, start: *mut u8, layout: Layout) {
        let gone = if layout.size() >= BIG { self.keep(Block { start, layout }) } else { Some(Block { start, layout }) };
        if let Some(block) = gone {
            unsafe { System.dealloc(block.start, block.layout) };
        }
    }
}

#[global_allocator]
static MEMORY: Recycler = Recycler::new();

unsafe extern "C" {
    safe fn mallopt(setting: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
    safe fn malloc_trim(keep: usize) -> std::ffi::c_int;
}

/// Call it before anything big is made. Only in the main process: in the others it changes nothing worth having.
pub fn prepare() {
    // From malloc.h. The first is glibc's own value to start with, which setting it keeps from growing.
    const M_MMAP_THRESHOLD: std::ffi::c_int = -3;
    const M_TRIM_THRESHOLD: std::ffi::c_int = -1;
    mallopt(M_MMAP_THRESHOLD, 128 << 10);
    mallopt(M_TRIM_THRESHOLD, 1 << 20);
}

/// Gives the system what isn't used any more.
pub fn give_back() {
    MEMORY.clear();
    malloc_trim(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_big_block_is_used_again_and_the_oldest_goes() {
        let recycler = Recycler::new();
        let layout = |more: usize| Layout::from_size_align(BIG + more, 1).unwrap();
        // SAFETY: each block is freed once, with its layout, and not used after.
        unsafe {
            let first = recycler.alloc(layout(0));
            recycler.dealloc(first, layout(0));
            assert_eq!(recycler.alloc(layout(0)), first);
            recycler.dealloc(first, layout(0));
            for more in 1..=MOST_KEPT {
                let block = recycler.alloc(layout(more));
                recycler.dealloc(block, layout(more));
            }
        }
        assert!(recycler.take(layout(0)).is_none());
        let newest = recycler.take(layout(MOST_KEPT)).unwrap();
        assert!(recycler.keep(newest).is_none());
        recycler.clear();
        assert!(recycler.kept().iter().all(Option::is_none));
    }
}
