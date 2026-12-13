//! User address space management and user-space memory access.

mod access;
mod aspace;
mod io;
mod loader;

pub use self::{access::*, aspace::*, io::*, loader::*};

/// ESP32-S31 vendor SBI cache extension (0x09000612, function 4).
///
/// Writes back the D-cache and invalidates the I-cache of the calling hart for
/// the range (`size == 0` selects the whole cache). The S31 I-cache refills
/// from PSRAM and `fence.i` does not invalidate it.
///
/// Two harts may fault on executable pages at the same time, so the ecall is
/// serialized here: the cache engine is a single shared block, and the
/// firmware lock around it lives in memory the two harts do not share.
#[cfg(feature = "esp32s31")]
pub fn s31_icache_sync(paddr: usize, size: usize) {
    static CACHE_LOCK: kspin::SpinNoIrq<()> = kspin::SpinNoIrq::new(());

    let _guard = CACHE_LOCK.lock();
    unsafe {
        core::arch::asm!(
            "ecall",
            in("a7") 0x0900_0612usize,
            in("a6") 4usize,
            in("a0") paddr,
            in("a1") size,
            lateout("a0") _,
            lateout("a1") _,
            lateout("a2") _,
            lateout("a3") _,
            lateout("a4") _,
            lateout("a5") _,
        );
    }
}

/// Cross-hart I-cache coherence for freshly filled executable pages.
///
/// The vendor cache extension only acts on the calling hart, while user pages
/// come from a shared page cache whose physical pages are reused. A hart that
/// executed the same physical page earlier can still hold stale instruction
/// lines, and it will not fault again because the mapping is already valid.
/// The hart that fills a page syncs it locally and publishes the page to the
/// other hart, which syncs exactly those pages before it runs user code again.
///
/// Only 4 KiB page syncs are used: whole-cache write-back/invalidate is not
/// used because the engine can lose parts of a large range.
#[cfg(feature = "esp32s31")]
mod exec_pages {
    use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

    use axconfig::plat::MAX_CPU_NUM;

    use super::s31_icache_sync;

    const SLOTS: usize = 1024;

    struct Ring {
        head: AtomicU32,
        tail: AtomicU32,
        lost: AtomicBool,
        pages: [AtomicUsize; SLOTS],
    }

    impl Ring {
        const fn new() -> Self {
            Self {
                head: AtomicU32::new(0),
                tail: AtomicU32::new(0),
                lost: AtomicBool::new(false),
                pages: [const { AtomicUsize::new(0) }; SLOTS],
            }
        }
    }

    /// One single-producer/single-consumer ring per publishing CPU.
    static RINGS: [Ring; MAX_CPU_NUM] = [const { Ring::new() }; MAX_CPU_NUM];

    fn cpu_index() -> usize {
        let cpu = axhal::percpu::this_cpu_id();
        debug_assert!(cpu < MAX_CPU_NUM);
        cpu % MAX_CPU_NUM
    }

    /// Sync a freshly filled executable page on this hart and hand it to the
    /// other hart.
    pub fn publish(paddr: usize) {
        s31_icache_sync(paddr & !0xfff, 0x1000);

        let me = cpu_index();
        let ring = &RINGS[me];
        let head = ring.head.load(Ordering::Relaxed);
        let tail = ring.tail.load(Ordering::Acquire);
        if head.wrapping_sub(tail) as usize >= SLOTS {
            ring.lost.store(true, Ordering::Relaxed);
        } else {
            ring.pages[(head as usize) % SLOTS].store(paddr, Ordering::Relaxed);
        }
        ring.head.store(head.wrapping_add(1), Ordering::Release);
    }

    /// Sync pages published by the other harts before entering user space.
    pub fn drain() {
        let me = cpu_index();
        for (i, ring) in RINGS.iter().enumerate() {
            if i == me {
                continue;
            }
            let head = ring.head.load(Ordering::Acquire);
            let mut tail = ring.tail.load(Ordering::Relaxed);
            while tail != head {
                let paddr = ring.pages[(tail as usize) % SLOTS].load(Ordering::Relaxed);
                s31_icache_sync(paddr & !0xfff, 0x1000);
                tail = tail.wrapping_add(1);
            }
            ring.tail.store(tail, Ordering::Release);
            if ring.lost.swap(false, Ordering::Relaxed) {
                warn!("s31: exec page sync ring overflowed, a page may stay stale");
            }
        }
    }
}

#[cfg(feature = "esp32s31")]
pub use exec_pages::{drain as sync_exec_pages_from_other_cpus, publish as publish_exec_page};
