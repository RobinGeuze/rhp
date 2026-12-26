use super::*;

#[test]
fn rounding_follows_zend_mm_pages() {
    assert_eq!(rounded(1), 16);
    assert_eq!(rounded(16), 16);
    assert_eq!(rounded(17), 32);
    assert_eq!(rounded(3072), 3072);
    assert_eq!(rounded(3073), 4096);
    assert_eq!(rounded(MAX_LARGE), MAX_LARGE);
    let p = real_page_size();
    assert_eq!(rounded(MAX_LARGE + 1), (MAX_LARGE + p) & !(p - 1));
}

#[test]
fn chunks_and_limit() {
    std::thread::spawn(|| {
        begin_request();
        force_limit(4 * CHUNK_SIZE);
        let s = state();
        assert_eq!(usage(true), CHUNK_SIZE);
        // Large blocks fill chunks; the fifth chunk crosses the limit.
        for _ in 0..4 {
            s.on_alloc(MAX_LARGE);
            assert!(!s.attention());
        }
        assert_eq!(usage(true), 4 * CHUNK_SIZE);
        s.on_alloc(PAGE_SIZE);
        assert!(s.attention());
        let oom = s.take_oom().unwrap();
        assert_eq!(
            oom,
            Oom::Limit {
                limit: 4 * CHUNK_SIZE,
                tried: CHUNK_SIZE
            }
        );
        assert!(oom
            .message()
            .starts_with("Allowed memory size of 8388608 bytes exhausted"));
        // Recorded once per request.
        s.on_alloc(MAX_LARGE);
        assert!(s.take_oom().is_none());
        s.oom_raised();
        assert_eq!(usage(true), 6 * CHUNK_SIZE);
        // Freed chunks stay cached until a lower limit needs them back;
        // the limit can't go below what is in use.
        s.on_free(MAX_LARGE);
        s.on_free(MAX_LARGE);
        s.on_free(PAGE_SIZE);
        assert_eq!(usage(true), 6 * CHUNK_SIZE);
        assert!(!set_limit(2 * CHUNK_SIZE));
        assert_eq!(usage(true), 6 * CHUNK_SIZE);
        assert!(set_limit(4 * CHUNK_SIZE));
        assert_eq!(usage(true), 3 * CHUNK_SIZE);
        s.reset_oom();
        assert!(!reserve(CHUNK_SIZE * 2));
        assert!(s.attention());
        end_request();
    })
    .join()
    .unwrap();
}

#[test]
fn reserve_reports_overflow_and_string_sizes() {
    std::thread::spawn(|| {
        begin_request();
        force_limit(16 * CHUNK_SIZE);
        assert!(reserve_str(1000));
        assert!(!reserve_safe(usize::MAX, 2, 0));
        assert_eq!(
            state().take_oom(),
            Some(Oom::Overflow {
                n: usize::MAX,
                size: 2,
                offset: 0
            })
        );
        assert_eq!(zstr_size(3145728), 3145760);
        end_request();
    })
    .join()
    .unwrap();
}

#[test]
fn huge_growth_and_hard_limit() {
    std::thread::spawn(|| {
        const M: usize = 1 << 20;
        begin_request();
        force_limit(16 * M);
        let s = state();
        // Growing a huge block checks and counts the growth only.
        s.on_alloc(8 * M);
        s.on_realloc(8 * M, 16 * M);
        assert_eq!(
            s.take_oom(),
            Some(Oom::Limit {
                limit: 16 * M,
                tried: 8 * M
            })
        );
        assert_eq!(usage(true), CHUNK_SIZE + 16 * M);
        s.on_realloc(16 * M, 4 * M);
        assert_eq!(usage(true), CHUNK_SIZE + 4 * M);
        s.reset_oom();
        // Below the hard limit (twice the limit) a non-fallible
        // allocation goes ahead; past it, it must not.
        assert!(alloc_check(12 * M));
        assert!(s.take_oom().is_some());
        assert!(!realloc_check(4 * M, 40 * M));
        assert_eq!(
            s.take_oom(),
            Some(Oom::Hard {
                limit: 32 * M,
                tried: 36 * M
            })
        );
        assert!(alloc_check(MAX_LARGE));
        end_request();
    })
    .join()
    .unwrap();
}

