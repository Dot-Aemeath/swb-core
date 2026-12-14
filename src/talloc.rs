//! Thread-caching global allocator.
//!
//! The engine allocates and frees many small, short-lived blocks (event
//! metadata dicts, listener records, temporary vectors). The Windows process
//! heap serializes those calls and is slow at `realloc`, so small blocks are
//! kept in per-thread free lists by size class and reused without touching
//! the system allocator. Blocks above `MAX_SMALL` or with alignment above 16
//! go straight to `System`. A thread's cached blocks go back to `System` when
//! the thread exits. Allocation addresses never influence engine results.

#![deny(unsafe_op_in_unsafe_fn)]
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr;

const ALIGN: usize = 16;
/// 16-byte classes up to 512 bytes, then 1024, 2048, 2560, 3072 and 4096 bytes.
const FINE: usize = 32;
const COARSE: [usize; 5] = [1024, 2048, 2560, 3072, 4096];
const NC: usize = FINE + COARSE.len();
const MAX_SMALL: usize = 4096;
/// Bytes a thread may keep cached per class.
const CLASS_BYTES: usize = 256 * 1024;

#[inline(always)]
fn class_of(size: usize) -> usize {
    if size <= FINE * ALIGN {
        size.max(1).div_ceil(ALIGN) - 1
    } else if size <= 1024 {
        FINE
    } else if size <= 2048 {
        FINE + 1
    } else if size <= 2560 {
        FINE + 2
    } else if size <= 3072 {
        FINE + 3
    } else {
        FINE + 4
    }
}

#[inline(always)]
const fn class_size(c: usize) -> usize {
    if c < FINE {
        (c + 1) * ALIGN
    } else {
        COARSE[c - FINE]
    }
}

const fn class_caps() -> [u32; NC] {
    let mut caps = [0u32; NC];
    let mut c = 0;
    while c < NC {
        let n = CLASS_BYTES / class_size(c);
        caps[c] = if n < 16 { 16 } else { n as u32 };
        c += 1;
    }
    caps
}
const CAPS: [u32; NC] = class_caps();

const _: () = {
    assert!(ALIGN >= std::mem::size_of::<*mut u8>());
    assert!(ALIGN >= std::mem::align_of::<*mut u8>());
    assert!(ALIGN.is_power_of_two());
    assert!(class_size(NC - 1) == MAX_SMALL);
};

#[inline]
fn class_layout(k: usize) -> Layout {
    // SAFETY: sizes range from 16 to 4096, alignment is a power of two
    // and none of the rounded allocations exceed isize::MAX.
    unsafe { Layout::from_size_align_unchecked(class_size(k), ALIGN) }
}

struct Cache {
    heads: [*mut u8; NC],
    counts: [u32; NC],
    /// 0 = dtor not registered yet, 1 = live, 2 = thread is exiting.
    state: u8,
}

thread_local! {
    static CACHE: UnsafeCell<Cache> = const {
        UnsafeCell::new(Cache { heads: [ptr::null_mut(); NC], counts: [0; NC], state: 0 })
    };
    static FLUSH: Flush = const { Flush };
}

struct Flush;

impl Drop for Flush {
    fn drop(&mut self) {
        // SAFETY: this thread owns all detached blocks. Unlink all lists
        // before calling the system allocator; callbacks see empty lists.
        let _ = CACHE.try_with(|c| unsafe {
            let c = &mut *c.get();
            c.state = 2;
            let heads = std::mem::replace(&mut c.heads, [ptr::null_mut(); NC]);
            c.counts = [0; NC];
            for (k, mut p) in heads.into_iter().enumerate() {
                while !p.is_null() {
                    let next = *(p as *mut *mut u8);
                    System.dealloc(p, class_layout(k));
                    p = next;
                }
            }
        });
    }
}

#[inline(always)]
fn small(layout: &Layout) -> bool {
    layout.size() <= MAX_SMALL && layout.align() <= ALIGN
}

pub struct ThreadCache;

impl ThreadCache {
    #[inline(always)]
    unsafe fn alloc_small(&self, size: usize) -> *mut u8 {
        let k = class_of(size);
        // SAFETY: thread-local, no re-entry while borrowing the list.
        // Every free block starts with an aligned, initialized next pointer.
        let hit = CACHE.try_with(|c| unsafe {
            let c = &mut *c.get();
            let p = c.heads[k];
            if !p.is_null() {
                c.heads[k] = *(p as *mut *mut u8);
                c.counts[k] -= 1;
            }
            p
        });
        match hit {
            Ok(p) if !p.is_null() => p,
            _ => unsafe { System.alloc(class_layout(k)) },
        }
    }

