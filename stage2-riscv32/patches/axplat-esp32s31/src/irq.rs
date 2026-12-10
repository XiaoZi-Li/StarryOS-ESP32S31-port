use core::{
    num::NonZeroU32,
    sync::atomic::{AtomicPtr, Ordering},
};

use axplat::irq::{HandlerTable, IpiTarget, IrqHandler, IrqIf};
use axplat::mem::{pa, phys_to_virt};
use sbi_rt::HartMask;

use crate::config::devices::UART_IRQ;

/// `Interrupt` bit in `scause`.
///
/// In CLIC mode the cause also carries the CLIC level in bits [30:12]; axcpu
/// masks those bits before dispatching, so the value seen here is
/// `INT_BIT | clic_id`.
pub(super) const INTC_IRQ_BASE: usize = 1 << (usize::BITS - 1);

/// S-mode software interrupt (SBI IPI) is CLIC input 1.
#[allow(unused)]
pub(super) const S_SOFT: usize = INTC_IRQ_BASE + 1;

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

/// Interrupt matrix block of hart 1 (the seed hart), at `0x2058_5000 + 0x800`.
const INTMATRIX_PADDR: usize = 0x2058_5800;
const INTMATRIX_MAP_MASK: u32 = 0x3f;
const INTMATRIX_PASS_LEVEL: u32 = 0x300;
/// UART0 source in the interrupt matrix (CLIC ID 32).
const UART_INTMATRIX_SOURCE: usize = 9;

static TIMER_HANDLER: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

static IPI_HANDLER: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

static IRQ_HANDLER_TABLE: HandlerTable<CLIC_NR_IRQS> = HandlerTable::new();

#[inline]
fn clic_base() -> usize {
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

fn route_uart_interrupt() {
    let reg = phys_to_virt(pa!(INTMATRIX_PADDR + UART_INTMATRIX_SOURCE * 4)).as_usize();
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

    // Mask every local input except the S-mode software (1) and timer (5)
    // inputs that OpenSBI set up. An unused local input (ID 12 on this chip)
    // can otherwise stay pending and cause an interrupt storm.
    for id in 0..EXT_IRQ_BASE {
        if id != 1 && id != 5 {
            clic_writeb(id, CLIC_INT_IE, 0);
        }
    }

    // Configure the external inputs: S-mode, level triggered, max priority,
    // disabled until a driver asks for them.
    for id in EXT_IRQ_BASE..CLIC_NR_IRQS {
        clic_writeb(id, CLIC_INT_IP, 0);
        clic_writeb(id, CLIC_INT_IE, 0);
        clic_writeb(
            id,
            CLIC_INT_ATTR,
            CLIC_ATTR_MODE_S | CLIC_ATTR_TRIG_LEVEL,
        );
        clic_writeb(id, CLIC_INT_CTL, CLIC_CTL_MAX);
    }

    route_uart_interrupt();
}

struct IrqIfImpl;

#[impl_plat_interface]
impl IrqIf for IrqIfImpl {
    /// Enables or disables the given IRQ.
    fn set_enable(irq: usize, enabled: bool) {
        let code = irq & 0xfff;
        if code == 5 || code == 1 {
            // The local timer / software inputs are controlled by OpenSBI.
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
            1 => IPI_HANDLER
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
            1 => {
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
            1 => {
                trace!("IRQ: IPI");
                clic_writeb(1, CLIC_INT_IP, 0);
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
    fn send_ipi(_irq_num: usize, target: IpiTarget) {
        match target {
            IpiTarget::Current { cpu_id } | IpiTarget::Other { cpu_id } => {
                let res = sbi_rt::send_ipi(HartMask::from_mask_base(1 << cpu_id, 0));
                if res.is_err() {
                    warn!("send_ipi failed: {res:?}");
                }
            }
            IpiTarget::AllExceptCurrent { cpu_id, cpu_num } => {
                for i in 0..cpu_num {
                    if i != cpu_id {
                        let res = sbi_rt::send_ipi(HartMask::from_mask_base(1 << i, 0));
                        if res.is_err() {
                            warn!("send_ipi_all_others failed: {res:?}");
                        }
                    }
                }
            }
        }
    }
}