/// The fast-path mark keeps paged, huge, chunks and peak the same as plain
/// per-allocation bookkeeping, over random allocs, frees, reset_peak and
/// set_limit.
#[test]
fn mark_matches_reference_model() {
    std::thread::spawn(|| {
        struct Model {
            paged: usize,
            huge: usize,
            chunks: usize,
            peak: usize,
        }
        impl Model {
            fn alloc(&mut self, size: usize) {
                let r = rounded(size);
                if size <= MAX_LARGE {
                    self.paged += r;
                    if self.paged > self.chunks * MAX_LARGE {
                        self.chunks = chunks_for(self.paged);
                    }
                } else {
                    self.huge += r;
                }
                self.peak = self.peak.max(self.paged + self.huge);
            }
            fn free(&mut self, size: usize) {
                let r = rounded(size);
                if size <= MAX_LARGE {
                    self.paged -= r
                } else {
                    self.huge -= r
                }
            }
        }
        let mut seed: u64 = 0x9e3779b97f4a7c15;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for round in 0..200 {
            begin_request();
            force_limit(LIMIT_MAX);
            let s = state();
            let mut m = Model {
                paged: 0,
                huge: 0,
                chunks: 1,
                peak: 0,
            };
            let mut live: Vec<usize> = Vec::new();
            for _ in 0..3000 {
                let k = rnd() % 100;
                if k < 50 || live.is_empty() {
                    let size = match rnd() % 10 {
                        0 => 3073 + (rnd() as usize % (MAX_LARGE - 3073)),
                        1 if round % 3 == 0 => MAX_LARGE + 1 + (rnd() as usize % (8 << 20)),
                        _ => 1 + (rnd() as usize % 3072),
                    };
                    s.on_alloc(size);
                    m.alloc(size);
                    live.push(size);
                } else if k < 90 {
                    let i = rnd() as usize % live.len();
                    let size = live.swap_remove(i);
                    s.on_free(size);
                    m.free(size);
                } else if k < 95 {
                    reset_peak();
                    m.peak = m.paged + m.huge;
                } else {
                    // A lower limit gives cached chunks back.
                    let want = chunks_for(m.paged) * CHUNK_SIZE + m.huge;
                    if set_limit(want) {
                        m.chunks = chunks_for(m.paged);
                    }
                    force_limit(LIMIT_MAX);
                }
                assert_eq!(s.paged.get(), m.paged);
                assert_eq!(s.huge.get(), m.huge);
                assert_eq!(s.chunks.get(), m.chunks, "chunks");
                assert_eq!(s.peak.get(), m.peak, "peak");
            }
            end_request();
        }
    })
    .join()
    .unwrap();
}

#[test]
fn compiling_checks_the_hard_limit() {
    std::thread::spawn(|| {
        const M: usize = 1 << 20;
        begin_request();
        force_limit(8 * M);
        let s = state();
        // Outside compiling, a huge block past the hard limit only
        // records crossing the limit.
        s.on_alloc(20 * M);
        assert!(!hard_oom_pending());
        assert!(matches!(s.take_oom(), Some(Oom::Limit { .. })));
        s.on_free(20 * M);
        s.reset_oom();
        // While compiling it records the hard limit (16 MB here).
        compiling(|| s.on_alloc(20 * M));
        assert!(hard_oom_pending());
        assert_eq!(
            s.take_oom(),
            Some(Oom::Hard {
                limit: 16 * M,
                tried: rounded(20 * M)
            })
        );
        s.on_free(20 * M);
        assert!(!s.compiling.get());
        end_request();
    })
    .join()
    .unwrap();
}

const ALLOC: CountingAlloc = CountingAlloc;

