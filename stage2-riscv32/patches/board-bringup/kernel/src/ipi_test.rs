//! Exercise the ordinary inter-processor interrupts on both CPUs during boot.

use core::sync::atomic::{AtomicUsize, Ordering};

use axhal::irq::{self, IPI_IRQ, IpiTarget};
use axhal::time::monotonic_time_nanos;

const ROUNDS: usize = 64;
const TIMEOUT_NS: u64 = 500_000_000;
static REQUESTS: AtomicUsize = AtomicUsize::new(0);
static REPLIES: AtomicUsize = AtomicUsize::new(0);

fn on_ipi() {
    if axhal::percpu::this_cpu_id() == 1 {
        REQUESTS.fetch_add(1, Ordering::Release);
        irq::send_ipi(IPI_IRQ, IpiTarget::Other { cpu_id: 0 });
    } else {
        REPLIES.fetch_add(1, Ordering::Release);
    }
}

/// Run once on the boot CPU after both CPUs have enabled interrupts.
pub fn test_ipi() {
    if axhal::cpu_num() != 2 {
        return;
    }
    // An application using axipi already owns this interrupt.
    if !irq::register(IPI_IRQ, on_ipi) {
        axhal::console::write_bytes(b"[s31-ipi] skipped: handler in use\r\n");
        return;
    }

    // HP_SYS uses level interrupts. Keep only one request outstanding so that
    // consecutive writes to a pending slot cannot merge into a single IRQ.
    let start = monotonic_time_nanos();
    'rounds: for round in 1..=ROUNDS {
        irq::send_ipi(IPI_IRQ, IpiTarget::Other { cpu_id: 1 });
        while REPLIES.load(Ordering::Acquire) < round {
            if monotonic_time_nanos() - start >= TIMEOUT_NS {
                break 'rounds;
            }
            core::hint::spin_loop();
        }
    }
    let _ = irq::unregister(IPI_IRQ);
    let requests = REQUESTS.load(Ordering::Acquire);
    let replies = REPLIES.load(Ordering::Acquire);
    let status = if requests == ROUNDS && replies == ROUNDS {
        "PASS"
    } else {
        "FAIL"
    };
    let message = alloc::format!(
        "[s31-ipi] {status} cpu0->cpu1={requests} cpu1->cpu0={replies} expected={ROUNDS}\r\n"
    );
    axhal::console::write_bytes(message.as_bytes());
}
