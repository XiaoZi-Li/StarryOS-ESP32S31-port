use core::sync::atomic::{AtomicPtr, Ordering};

use axplat::irq::{HandlerTable, IpiTarget, IrqHandler, IrqIf};
use axplat::mem::{pa, phys_to_virt};

use crate::config::devices::{EMAC_IRQ, UART_IRQ};

/// `Interrupt` bit in `scause`.
///
/// In CLIC mode the cause also carries the CLIC level in bits [30:12]; axcpu
/// masks those bits before dispatching, so the value seen here is
/// `INT_BIT | clic_id`.
pub(super) const INTC_IRQ_BASE: usize = 1 << (usize::BITS - 1);

/// S-mode software interrupt: CLIC input 1 does not arbitrate on this
/// revision, so the kernel IPI uses external input 16 as Linux does.
const IPI_CLIC_ID: usize = 16;

// HP_SYS slots 0 and 1 deliver IPIs to physical hart 0 and 1 respectively.
// Slot 2 is a level interrupt routed only to the secondary (hart 0).
const CPU_FROM_CPU_SOURCE: usize = 65;
const CPU_FROM_CPU_REG: usize = 0x2058_6010;
const TICK_SLOT: usize = 2;
const TICK_CLIC_ID: usize = 17;

/// S-mode timer interrupt is CLIC input 5.
pub(super) const S_TIMER: usize = INTC_IRQ_BASE + 5;

/// First external CLIC input.
const EXT_IRQ_BASE: usize = 16;
/// Number of CLIC inputs (16 local + 32 external).
const CLIC_NR_IRQS: usize = 48;

/// S-mode CLIC window. Per-interrupt registers start at +0x1000.
const CLIC_PADDR: usize = 0x10a0_0000;
const CLIC_CTRL_OFFSET: usize = 0x1000;
const CLIC_INT_STRIDE: usize = 4;
const CLIC_INT_IP: usize = 0;
const CLIC_INT_IE: usize = 1;
const CLIC_INT_ATTR: usize = 2;
const CLIC_INT_CTL: usize = 3;
const CLIC_ATTR_MODE_S: u8 = 0x40;
const CLIC_ATTR_TRIG_LEVEL: u8 = 0x00;
const CLIC_CTL_MAX: u8 = 0xe0;

/// Interrupt matrix blocks, one per hart, `0x800` apart: hart 1 is at
/// `0x2058_5800`, hart 0 at `0x2058_5000`.
const INTMATRIX_PADDR: usize = 0x2058_5000;
const INTMATRIX_MAP_MASK: u32 = 0x3f;
const INTMATRIX_PASS_LEVEL: u32 = 0x300;
/// UART0 source in the interrupt matrix (CLIC ID 32).
const UART_INTMATRIX_SOURCE: usize = 9;
/// ETS_SBD_INTR_SOURCE, routed as a high-level input in esp32s31.dtsi.
const EMAC_INTMATRIX_SOURCE: usize = 98;

static TIMER_HANDLER: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

static IPI_HANDLER: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

static IRQ_HANDLER_TABLE: HandlerTable<CLIC_NR_IRQS> = HandlerTable::new();

#[inline]
fn hartid() -> usize {
    // Only two harts: the loader starts hart 1 as CPU 0, OpenSBI adds hart 0
    // as CPU 1.
    1 - axplat::percpu::this_cpu_id()
}

#[inline]
fn clic_base() -> usize {
    // The low window is local on both harts. +0x10000 is the peer.
    phys_to_virt(pa!(CLIC_PADDR)).as_usize() + CLIC_CTRL_OFFSET
}

fn clic_readb(id: usize, byte_off: usize) -> u8 {
    unsafe {
        core::ptr::read_volatile((clic_base() + id * CLIC_INT_STRIDE + byte_off) as *const u8)
    }
}

fn clic_writeb(id: usize, byte_off: usize, value: u8) {
    unsafe {
        core::ptr::write_volatile(
            (clic_base() + id * CLIC_INT_STRIDE + byte_off) as *mut u8,
            value,
        )
    }
}

fn route_source(source: usize, id: usize) {
    let addr = INTMATRIX_PADDR + hartid() * 0x800 + source * 4;
    let reg = phys_to_virt(pa!(addr)).as_usize() as *mut u32;
    unsafe {
        let value = core::ptr::read_volatile(reg);
        let value = (value & !(INTMATRIX_MAP_MASK | INTMATRIX_PASS_LEVEL))
            | (id as u32 & INTMATRIX_MAP_MASK)
            | 0x100;
        core::ptr::write_volatile(reg, value);
    }
}

