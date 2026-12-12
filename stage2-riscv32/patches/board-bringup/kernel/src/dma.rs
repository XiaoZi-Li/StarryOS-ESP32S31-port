//! ESP32-S31 DMA memory and cache maintenance.
//!
//! The S31 is a non-coherent platform: no bus master snoops the D-cache, the
//! hart has no Zicbom extension, and Sv32 page tables have no cacheability
//! bits. Only PSRAM (`0x5000_0000`) is cached; internal SRAM is not. Every DMA
//! driver therefore has to use one of the two mechanisms below.
//!
//! * [`alloc_coherent`] hands out memory from the internal-SRAM DMA pool at
//!   `0x2F04_0000`. The stock loader keeps that range free (Linux reserves it
//!   as its `shared-dma-pool`), the CPU accesses it without the data cache, so
//!   descriptors and small control blocks need no maintenance at all.
//! * [`cache_wback`], [`cache_inv`] and [`cache_wback_inv`] drive the cache
//!   controller's sync engine for buffers in PSRAM. Its registers are global
//!   and only M-mode may program them, so OpenSBI exposes the three
//!   operations as vendor SBI extension `0x0900_0612` (functions 1..3).
//!   [`cache_ops_available`] reports whether the running firmware has it.
//!
//! PSRAM buffers used with the cache calls must be [`CACHE_LINE_SIZE`]
//! aligned, otherwise a sync also touches the neighbour allocation that shares
//! the last cache line.

use core::sync::atomic::{AtomicU8, Ordering};

use axerrno::{AxError, AxResult};
use axhal::mem::{pa, phys_to_virt, virt_to_phys};
use axsync::spin::SpinNoIrq;

/// Cache line of both L1 caches.
pub const CACHE_LINE_SIZE: usize = 64;

/// Limit cache maintenance to kernel-managed RAM, excluding OpenSBI.
pub const PSRAM_BASE: usize = axconfig::plat::PHYS_MEMORY_BASE;
pub const PSRAM_SIZE: usize = axconfig::plat::PHYS_MEMORY_SIZE;

/// Internal-SRAM DMA pool. Same range as the `shared-dma-pool` of the Linux
/// device tree, and the loader's radio firmware never touches it.
const SRAM_DMA_PADDR: usize = 0x2F04_0000;
const SRAM_DMA_SIZE: usize = 0xE000;

const SBI_EXT_CACHE: usize = 0x0900_0612;
const SBI_CACHE_INV: usize = 1;
const SBI_CACHE_WBACK: usize = 2;
const SBI_CACHE_WBACK_INV: usize = 3;

const SBI_EXT_BASE: usize = 0x10;
const SBI_FID_PROBE_EXT: usize = 3;

/// A physically contiguous buffer the device can reach.
pub struct DmaBuf {
    /// Address the device programs into its descriptor.
    pub paddr: usize,
    /// Address the CPU uses.
    pub vaddr: usize,
    pub size: usize,
}

impl DmaBuf {
    /// # Safety
    ///
    /// The caller must hold exclusive ownership, including against devices.
    pub unsafe fn as_mut_slice(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.vaddr as *mut u8, self.size) }
    }
}

struct Pool {
    next: usize,
    end: usize,
}

static POOL: SpinNoIrq<Pool> = SpinNoIrq::new(Pool {
    next: SRAM_DMA_PADDR,
    end: SRAM_DMA_PADDR + SRAM_DMA_SIZE,
});

/// Allocate a permanent device buffer in coherent SRAM. Alignment must be
/// a power of two. Reserve descriptors and payloads together when probing.
pub fn alloc_coherent(size: usize, align: usize) -> Option<DmaBuf> {
    if size == 0 || !align.is_power_of_two() {
        return None;
    }
    let align = align.max(4);
    let mut pool = POOL.lock();
    let start = pool.next.checked_add(align - 1)? & !(align - 1);
    let end = start.checked_add(size)?;
    if end > pool.end {
        return None;
    }
    pool.next = end;
    drop(pool);
    let vaddr = phys_to_virt(pa!(start)).as_usize();
    // SRAM keeps whatever the loader left there.
    unsafe { core::ptr::write_bytes(vaddr as *mut u8, 0, size) };
    Some(DmaBuf {
        paddr: start,
        vaddr,
        size,
    })
}

/// Order payloads, descriptor ownership and device MMIO on both sides
/// of a DMA transfer, including when the buffers are uncached.
#[inline]
pub fn dma_fence() {
    unsafe { core::arch::asm!("fence iorw, iorw", options(nostack)) }
}