fn layout(size: usize) -> Layout {
    Layout::from_size_align(size, 8).unwrap()
}

/// Run `f` as a request on a thread of its own.
fn request<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::spawn(|| {
        begin_request();
        force_limit(LIMIT_MAX);
        let r = f();
        end_request();
        r
    })
    .join()
    .unwrap()
}

unsafe fn fill(p: *mut u8, size: usize, tag: u8) {
    std::ptr::write_bytes(p, tag, size);
}

unsafe fn holds(p: *mut u8, size: usize, tag: u8) -> bool {
    std::slice::from_raw_parts(p, size)
        .iter()
        .all(|&b| b == tag)
}

#[test]
fn classes_cover_the_listed_sizes() {
    assert_eq!(class(layout(1)), Some(0));
    assert_eq!(class(layout(16)), Some(0));
    assert_eq!(class(layout(17)), Some(1));
    assert_eq!(class(layout(MAX_LISTED)), Some(CLASSES - 1));
    assert_eq!(class(layout(MAX_LISTED + 1)), None);
    assert_eq!(class(Layout::from_size_align(0, 1).unwrap()), None);
    let aligned = |a| Layout::from_size_align(64, a).unwrap();
    assert_eq!(class(aligned(16)), Some(3));
    assert_eq!(class(aligned(32)), None);
    for size in 1..=MAX_LISTED {
        let whole = class_layout(class(layout(size)).unwrap());
        assert_eq!(whole.size(), rounded(size));
    }
}

/// A freed block serves the next request of its class and no other, and is
/// not in use while it waits.
#[test]
fn freed_blocks_are_reused_within_their_class() {
    request(|| unsafe {
        let p = ALLOC.alloc(layout(40));
        assert_eq!(usage(false), 48);
        ALLOC.dealloc(p, layout(40));
        assert_eq!(usage(false), 0);
        let smaller = ALLOC.alloc(layout(32));
        let larger = ALLOC.alloc(layout(49));
        assert_ne!(smaller, p);
        assert_ne!(larger, p);
        // The whole class fits the block, whatever size it had first.
        let q = ALLOC.alloc(layout(48));
        assert_eq!(q, p);
        fill(q, 48, 7);
        assert_eq!(usage(false), 32 + 64 + 48);
        assert_eq!(peak_usage(false), 32 + 64 + 48);
        ALLOC.dealloc(q, layout(48));
        ALLOC.dealloc(smaller, layout(32));
        ALLOC.dealloc(larger, layout(49));
        assert_eq!(usage(false), 0);
    });
}

#[test]
fn zeroed_blocks_are_zero_after_reuse() {
    request(|| unsafe {
        for size in [1, 8, 16, 100, 1000, 1024, 1025, 5000] {
            let p = ALLOC.alloc(layout(size));
            fill(p, size, 0xff);
            ALLOC.dealloc(p, layout(size));
            let q = ALLOC.alloc_zeroed(layout(size));
            assert!(holds(q, size, 0), "{size}");
            assert_eq!(usage(false), rounded(size));
            ALLOC.dealloc(q, layout(size));
        }
    });
}

#[test]
fn realloc_keeps_the_bytes_in_and_across_classes() {
    request(|| unsafe {
        let sizes = [1, 16, 17, 30, 32, 48, 500, 1024, 1025, 4000, 1 << 20];
        // With the lists empty, then with a block waiting in each class.
        for warm in [false, true] {
            for old in sizes {
                for new in sizes {
                    if warm {
                        for size in sizes {
                            let p = ALLOC.alloc(layout(size));
                            fill(p, size, 0xee);
                            ALLOC.dealloc(p, layout(size));
                        }
                    }
                    let p = ALLOC.alloc(layout(old));
                    fill(p, old, 0x5a);
                    let q = ALLOC.realloc(p, layout(old), new);
                    assert!(holds(q, old.min(new), 0x5a), "{old} to {new}");
                    fill(q, new, 0xa5);
                    if old <= MAX_LISTED && new <= MAX_LISTED && rounded(old) == rounded(new) {
                        assert_eq!(p, q);
                    }
                    assert_eq!(usage(false), rounded(new), "{old} to {new}");
                    ALLOC.dealloc(q, layout(new));
                    assert_eq!(usage(false), 0);
                }
            }
        }
    });
}