fn set_cpu_interrupt(slot: usize, pending: bool) {
    let addr = CPU_FROM_CPU_REG + slot * 4;
    let reg = phys_to_virt(pa!(addr)).as_usize() as *mut u32;
    // A release store to shared RAM alone does not order the HP_SYS MMIO
    // doorbell. Publish work before sending, and acknowledge before draining.
    unsafe {
        if pending {
            core::arch::asm!("fence iorw, iorw", options(nostack));
        }
        core::ptr::write_volatile(reg, pending as u32);
        if !pending {
            core::arch::asm!("fence iorw, iorw", options(nostack));
        }
    }
}

fn enable_cpu_interrupt(slot: usize, id: usize) {
    set_cpu_interrupt(slot, false);
    route_source(CPU_FROM_CPU_SOURCE + slot, id);
    clic_writeb(id, CLIC_INT_IE, 1);
}

pub(super) fn init_percpu() {
    // In CLIC mode the local causes are gated by CLICINTIE, not by sie.
    unsafe {
        core::arch::asm!("csrw 0x147, zero"); // sintthresh = 0
    }

    // Leave input 5 as OpenSBI configured it (enabled on the boot hart).
    // An unused local input (ID 12) can otherwise stay pending.
    for id in 0..EXT_IRQ_BASE {
        if id != 5 {
            clic_writeb(id, CLIC_INT_IE, 0);
        }
    }

    // OpenSBI delegates the external inputs to S-mode on each hart.
    for id in EXT_IRQ_BASE..CLIC_NR_IRQS {
        clic_writeb(id, CLIC_INT_IE, 0);
        clic_writeb(id, CLIC_INT_IP, 0);
        clic_writeb(id, CLIC_INT_ATTR, CLIC_ATTR_MODE_S | CLIC_ATTR_TRIG_LEVEL);
        clic_writeb(id, CLIC_INT_CTL, CLIC_CTL_MAX);
    }

    enable_cpu_interrupt(hartid(), IPI_CLIC_ID);
    if axplat::percpu::this_cpu_id() == 0 {
        // The first TTY waiter may run on CPU 1. Arm the boot CPU's local
        // input now, since the UART matrix route exists only on this CPU.
        route_source(UART_INTMATRIX_SOURCE, UART_IRQ);
        clic_writeb(UART_IRQ, CLIC_INT_IE, 1);
    } else {
        enable_cpu_interrupt(TICK_SLOT, TICK_CLIC_ID);
    }
}

struct IrqIfImpl;

#[impl_plat_interface]
impl IrqIf for IrqIfImpl {
    /// Enables or disables the given IRQ.
    fn set_enable(irq: usize, enabled: bool) {
        let code = irq & 0xfff;
        if code == UART_IRQ && axplat::percpu::this_cpu_id() != 0 {
            // The shared IRQ hook wakes TTY readers on either CPU.
            return;
        }
        if matches!(code, 5 | IPI_CLIC_ID | TICK_CLIC_ID) {
            // The local timer / IPI inputs are controlled by the platform.
            return;
        }
        if !(EXT_IRQ_BASE..CLIC_NR_IRQS).contains(&code) {
            warn!("invalid CLIC irq {irq}");
            return;
        }
        trace!("CLIC set enable: {code} {enabled}");
        clic_writeb(code, CLIC_INT_IE, enabled as u8);
    }

