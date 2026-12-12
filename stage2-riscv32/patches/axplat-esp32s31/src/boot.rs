use axplat::mem::{Aligned4K, pa};

use crate::config::plat::BOOT_STACK_SIZE;

#[unsafe(link_section = ".bss.stack")]
static mut BOOT_STACK: [u8; BOOT_STACK_SIZE] = [0; BOOT_STACK_SIZE];

#[unsafe(link_section = ".data")]
static mut BOOT_PT_SV32: Aligned4K<[u32; 1024]> = Aligned4K::new([0; 1024]);

const PTE_V: u32 = 1 << 0;
const PTE_R: u32 = 1 << 1;
const PTE_W: u32 = 1 << 2;
const PTE_X: u32 = 1 << 3;
const PTE_A: u32 = 1 << 6;
const PTE_D: u32 = 1 << 7;

unsafe extern "C" {
    static _sbss: u8;
    static _ebss: u8;
}

/// Build a Sv32 boot page table with 4 MiB superpages.
///
/// The low 3 GiB is identity mapped, while the top 1 GiB window maps physical
/// `[0, 1 GiB)`. This is what `MemIf::phys_to_virt` assumes: PSRAM (at
/// `0x5000_0000`) is identity mapped, and low MMIO (UART, CLIC, interrupt
/// matrix) is reachable through `0xC000_0000 + paddr`.
unsafe fn init_boot_page_table() {
    unsafe {
        for i in 0..1024 {
            let paddr_index = if i >= 768 { i - 768 } else { i };
            BOOT_PT_SV32[i] = ((paddr_index as u32) << 20)
                | PTE_V
                | PTE_R
                | PTE_W
                | PTE_X
                | PTE_A
                | PTE_D;
        }
    }
}

unsafe fn init_mmu() {
    unsafe {
        axcpu::asm::write_kernel_page_table(pa!(&raw const BOOT_PT_SV32 as usize));
        axcpu::asm::flush_tlb(None);
    }
}

/// The earliest entry point for the primary CPU.
///
/// The first 64 bytes are the image header the stock ESP32-S31 loader expects:
/// a manifest (outside the image) records the file size and CRC32, the loader
/// checks the magic at offset 0x38 and the memory size at offset 0x10, copies
/// the file to `0x5000_0000` and jumps there.
///
/// `code0` is `jal x0, 0x40`, which skips the header and lands on the real
/// entry point.
///
/// Note: the loader does not clear BSS (it only copies the file), so the boot
/// code clears it before touching any static.
#[unsafe(naked)]
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text.boot")]
unsafe extern "C" fn _start() -> ! {
    core::arch::naked_asm!("
        // ----- RISC-V image header (64 bytes) -----
        .word   0x0400006f          // 0x00 code0: jal x0, 0x40
        .word   0x00000000          // 0x04 code1
        .8byte  0                   // 0x08 text_offset (unused by the loader)
        .8byte  0x00e00000          // 0x10 memory size (PSRAM up to fw heap)
        .8byte  0                   // 0x18 flags
        .word   0x00000200          // 0x20 version
        .word   0                   // 0x24 res1
        .8byte  0                   // 0x28 res2
        .byte   0x52, 0x49, 0x53, 0x43, 0x56, 0, 0, 0  // 0x30 magic \"RISCV\"
        .word   0x05435352          // 0x38 loader magic2
        .word   0                   // 0x3c res5
        .balign 64, 0

        // ----- real entry point (0x5000_0040) -----
        // Clear .bss before using the boot stack (the loader does not).
        la      t0, {sbss}
        la      t1, {ebss}
1:
        bgeu    t0, t1, 2f
        sb      zero, 0(t0)
        addi    t0, t0, 1
        j       1b
2:
        mv      s1, a1                  // save DTB pointer (0 from the loader)
        la      sp, {boot_stack}
        li      t0, {boot_stack_size}
        add     sp, sp, t0              // setup boot stack

        call    {init_boot_page_table}
        call    {init_mmu}              // setup boot page table and enable MMU

        // The firmware starts the payload on physical hart 1. StarryOS uses
        // logical CPU IDs and has a one-entry per-CPU area, so report CPU 0.
        li      a0, 0
        mv      a1, s1
        la      a2, {entry}
        jalr    a2                      // call_main(cpu_id, arg)
        j       .",
        sbss = sym _sbss,
        ebss = sym _ebss,
        boot_stack_size = const BOOT_STACK_SIZE,
        boot_stack = sym BOOT_STACK,
        init_boot_page_table = sym init_boot_page_table,
        init_mmu = sym init_mmu,
        entry = sym axplat::call_main,
    )
}

/// The earliest entry point for secondary CPUs.
///
/// OpenSBI's HSM start delivers `a0 = hartid` and `a1 = opaque`, which the
/// platform passes as the physical stack top.  The kernel's logical CPU IDs
/// are the reverse of the hart IDs: hart 1 is CPU 0 (the boot hart of the
/// loader), hart 0 is CPU 1.
#[cfg(feature = "smp")]
#[unsafe(naked)]
pub(crate) unsafe extern "C" fn _start_secondary() -> ! {
    core::arch::naked_asm!("
        mv      s0, a0                  // hartid
        mv      sp, a1                  // stack top (physical, identity mapped)

        call    {init_mmu}              // enable the MMU with the boot table

        li      t0, 1
        sub     a0, t0, s0              // cpu_id = 1 - hartid
        li      a1, 0
        la      a2, {entry}
        jalr    a2                      // call_secondary_main(cpu_id)
        j       .",
        init_mmu = sym init_mmu,
        entry = sym axplat::call_secondary_main,
    )
}
