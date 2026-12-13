//! Per-CPU interrupt state samples for the stage-3 stall diagnosis.
//!
//! Recorded inside the platform timer handler (once per forwarded tick) so a
//! frozen CPU leaves behind its last known CLIC enable bits and SIE state.

use core::sync::atomic::{AtomicU32, Ordering};

/// Ticks handled per CPU.
pub static TICKS: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
/// Ticks pulsed to the secondary CPU by the boot hart.
pub static TICK_PULSES: AtomicU32 = AtomicU32::new(0);
/// Last sampled `(sie << 8) | (clic16_ie << 4) | clic17_ie` per CPU.
pub static IRQ_STATE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

#[inline]
pub fn note_tick(cpu: usize) {
    if cpu < 2 {
        TICKS[cpu].fetch_add(1, Ordering::Relaxed);
    }
}

#[inline]
pub fn note_pulse() {
    TICK_PULSES.fetch_add(1, Ordering::Relaxed);
}

#[inline]
pub fn note_irq_state(cpu: usize, sie: bool, ie16: bool, ie17: bool) {
    if cpu < 2 {
        let v = ((sie as u32) << 8) | ((ie16 as u32) << 4) | (ie17 as u32);
        IRQ_STATE[cpu].store(v, Ordering::Relaxed);
    }
}