#[test]
fn huge_blocks_grow_shrink_and_move() {
    // SAFETY: each block is used and freed with the layout it has.
    unsafe {
        let sizes = [
            100,
            HUGE - 1,
            HUGE,
            HUGE + 1,
            3 * HUGE + 5,
            64 * HUGE,
            2 * HUGE,
            HUGE,
            5000,
            2 * HUGE,
            HUGE - 16,
            40,
        ];
        let mut l = layout(sizes[0]);
        let mut p = CountingAlloc.alloc(l);
        fill(p, l.size(), 7);
        for size in sizes {
            // (Keeps the pages after the block taken every other time.)
            let next = CountingAlloc.alloc_zeroed(layout(HUGE));
            assert!(holds(next, HUGE, 0));
            p = CountingAlloc.realloc(p, l, size);
            assert!(!p.is_null());
            assert!(holds(p, l.size().min(size), 7), "{size}");
            fill(next, HUGE, 9);
            l = layout(size);
            fill(p, size, 7);
            assert!(holds(next, HUGE, 9));
            CountingAlloc.dealloc(next, layout(HUGE));
        }
        CountingAlloc.dealloc(p, l);
        assert!(CountingAlloc
            .alloc(layout(isize::MAX as usize - 100))
            .is_null());
    }
}

/// Freed mapped blocks serve the next ones of about their size, up to
/// [`KEEP_MAPPED`] bytes and until the request ends.
#[test]
fn freed_huge_blocks_are_reused() {
    if !MAPS_HUGE {
        return;
    }
    request(|| {
        let kept = || {
            let slots = state().free_mapped.get();
            slots.iter().map(|&(_, n)| n).collect::<Vec<_>>()
        };
        // SAFETY: each block is used and freed with the layout it has.
        unsafe {
            let p = ALLOC.alloc(layout(2 * HUGE));
            fill(p, 2 * HUGE, 7);
            ALLOC.dealloc(p, layout(2 * HUGE));
            assert_eq!(kept(), [2 * HUGE, 0, 0, 0]);
            // Too small for it.
            let q = ALLOC.alloc(layout(HUGE));
            assert_eq!(kept(), [2 * HUGE, 0, 0, 0]);
            // Cut to its pages, and zero when that is asked for.
            let r = ALLOC.alloc_zeroed(layout(2 * HUGE - 100_000));
            assert_eq!(r, p);
            assert!(holds(r, 2 * HUGE - 100_000, 0));
            assert_eq!(kept(), [0; 4]);
            ALLOC.dealloc(r, layout(2 * HUGE - 100_000));
            ALLOC.dealloc(q, layout(HUGE));
            assert_eq!(kept()[0], HUGE);
            // The oldest ones make room.
            let big = ALLOC.alloc(layout(KEEP_MAPPED - HUGE));
            ALLOC.dealloc(big, layout(KEEP_MAPPED - HUGE));
            assert_eq!(kept(), [KEEP_MAPPED - HUGE, HUGE, 0, 0]);
            let more = ALLOC.alloc(layout(KEEP_MAPPED + 1));
            ALLOC.dealloc(more, layout(KEEP_MAPPED + 1));
            assert_eq!(kept(), [KEEP_MAPPED - HUGE, HUGE, 0, 0]);
            end_request();
            assert_eq!(kept(), [0; 4]);
            begin_request();
        }
    });
}

