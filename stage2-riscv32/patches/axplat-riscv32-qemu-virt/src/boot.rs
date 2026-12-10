use crate::config::plat::{BOOT_STACK_SIZE, PHYS_VIRT_OFFSET};
use axplat::mem::{Aligned4K, pa};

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

unsafe fn init_boot_page_table() {
    // Identity map the low 3 GiB and map the top 1 GiB window to physical
    // [0, 1 GiB) so that the same MMIO virtual addresses work both before
    // and after switching to the fine-grained kernel page table.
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
#[unsafe(naked)]
#[unsafe(no_mangle)]
#[unsafe(link_section = ".text.boot")]
unsafe extern "C" fn _start() -> ! {
    // PC = 0x8040_0000
    // a0 = hartid
    // a1 = dtb
    core::arch::naked_asm!("
        mv      s0, a0                  // save hartid
        mv      s1, a1                  // save DTB pointer
        la      sp, {boot_stack}
        li      t0, {boot_stack_size}
        add     sp, sp, t0              // setup boot stack

        call    {init_boot_page_table}
        call    {init_mmu}              // setup boot page table and enable MMU

        li      s2, {phys_virt_offset}  // fix up virtual address
        add     sp, sp, s2

        mv      a0, s0
        mv      a1, s1
        la      a2, {entry}
        add     a2, a2, s2
        jalr    a2                      // call_main(cpu_id, dtb)
        j       .",
        phys_virt_offset = const PHYS_VIRT_OFFSET,
        boot_stack_size = const BOOT_STACK_SIZE,
        boot_stack = sym BOOT_STACK,
        init_boot_page_table = sym init_boot_page_table,
        init_mmu = sym init_mmu,
        entry = sym axplat::call_main,
    )
}

/// The earliest entry point for secondary CPUs.
#[cfg(feature = "smp")]
#[unsafe(naked)]
pub(crate) unsafe extern "C" fn _start_secondary() -> ! {
    // a0 = hartid
    // a1 = SP
    core::arch::naked_asm!("
        mv      s0, a0                  // save hartid
        mv      sp, a1                  // set SP

        call    {init_mmu}              // setup boot page table and enable MMU

        li      s1, {phys_virt_offset}  // fix up virtual address
        add     a1, a1, s1
        add     sp, sp, s1

        mv      a0, s0
        la      a1, {entry}
        add     a1, a1, s1
        jalr    a1                      // call_secondary_main(cpu_id)
        j       .",
        phys_virt_offset = const PHYS_VIRT_OFFSET,
        init_mmu = sym init_mmu,
        entry = sym axplat::call_secondary_main,
    )
}
