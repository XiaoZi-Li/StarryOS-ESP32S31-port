//! User address space management and user-space memory access.

mod access;
mod aspace;
mod io;
mod loader;

pub use self::{access::*, aspace::*, io::*, loader::*};

/// ESP32-S31 vendor SBI cache extension (0x09000612, function 4).
///
/// Writes back the D-cache and invalidates the hart's I-cache for the range
/// (`size == 0` selects the whole cache). The S31 I-cache refills from PSRAM
/// and `fence.i` does not invalidate it.
#[cfg(feature = "esp32s31")]
#[inline]
pub fn s31_icache_sync(paddr: usize, size: usize) {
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