    #[inline(always)]
    unsafe fn dealloc_small(&self, p: *mut u8, size: usize) {
        let k = class_of(size);
        // SAFETY: the caller hands back a live block of this size class.
        // Register TLS cleanup before taking any mutable reference.
        let kept = CACHE.try_with(|c| unsafe {
            let cache = c.get();
            if (*cache).state == 0 {
                // Registering the exit hook may itself allocate; the cache is
                // untouched here, so nested calls are safe.
                (*cache).state = 1;
                if FLUSH.try_with(|_| ()).is_err() {
                    (*cache).state = 2;
                    return false;
                }
            }
            let c = &mut *cache;
            if c.state != 1 || c.counts[k] >= CAPS[k] {
                return false;
            }
            *(p as *mut *mut u8) = c.heads[k];
            c.heads[k] = p;
            c.counts[k] += 1;
            true
        });
        if kept != Ok(true) {
            unsafe {
                System.dealloc(p, class_layout(k));
            }
        }
    }
}

// SAFETY: a small allocation always uses its class layout, including
// when freed on another thread. Other layouts are forwarded verbatim.
// Methods below rely on the pointer and layout contract of GlobalAlloc.
unsafe impl GlobalAlloc for ThreadCache {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if small(&layout) {
            unsafe { self.alloc_small(layout.size()) }
        } else {
            unsafe { System.alloc(layout) }
        }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if small(&layout) {
            let p = unsafe { self.alloc_small(layout.size()) };
            if !p.is_null() {
                unsafe {
                    ptr::write_bytes(p, 0, layout.size());
                }
            }
            p
        } else {
            unsafe { System.alloc_zeroed(layout) }
        }
    }

    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        if small(&layout) {
            unsafe { self.dealloc_small(p, layout.size()) }
        } else {
            unsafe { System.dealloc(p, layout) }
        }
    }

    #[inline]
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let old_small = small(&layout);
        let new_layout = unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
        let new_small = small(&new_layout);
        if old_small && new_small && class_of(layout.size()) == class_of(new_size) {
            return p;
        }
        if !old_small && !new_small {
            return unsafe { System.realloc(p, layout, new_size) };
        }
        let q = unsafe { self.alloc(new_layout) };
        if !q.is_null() {
            // SAFETY: q is fresh, both blocks hold at least the smaller size.
            unsafe {
                ptr::copy_nonoverlapping(p, q, layout.size().min(new_size));
                self.dealloc(p, layout);
            }
        }
        q
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_cover_every_small_size_and_only_valid_layouts() {
        for n in 1..=MAX_SMALL {
            let k = class_of(n);
            assert!(class_size(k) >= n);
            assert!(k == 0 || class_size(k - 1) < n);
            assert_eq!(class_layout(k), Layout::from_size_align(class_size(k), ALIGN).unwrap());
        }
        assert!(!small(&Layout::from_size_align(33, 32).unwrap()));
        assert!(!small(&Layout::from_size_align(MAX_SMALL + 1, 1).unwrap()));
    }

    #[test]
    fn mt19937_arc_block_uses_2560_byte_size_class() {
        assert_eq!(class_size(class_of(2512)), 2560);
        assert_eq!(class_size(class_of(2560)), 2560);
        assert_eq!(class_size(class_of(2561)), 3072);
        assert_eq!(class_size(class_of(3072)), 3072);
        assert_eq!(class_size(class_of(3073)), 4096);
    }

    #[test]
    fn recycled_allocations_preserve_bytes_across_threads_and_classes() {
        // Vec uses the crate's global allocator. Dropping and reallocating
        // on the receiving thread also exercises both TLS cleanup hooks.
        let sizes = [1, 15, 16, 17, 31, 32, 511, 512, 513, 1024, 1025, 2048, 2049, 4096, 4097, 8192];
        let blocks = std::thread::spawn(move || sizes.map(|n| vec![n as u8; n])).join().unwrap();
        std::thread::spawn(move || {
            for (mut block, n) in blocks.into_iter().zip(sizes) {
                block.reserve_exact(4096);
                assert_eq!(&block[..], &vec![n as u8; n]);
                block.shrink_to_fit();
                assert_eq!(&block[..], &vec![n as u8; n]);
                drop(block);
                let zeros = vec![0u8; n];
                assert!(zeros.iter().all(|x| *x == 0));
            }
        })
        .join()
        .unwrap();
    }
}
