use axplat::power::PowerIf;

struct PowerImpl;

#[impl_plat_interface]
impl PowerIf for PowerImpl {
    /// Bootstraps the given CPU core with the given initial stack (in physical
    /// address).
    ///
    /// The kernel's logical CPU IDs are the reverse of the hart IDs: hart 1 is
    /// CPU 0 (started by the loader), hart 0 is CPU 1 (started through the HSM
    /// extension of OpenSBI).
    #[cfg(feature = "smp")]
    fn cpu_boot(cpu_id: usize, stack_top_paddr: usize) {
        use axplat::mem::{va, virt_to_phys};
        let hartid = if cpu_id == 0 { 1 } else { 0 };
        let entry = virt_to_phys(va!(crate::boot::_start_secondary as *const () as usize));
        let ret = sbi_rt::hart_start(hartid, entry.as_usize(), stack_top_paddr);
        if ret.is_err() {
            error!("hart_start(hart {hartid}) failed: {ret:?}");
        }
    }

    /// Shutdown the whole system.
    fn system_off() -> ! {
        info!("Shutting down...");
        sbi_rt::system_reset(sbi_rt::Shutdown, sbi_rt::NoReason);
        warn!("It should shutdown!");
        loop {
            axcpu::asm::halt();
        }
    }

    /// Get the number of CPU cores available on this platform.
    fn cpu_num() -> usize {
        crate::config::plat::MAX_CPU_NUM
    }
}
