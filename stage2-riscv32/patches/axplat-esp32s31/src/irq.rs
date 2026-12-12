use core::{
    num::NonZeroU32,
    sync::atomic::{AtomicPtr, Ordering},
};

use axplat::irq::{HandlerTable, IpiTarget, IrqHandler, IrqIf};
use axplat::mem::{pa, phys_to_virt};

use crate::config::devices::UART_IRQ;

/// `Interrupt` bit in `scause`.
///
/// In CLIC mode the cause also carries the CLIC level in bits [30:12]; axcpu
/// masks those bits before dispatching, so the value seen here is
/// `INT_BIT | clic_id`.
pub(super) const INTC_IRQ_BASE: usize = 1 << (usize::BITS - 1);

/// S-mode software interrupt: CLIC input 1 does not arbitrate on this
/// revision, so the kernel IPI uses external input 16 as Linux does.
pub(super) const S_SOFT: usize = INTC_IRQ_BASE + IPI_CLIC_ID;
const IPI_CLIC_ID: usize = 16;

/// SoC interrupt source `ETS_CPU_INTR_FROM_CPU_0_SOURCE`: writing
/// `CPU_FROM_CPU_REG` raises it, and the matrix routes it to the other hart.
const CPU_FROM_CPU_SOURCE: usize = 65;
/// `HP_SYSTEM_CPU_INT_FROM_CPU_0_REG` (HP SYS base `0x2058_6000` + `0x10`).
const CPU_FROM_CPU_REG: usize = 0x2058_6010;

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
const CLIC_ATTR_TRIG_EDGE: u8 = 0x02;
const CLIC_CTL_MAX: u8 = 0xe0;

/// Interrupt matrix blocks, one per hart, `0x800` apart: hart 1 is at
/// `0x2058_5800`, hart 0 at `0x2058_5000`.
const INTMATRIX_PADDR: usize = 0x2058_5000;
const INTMATRIX_MAP_MASK: u32 = 0x3f;
const INTMATRIX_PASS_LEVEL: u32 = 0x300;
/// UART0 source in the interrupt matrix (CLIC ID 32).
const UART_INTMATRIX_SOURCE: usize = 9;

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
    // Logical CPU 0 is hart 1, whose S-mode CLIC window is the low one; the
    // other hart sits at +0x10000.
    phys_to_virt(pa!(CLIC_PADDR + axplat::percpu::this_cpu_id() * 0x1_0000)).as_usize()
        + CLIC_CTRL_OFFSET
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

fn route_uart_interrupt() {
    // One interrupt-matrix block per hart, 0x800 apart; only the console hart
    // (CPU 0) receives UART0.
    let reg = phys_to_virt(pa!(INTMATRIX_PADDR + hartid() * 0x800 + UART_INTMATRIX_SOURCE * 4))
        .as_usize();
    unsafe {
        let value = core::ptr::read_volatile(reg as *const u32);
        let value = (value & !(INTMATRIX_MAP_MASK | INTMATRIX_PASS_LEVEL))
            | (UART_IRQ as u32 & INTMATRIX_MAP_MASK)
            | 0x100;
        core::ptr::write_volatile(reg as *mut u32, value);
    }
}

pub(super) fn init_percpu() {
    // In CLIC mode the local causes are gated by CLICINTIE, not by sie.
    unsafe {
        core::arch::asm!("csrw 0x147, zero"); // sintthresh = 0
    }

    // Mask every local input except the S-mode timer (5), which OpenSBI set
    // up and the kernel timer driver uses. An unused local input (ID 12 on
    // this chip) can otherwise stay pending and cause an interrupt storm.
    for id in 0..EXT_IRQ_BASE {
        if id != 5 {
            clic_writeb(id, CLIC_INT_IE, 0);
        }
    }

    // Configure the external inputs: S-mode, level triggered, max priority,
    // disabled until a driver asks for them. The IPI input is edge triggered
    // and enabled here.
    for id in EXT_IRQ_BASE..CLIC_NR_IRQS {
        if id == IPI_CLIC_ID {
            clic_writeb(id, CLIC_INT_IP, 0);
            clic_writeb(id, CLIC_INT_ATTR, CLIC_ATTR_MODE_S | CLIC_ATTR_TRIG_EDGE);
            clic_writeb(id, CLIC_INT_CTL, CLIC_CTL_MAX);
            clic_writeb(id, CLIC_INT_IE, 1);
            continue;
        }
        clic_writeb(id, CLIC_INT_IP, 0);
        clic_writeb(id, CLIC_INT_IE, 0);
        clic_writeb(
            id,
            CLIC_INT_ATTR,
            CLIC_ATTR_MODE_S | CLIC_ATTR_TRIG_LEVEL,
        );
        clic_writeb(id, CLIC_INT_CTL, CLIC_CTL_MAX);
    }

    // Route the CPU-to-CPU interrupt source to the IPI input of this hart.
    unsafe {
        let reg = phys_to_virt(pa!(
            INTMATRIX_PADDR + hartid() * 0x800 + CPU_FROM_CPU_SOURCE * 4
        ))
        .as_usize();
        let mut value = core::ptr::read_volatile(reg as *const u32);
        value &= !(INTMATRIX_MAP_MASK | INTMATRIX_PASS_LEVEL);
        value |= (IPI_CLIC_ID as u32 & INTMATRIX_MAP_MASK) | 0x100;
        core::ptr::write_volatile(reg as *mut u32, value);
        // Clear a request left over from the early boot.
        core::ptr::write_volatile(phys_to_virt(pa!(CPU_FROM_CPU_REG)).as_usize() as *mut u32, 0);
    }

    // Only the console hart (CPU 0) takes UART0.
    if axplat::percpu::this_cpu_id() == 0 {
        route_uart_interrupt();
    }
}

struct IrqIfImpl;

#[impl_plat_interface]
impl IrqIf for IrqIfImpl {
    /// Enables or disables the given IRQ.
    fn set_enable(irq: usize, enabled: bool) {
        let code = irq & 0xfff;
        if code == 5 || code == IPI_CLIC_ID {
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
            5 => {
                trace!("IRQ: timer");
                let handler = TIMER_HANDLER.load(Ordering::Acquire);
                if !handler.is_null() {
                    unsafe { core::mem::transmute::<*mut (), IrqHandler>(handler)() };
                }
                Some(irq)
            }
            IPI_CLIC_ID => {
                trace!("IRQ: IPI");
                // Drop the HP SYS source first, then the CLIC pending bit.
                unsafe {
                    let reg = phys_to_virt(pa!(CPU_FROM_CPU_REG)).as_usize();
                    core::ptr::write_volatile(reg as *mut u32, 0);
                }
                clic_writeb(IPI_CLIC_ID, CLIC_INT_IP, 0);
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

    /// Sends an inter-processor interrupt (IPI) to the specified target CPU or all CPUs.
    ///
    /// A cross-hart CLIC write stalls the bus on this revision, so the IPI is
    /// raised through the "CPU interrupt from CPU 0" source of HP SYS, which
    /// the interrupt matrix routes to CLIC input 16 of the other hart.
    fn send_ipi(_irq_num: usize, target: IpiTarget) {
        let send = || unsafe {
            let reg = phys_to_virt(pa!(CPU_FROM_CPU_REG)).as_usize();
            core::ptr::write_volatile(reg as *mut u32, 1);
        };
        match target {
            IpiTarget::Current { .. } | IpiTarget::Other { .. } => send(),
            IpiTarget::AllExceptCurrent { .. } => send(),
        }
    }
}
