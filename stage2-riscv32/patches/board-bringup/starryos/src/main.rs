#![no_std]
#![no_main]
#![doc = include_str!("../README.md")]

extern crate alloc;

#[cfg(not(any(feature = "qemu", feature = "esp32s31")))]
compile_error!("enable either the `qemu` or the `esp32s31` feature");

#[cfg(feature = "esp32s31")]
extern crate axplat_esp32s31;

#[cfg(feature = "vf2")]
extern crate axplat_riscv64_visionfive2;

use alloc::{borrow::ToOwned, vec::Vec};

fn run(script: &str) {
    let args = ["/bin/sh", "-c", script]
        .iter()
        .copied()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    starry_kernel::entry::init(&args, &[]);
}

#[unsafe(no_mangle)]
fn main() {
    #[cfg(feature = "esp32s31")]
    {
        starry_kernel::board::print_banner();
        starry_kernel::board::test_ipi();
        starry_kernel::board::spawn_led_task();
        starry_kernel::net_s31::init();
        #[cfg(feature = "net-diag")]
        starry_kernel::net_diag::init();
        run(include_str!("init-board.sh"));
        // The hello test exits; keep the board alive for the LED heartbeat.
        starry_kernel::board::park();
    }

    #[cfg(not(feature = "esp32s31"))]
    run(include_str!("init.sh"));
}