/// Random blocks of all sizes and alignments never overlap, and the
/// counters are the ones the calls alone give.
#[test]
fn random_blocks_keep_their_bytes_and_counts() {
    request(|| unsafe {
        let mut seed: u64 = 0x2545f4914f6cdd1d;
        let mut rnd = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize % n
        };
        let mut live: Vec<(*mut u8, Layout, u8)> = Vec::new();
        let (mut used, mut peak) = (0, 0);
        for i in 0..200_000 {
            let size = 1 + rnd(if i % 10 == 0 { 3000 } else { 1100 });
            let tag = i as u8;
            match rnd(if live.len() > 2000 { 16 } else { 10 }) {
                0..=4 => {
                    let l = Layout::from_size_align(size, 1 << rnd(7)).unwrap();
                    let p = if i % 3 == 0 {
                        let p = ALLOC.alloc_zeroed(l);
                        assert!(holds(p, size, 0));
                        p
                    } else {
                        ALLOC.alloc(l)
                    };
                    assert_eq!(p as usize % l.align(), 0);
                    fill(p, size, tag);
                    used += rounded(size);
                    live.push((p, l, tag));
                }
                5 if !live.is_empty() => {
                    let i = rnd(live.len());
                    let (p, l, old) = live[i];
                    let q = ALLOC.realloc(p, l, size);
                    assert!(holds(q, size.min(l.size()), old));
                    fill(q, size, tag);
                    used = used - rounded(l.size()) + rounded(size);
                    live[i] = (q, Layout::from_size_align(size, l.align()).unwrap(), tag);
                }
                _ if !live.is_empty() => {
                    let (p, l, tag) = live.swap_remove(rnd(live.len()));
                    assert!(holds(p, l.size(), tag));
                    ALLOC.dealloc(p, l);
                    used -= rounded(l.size());
                }
                _ => {}
            }
            peak = peak.max(used);
            assert_eq!((usage(false), peak_usage(false)), (used, peak));
        }
        for (p, l, tag) in live {
            assert!(holds(p, l.size(), tag));
            ALLOC.dealloc(p, l);
        }
        assert_eq!(usage(false), 0);
    });
}

/// A block joins the lists of the thread that frees it, or goes back to the
/// system from a thread without lists.
#[test]
fn blocks_are_freed_on_another_thread() {
    struct Sent(*mut u8);
    // SAFETY: the block has one owner at a time.
    unsafe impl Send for Sent {}
    let blocks = |tag: u8| {
        request(move || unsafe {
            (1..=1100)
                .map(|size| {
                    let p = ALLOC.alloc(layout(size));
                    fill(p, size, tag);
                    Sent(p)
                })
                .collect::<Vec<_>>()
        })
    };
    let sent = blocks(1);
    request(move || unsafe {
        for (i, p) in sent.into_iter().enumerate() {
            assert!(holds(p.0, i + 1, 1));
            ALLOC.dealloc(p.0, layout(i + 1));
            assert_eq!(usage(false), 0);
            if i < MAX_LISTED {
                let q = ALLOC.alloc(layout(i + 1));
                assert_eq!(q, p.0);
                ALLOC.dealloc(q, layout(i + 1));
            }
        }
    });
    let sent = blocks(2);
    std::thread::spawn(move || unsafe {
        for (i, p) in sent.into_iter().enumerate() {
            assert!(holds(p.0, i + 1, 2));
            ALLOC.dealloc(p.0, layout(i + 1));
        }
        assert_eq!(state().listed(), 0);
    })
    .join()
    .unwrap();
}

/// Allocate `n` blocks of `size` bytes, then free them all.
unsafe fn churn(n: usize, size: usize) {
    let blocks: Vec<_> = (0..n)
        .map(|_| {
            let p = ALLOC.alloc(layout(size));
            fill(p, size, 1);
            p
        })
        .collect();
    for p in blocks {
        ALLOC.dealloc(p, layout(size));
    }
}

