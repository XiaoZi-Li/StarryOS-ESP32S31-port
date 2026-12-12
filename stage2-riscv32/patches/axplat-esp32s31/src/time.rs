use riscv::register::time;

use axplat::time::TimeIf;

// At 320 MHz, eight ticks are exactly 25 ns. Avoid multiplying uptime
// by 1e9, which would wrap after about 57.6 seconds.
const _: () = assert!(crate::config::devices::TIMER_FREQUENCY == 320_000_000);

pub(super) fn init_early() {}

pub(super) fn init_percpu() {
    #[cfg(feature = "irq")]
    if axplat::percpu::this_cpu_id() == 0 {
        sbi_rt::set_timer(0);
    }
}

struct TimeIfImpl;

#[impl_plat_interface]
impl TimeIf for TimeIfImpl {
    /// Returns the current clock time in hardware ticks.
    fn current_ticks() -> u64 {
        time::read64()
    }

    /// Converts hardware ticks to nanoseconds.
    fn ticks_to_nanos(ticks: u64) -> u64 {
        (ticks / 8) * 25 + (ticks % 8) * 25 / 8
    }

    /// Converts nanoseconds to hardware ticks.
    fn nanos_to_ticks(nanos: u64) -> u64 {
        (nanos / 25) * 8 + (nanos % 25) * 8 / 25
    }

    /// Return epoch offset in nanoseconds (wall time offset to monotonic clock start).
    fn epochoffset_nanos() -> u64 {
        0
    }

    /// Returns the IRQ number for the timer interrupt.
    #[cfg(feature = "irq")]
    fn irq_num() -> usize {
        crate::config::devices::TIMER_IRQ
    }

    /// Set a one-shot timer.
    ///
    /// A timer interrupt will be triggered at the specified monotonic time deadline (in nanoseconds).
    #[cfg(feature = "irq")]
    fn set_oneshot_timer(deadline_ns: u64) {
        // CPU 1 receives the periodic tick via the interrupt matrix.
        if axplat::percpu::this_cpu_id() == 0 {
            sbi_rt::set_timer(Self::nanos_to_ticks(deadline_ns));
        }
    }
}