/// `sbi_ecall`, with the SBI return convention: `a0` is the error code and
/// `a1` the value.
#[inline]
fn sbi_call(eid: usize, fid: usize, arg0: usize, arg1: usize) -> (usize, usize) {
    let (err, val);
    unsafe {
        core::arch::asm!(
            "ecall",
            inlateout("a0") arg0 => err,
            inlateout("a1") arg1 => val,
            in("a6") fid,
            in("a7") eid,
            options(nostack),
        );
    }
    (err, val)
}

/// Probe cache state: 0 = unknown, 1 = available, 2 = missing.
static CACHE_OPS: AtomicU8 = AtomicU8::new(0);

/// Whether the firmware implements the cache-maintenance SBI extension.
pub fn cache_ops_available() -> bool {
    match CACHE_OPS.load(Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let (err, val) = sbi_call(SBI_EXT_BASE, SBI_FID_PROBE_EXT, SBI_EXT_CACHE, 0);
            let ok = err == 0 && val != 0;
            CACHE_OPS.store(if ok { 1 } else { 2 }, Ordering::Relaxed);
            ok
        }
    }
}

fn sync_range(paddr: usize, size: usize, fid: usize) -> AxResult {
    if size == 0 {
        return Ok(());
    }
    let end = paddr.checked_add(size).ok_or(AxError::InvalidInput)?;
    if paddr >= SRAM_DMA_PADDR && end <= SRAM_DMA_PADDR + SRAM_DMA_SIZE {
        dma_fence();
        return Ok(());
    }
    // Reject partial cache lines: an invalidate could discard a neighbour's
    // dirty bytes. Pass the aligned allocation size, not the frame length.
    if paddr < PSRAM_BASE
        || end > PSRAM_BASE + PSRAM_SIZE
        || (paddr | size) & (CACHE_LINE_SIZE - 1) != 0
    {
        return Err(AxError::InvalidInput);
    }
    if !cache_ops_available() {
        return Err(AxError::Unsupported);
    }
    // OpenSBI serialises the engine and repeats write-backs for the erratum.
    dma_fence();
    let (err, _) = sbi_call(SBI_EXT_CACHE, fid, paddr, size);
    dma_fence();
    if err != 0 {
        return Err(AxError::Io);
    }
    Ok(())
}

/// Writes dirty cache lines of a PSRAM range back to memory (CPU wrote, device
/// will read).
pub fn cache_wback(paddr: usize, size: usize) -> AxResult {
    sync_range(paddr, size, SBI_CACHE_WBACK)
}

/// Invalidates cache lines of a PSRAM range (device wrote, CPU will read).
pub fn cache_inv(paddr: usize, size: usize) -> AxResult {
    sync_range(paddr, size, SBI_CACHE_INV)
}

/// Clean and invalidate before handing a bidirectional buffer to DMA.
pub fn cache_wback_inv(paddr: usize, size: usize) -> AxResult {
    sync_range(paddr, size, SBI_CACHE_WBACK_INV)
}

/// Exercise all three SBI operations on one private, whole PSRAM cache line.
/// The field starts at offset zero and occupies the entire aligned object,
/// so invalidation cannot discard a neighbouring stack variable.
pub(crate) fn cache_selftest() -> AxResult {
    #[repr(C, align(64))]
    struct TestLine([u8; CACHE_LINE_SIZE]);

    let mut line = TestLine([0x5a; CACHE_LINE_SIZE]);
    let ptr = core::ptr::addr_of_mut!(line.0);
    let paddr = virt_to_phys((ptr as usize).into()).as_usize();
    if !(PSRAM_BASE..PSRAM_BASE + PSRAM_SIZE).contains(&paddr) {
        return Err(AxError::InvalidInput);
    }

    cache_wback(paddr, CACHE_LINE_SIZE)?;
    cache_inv(paddr, CACHE_LINE_SIZE)?;
    // Force actual reloads after the cache controller has completed each op.
    if unsafe { ptr.read_volatile() } != [0x5a; CACHE_LINE_SIZE] {
        return Err(AxError::Io);
    }
    unsafe { ptr.write_volatile([0xa5; CACHE_LINE_SIZE]) };
    cache_wback_inv(paddr, CACHE_LINE_SIZE)?;
    if unsafe { ptr.read_volatile() } != [0xa5; CACHE_LINE_SIZE] {
        return Err(AxError::Io);
    }
    Ok(())
}