    /// Registers an IRQ handler for the given IRQ.
    ///
    /// It also enables the IRQ if the registration succeeds. It returns `false` if
    /// the registration failed.
    fn register(irq: usize, handler: IrqHandler) -> bool {
        let code = irq & 0xfff;
        match code {
            TICK_CLIC_ID => false,
            5 => TIMER_HANDLER
                .compare_exchange(
                    core::ptr::null_mut(),
                    handler as *mut _,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok(),
            IPI_CLIC_ID => IPI_HANDLER
                .compare_exchange(
                    core::ptr::null_mut(),
                    handler as *mut _,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok(),
            EXT_IRQ_BASE..CLIC_NR_IRQS => {
                if IRQ_HANDLER_TABLE.register_handler(code, handler) {
                    // Route to the same hart whose local CLIC is enabled below.
                    // The network init task can resume on either CPU after MDIO.
                    if code == EMAC_IRQ {
                        route_source(EMAC_INTMATRIX_SOURCE, code);
                    }
                    Self::set_enable(code, true);
                    true
                } else {
                    warn!("register handler for CLIC IRQ {code} failed");
                    false
                }
            }
            _ => {
                warn!("invalid CLIC irq {irq}");
                false
            }
        }
    }

    /// Unregisters the IRQ handler for the given IRQ.
    ///
    /// It also disables the IRQ if the unregistration succeeds. It returns the
    /// existing handler if it is registered, `None` otherwise.
    fn unregister(irq: usize) -> Option<IrqHandler> {
        let code = irq & 0xfff;
        match code {
            TICK_CLIC_ID => None,
            5 => {
                let handler = TIMER_HANDLER.swap(core::ptr::null_mut(), Ordering::AcqRel);
                (!handler.is_null())
                    .then(|| unsafe { core::mem::transmute::<*mut (), IrqHandler>(handler) })
            }
            IPI_CLIC_ID => {
                let handler = IPI_HANDLER.swap(core::ptr::null_mut(), Ordering::AcqRel);
                (!handler.is_null())
                    .then(|| unsafe { core::mem::transmute::<*mut (), IrqHandler>(handler) })
            }
            EXT_IRQ_BASE..CLIC_NR_IRQS => IRQ_HANDLER_TABLE
                .unregister_handler(code)
                .inspect(|_| Self::set_enable(code, false)),
            _ => None,
        }
    }

    /// Handles the IRQ.
    ///
    /// It is called by the common interrupt handler. It should look up in the
    /// IRQ handler table and calls the corresponding handler. If necessary, it
    /// also acknowledges the interrupt controller after handling.
    fn handle(irq: usize) -> Option<usize> {
        let code = irq & 0xfff;
        match code {
            5 | TICK_CLIC_ID => {
                // axtask expires only the current CPU's timers. The boot
                // hart owns mtimecmp, so fan its periodic tick out to CPU 1.
                if code == TICK_CLIC_ID {
                    set_cpu_interrupt(TICK_SLOT, false);
                } else if crate::config::plat::MAX_CPU_NUM > 1 {
                    set_cpu_interrupt(TICK_SLOT, true);
                    crate::diag::note_pulse();
                }
                {
                    let cpu = axplat::percpu::this_cpu_id();
                    crate::diag::note_tick(cpu);
                    let sie = unsafe {
                        let s: usize;
                        core::arch::asm!("csrr {}, sstatus", out(reg) s);
                        (s & 2) != 0
                    };
                    crate::diag::note_irq_state(
                        cpu,
                        sie,
                        clic_readb(IPI_CLIC_ID, CLIC_INT_IE) != 0,
                        clic_readb(TICK_CLIC_ID, CLIC_INT_IE) != 0,
                    );
                }
                let handler = TIMER_HANDLER.load(Ordering::Acquire);
                if !handler.is_null() {
                    unsafe { core::mem::transmute::<*mut (), IrqHandler>(handler)() };
                }
                Some(S_TIMER)
            }
            IPI_CLIC_ID => {
                set_cpu_interrupt(hartid(), false);
                let handler = IPI_HANDLER.load(Ordering::Acquire);
                if !handler.is_null() {
                    unsafe { core::mem::transmute::<*mut (), IrqHandler>(handler)() };
                }
                Some(irq)
            }
            EXT_IRQ_BASE..CLIC_NR_IRQS => {
                // Drain the UART FIFO before waking the tty so the level
                // interrupt deasserts.
                if code == UART_IRQ {
                    crate::console::handle_irq();
                }
                IRQ_HANDLER_TABLE.handle(code);
                Some(code)
            }
            _ => {
                // Mask unexpected inputs instead of flooding the console.
                clic_writeb(code, CLIC_INT_IE, 0);
                None
            }
        }
    }

    fn send_ipi(_irq_num: usize, target: IpiTarget) {
        let cpu = match target {
            IpiTarget::Current { cpu_id } | IpiTarget::Other { cpu_id } => cpu_id,
            IpiTarget::AllExceptCurrent { cpu_id, cpu_num } if cpu_num == 2 => 1 - cpu_id,
            IpiTarget::AllExceptCurrent { .. } => return,
        };
        if cpu < crate::config::plat::MAX_CPU_NUM {
            set_cpu_interrupt(1 - cpu, true);
        }
    }
}
