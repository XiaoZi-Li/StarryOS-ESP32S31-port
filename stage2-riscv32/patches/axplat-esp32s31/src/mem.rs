use axplat::mem::{MemIf, PhysAddr, RawRange, VirtAddr, pa, va};

use crate::config::devices::MMIO_RANGES;
use crate::config::plat::{
    KERNEL_BASE_PADDR, PHYS_MEMORY_BASE, PHYS_MEMORY_SIZE,
};

/// Everything at or above 1 GiB (PSRAM) is identity mapped. Low MMIO (UART,
/// CLIC, interrupt matrix) is reached through a `0xC000_0000` window, which
/// keeps it inside the kernel address space on Sv32.
const IDENTITY_BASE: usize = 0x4000_0000;
pub(crate) const MMIO_VIRT_OFFSET: usize = 0xC000_0000;

struct MemIfImpl;

#[impl_plat_interface]
impl MemIf for MemIfImpl {
    /// Returns all physical memory (RAM) ranges on the platform.
    ///
    /// All memory ranges except reserved ranges (including the kernel loaded
    /// range) are free for allocation.
    fn phys_ram_ranges() -> &'static [RawRange] {
        &[(
            KERNEL_BASE_PADDR,
            PHYS_MEMORY_BASE + PHYS_MEMORY_SIZE - KERNEL_BASE_PADDR,
        )]
    }

    /// Returns all reserved physical memory ranges on the platform.
    ///
    /// Reserved memory can be contained in [`phys_ram_ranges`], they are not
    /// allocatable but should be mapped to kernel's address space.
    ///
    /// Note that the ranges returned should not include the range where the
    /// kernel is loaded.
    fn reserved_phys_ram_ranges() -> &'static [RawRange] {
        // The embedded rootfs is part of the loader payload, so it lives in
        // PSRAM but must never be handed out by the page allocator.
        &[(
            crate::config::devices::ROOTFS_PADDR,
            crate::config::devices::ROOTFS_SIZE,
        )]
    }

    /// Returns all device memory (MMIO) ranges on the platform.
    fn mmio_ranges() -> &'static [RawRange] {
        &MMIO_RANGES
    }

    /// Translates a physical address to a virtual address.
    fn phys_to_virt(paddr: PhysAddr) -> VirtAddr {
        let paddr = paddr.as_usize();
        if paddr >= IDENTITY_BASE {
            va!(paddr)
        } else {
            va!(paddr.wrapping_add(MMIO_VIRT_OFFSET))
        }
    }

    /// Translates a virtual address to a physical address.
    fn virt_to_phys(vaddr: VirtAddr) -> PhysAddr {
        let vaddr = vaddr.as_usize();
        if vaddr >= MMIO_VIRT_OFFSET {
            pa!(vaddr.wrapping_sub(MMIO_VIRT_OFFSET))
        } else {
            pa!(vaddr)
        }
    }

    /// Returns the kernel address space base virtual address and size.
    fn kernel_aspace() -> (VirtAddr, usize) {
        (
            va!(crate::config::plat::KERNEL_ASPACE_BASE),
            crate::config::plat::KERNEL_ASPACE_SIZE,
        )
    }
}