#[test]
fn lists_are_bounded_and_trimmed_after_a_request() {
    request(|| unsafe {
        for c in 0..CLASSES {
            churn(bin_room(c) + 100, (c + 1) * 16);
            assert_eq!(state().bins[c].room.get(), 0);
        }
        let full = state().listed();
        assert!(full > KEEP && full <= CLASSES * BIN_BYTES);
        assert_eq!(usage(false), 0);
        end_request();
        let kept = state().listed();
        assert!(kept > KEEP / 2 && kept <= KEEP + CLASSES * MAX_LISTED);
        // The lists stay open for the next request.
        begin_request();
        assert_eq!(state().listed(), kept);
        churn(10, 64);
        assert_eq!(state().listed(), kept);
    });
}

/// The engine is dropped after `end_request`: what it frees then must not
/// fill the lists again, and paused counting does not look like that.
#[test]
fn lists_stay_trimmed_between_requests() {
    request(|| unsafe {
        let blocks = |c: usize| -> Vec<_> {
            (0..bin_room(c))
                .map(|_| (ALLOC.alloc(layout((c + 1) * 16)), layout((c + 1) * 16)))
                .collect()
        };
        for _ in 0..2 {
            let live: Vec<_> = (0..CLASSES).flat_map(blocks).collect();
            end_request();
            for (p, l) in live {
                ALLOC.dealloc(p, l);
            }
            let kept = state().listed();
            assert!(kept > KEEP / 2 && kept <= KEEP, "{kept}");
            assert_eq!(state().idle_room.get(), KEEP - kept);
            // Compiling before the next request reuses what is there.
            churn(1000, 64);
            let p = ALLOC.alloc(layout(64));
            let p = ALLOC.realloc(p, layout(64), 128);
            ALLOC.dealloc(p, layout(128));
            assert_eq!(state().idle_room.get(), KEEP - state().listed());
            begin_request();
            force_limit(LIMIT_MAX);
        }
        for c in 0..CLASSES {
            let live = blocks(c);
            uncounted(|| live.into_iter().for_each(|(p, l)| ALLOC.dealloc(p, l)));
            assert_eq!(state().bins[c].room.get(), 0);
        }
    });
}

fn max_rss() -> usize {
    // SAFETY: getrusage fills the zeroed struct.
    let max = unsafe {
        let mut r: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::getrusage(libc::RUSAGE_SELF, &mut r), 0);
        r.ru_maxrss as usize
    };
    if cfg!(target_os = "macos") {
        max
    } else {
        max * 1024
    }
}

/// Threads that end give their lists back, also what other thread-locals
/// free after the lists are closed.
#[test]
fn short_threads_do_not_leak() {
    struct Late(Cell<*mut u8>);
    impl Drop for Late {
        fn drop(&mut self) {
            unsafe {
                let s = state();
                ALLOC.dealloc(self.0.get(), layout(64));
                let p = ALLOC.alloc(layout(64));
                fill(p, 64, 3);
                let p = ALLOC.realloc(p, layout(64), 200);
                ALLOC.dealloc(p, layout(200));
                // Destructors run in no fixed order: either the lists are
                // still open, or nothing may enter them.
                assert!(s.bins[3].room.get() > 0 || s.listed() == 0);
            }
        }
    }
    thread_local! {
        static BEFORE: Late = const { Late(Cell::new(std::ptr::null_mut())) };
        static AFTER: Late = const { Late(Cell::new(std::ptr::null_mut())) };
    }
    let run = |threads: usize| {
        for _ in 0..threads {
            std::thread::spawn(|| unsafe {
                BEFORE.with(|b| b.0.set(ALLOC.alloc(layout(64))));
                begin_request();
                AFTER.with(|b| b.0.set(ALLOC.alloc(layout(64))));
                churn(200_000 / 64, 64);
                churn(200_000 / 512, 512);
                assert!(state().listed() > 300_000);
                end_request();
            })
            .join()
            .unwrap();
        }
    };
    run(20);
    let before = max_rss();
    run(1000);
    // Kept lists would add 400 MB.
    let grown = max_rss() - before;
    assert!(grown < 200 << 20, "{grown}");
}
