use riscv::interrupt::supervisor::{Exception as E, Interrupt as I};
use riscv::interrupt::{ExceptionNumber, Trap};
#[cfg(feature = "fp-simd")]
use riscv::register::sstatus;
use riscv::register::{scause, stval};

use super::TrapFrame;
use crate::trap::PageFaultFlags;

core::arch::global_asm!(
    include_asm_macros!(),
    include_str!("trap.S"),
    trapframe_size = const core::mem::size_of::<TrapFrame>(),
);

fn handle_breakpoint(sepc: &mut usize) {
    debug!("Exception(Breakpoint) @ {sepc:#x} ");
    *sepc += 2
}

fn handle_page_fault(tf: &mut TrapFrame, access_flags: PageFaultFlags) {
    let vaddr = va!(stval::read());
    if handle_trap!(PAGE_FAULT, vaddr, access_flags) {
        return;
    }
    #[cfg(feature = "uspace")]
    if tf.fixup_exception() {
        return;
    }
    panic!(
        "Unhandled Supervisor Page Fault @ {:#x}, fault_vaddr={:#x} ({:?}):\n{:#x?}\n{}",
        tf.sepc,
        vaddr,
        access_flags,
        tf,
        tf.backtrace()
    );
}

#[unsafe(no_mangle)]
fn riscv_trap_handler(tf: &mut TrapFrame) {
    let scause = scause::read();
    let bits = scause.bits();
    let int_bit = 1usize << (usize::BITS - 1);
    // Bit 31 marks an interrupt in both standard and CLIC mode. The CLIC
    // level / status bits in [30:12] must be ignored when decoding the cause.
    let is_irq = (bits & int_bit) != 0;
    if is_irq {
        let cause = int_bit | (bits & 0xfff);
        handle_trap!(IRQ, cause);
    } else if let Ok(e) = E::from_number(bits & 0xfff) {
        match e {
            E::LoadPageFault => handle_page_fault(tf, PageFaultFlags::READ),
            E::StorePageFault => handle_page_fault(tf, PageFaultFlags::WRITE),
            E::InstructionPageFault => handle_page_fault(tf, PageFaultFlags::EXECUTE),
            E::Breakpoint => handle_breakpoint(&mut tf.sepc),
            _ => {
                panic!(
                    "Unhandled trap {:?} @ {:#x}, stval={:#x}:\n{:#x?}\n{}",
                    e,
                    tf.sepc,
                    stval::read(),
                    tf,
                    tf.backtrace()
                );
            }
        }
    } else {
        panic!(
            "Unknown trap {:#x?} @ {:#x}:\n{:#x?}\n{}",
            scause.cause(),
            tf.sepc,
            tf,
            tf.backtrace()
        );
    }

    // Update tf.sstatus to preserve current hardware FS state
    // This replaces the assembly-level FS handling workaround
    #[cfg(feature = "fp-simd")]
    tf.sstatus.set_fs(sstatus::read().fs());
}
