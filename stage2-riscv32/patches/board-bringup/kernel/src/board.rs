//! ESP32-S31 board helpers: IPI self-test and WS2812 RGB LED heartbeat.
//!
//! The LED is a WS2812 on GPIO60. Its protocol needs 0.3 us / 0.9 us pulses,
//! which is too tight for the RMT driver here, so this module bit-bangs GPIO60
//! with interrupts disabled for the ~30 us frame. A heartbeat task blinks the
//! LED and prints a counter, exercising the timer, scheduler and UART.

use core::time::Duration;

use axhal::mem::{pa, phys_to_virt};

#[path = "ipi_test.rs"]
mod ipi_test;
pub use ipi_test::test_ipi;

const GPIO_BASE: usize = 0x2058_3000;
const IO_MUX_GPIO60: usize = 0x2058_20f0;

const GPIO_OUT1_W1TS: usize = GPIO_BASE + 0x14;
const GPIO_OUT1_W1TC: usize = GPIO_BASE + 0x18;
const GPIO_ENABLE1_W1TS: usize = GPIO_BASE + 0x44;
const GPIO_FUNC60_OUT_SEL: usize = GPIO_BASE + 0xbe4;
const SIG_GPIO_OUT: u32 = 256;

/// GPIO60 lives in the GPIO32..63 bank (bit 28 of the second register).
const LED_BIT: u32 = 1 << 28;

#[inline]
fn reg_addr(offset: usize) -> usize {
    phys_to_virt(pa!(offset)).as_usize()
}

#[inline]
fn write_reg(offset: usize, value: u32) {
    unsafe { core::ptr::write_volatile(reg_addr(offset) as *mut u32, value) }
}

#[inline]
fn read_reg(offset: usize) -> u32 {
    unsafe { core::ptr::read_volatile(reg_addr(offset) as *const u32) }
}

/// Busy-wait for roughly `cycles` CPU cycles at 320 MHz.
#[inline(always)]
fn delay_cycles(cycles: u32) {
    // Each loop iteration is two instructions (addi + bnez).
    let mut n = cycles / 2;
    unsafe {
        core::arch::asm!(
            "1:",
            "addi {n}, {n}, -1",
            "bnez {n}, 1b",
            n = inout(reg) n => _,
            options(nomem, nostack),
        );
    }
}

fn led_init() {
    // IO MUX: select the GPIO function (MCU_SEL = 1) and drive strength 2.
    let mut mux = read_reg(IO_MUX_GPIO60);
    mux = (mux & !(0x7 << 12)) | (1 << 12);
    mux = (mux & !(0x3 << 10)) | (2 << 10);
    write_reg(IO_MUX_GPIO60, mux);

    // Route the plain GPIO output signal to the pad, enable the output driver.
    write_reg(GPIO_FUNC60_OUT_SEL, SIG_GPIO_OUT);
    write_reg(GPIO_ENABLE1_W1TS, LED_BIT);
    write_reg(GPIO_OUT1_W1TC, LED_BIT);
}

#[inline(always)]
fn led_high() {
    write_reg(GPIO_OUT1_W1TS, LED_BIT);
}

#[inline(always)]
fn led_low() {
    write_reg(GPIO_OUT1_W1TC, LED_BIT);
}

fn ws2812_write(r: u8, g: u8, b: u8, brightness: u32) {
    let scale = |v: u8| ((v as u32 * brightness / 100) & 0xff) as u8;
    // WS2812 expects G-R-B, MSB first.
    let grb = [scale(g), scale(r), scale(b)];

    // Keep interrupts off for the whole frame; a timer tick can be delayed
    // by ~30 us without harm.
    let _guard = kernel_guard::IrqSave::new();
    for byte in grb {
        for bit in (0..8).rev() {
            let one = (byte >> bit) & 1 != 0;
            led_high();
            delay_cycles(if one { 288 } else { 96 });
            led_low();
            delay_cycles(if one { 96 } else { 288 });
        }
    }
    drop(_guard);
    // Latch: the line must stay low for >50 us.
    delay_cycles(80 * 320);
}

fn led_task() {
    led_init();
    let colors = [
        (255u8, 0u8, 0u8),
        (0, 255, 0),
        (0, 0, 255),
        (255, 255, 0),
        (0, 0, 0),
    ];
    let mut n = 0u64;
    loop {
        let (r, g, b) = colors[(n as usize) % colors.len()];
        ws2812_write(r, g, b, 20);
        #[cfg(feature = "net-diag")]
        crate::net_diag::led_print_begin();
        let msg = alloc::format!("[s31-led] heartbeat {n}: rgb=({r},{g},{b})\r\n");
        axhal::console::write_bytes(msg.as_bytes());
        #[cfg(feature = "net-diag")]
        crate::net_diag::led_print_end();
        n += 1;
        axtask::sleep(Duration::from_millis(500));
    }
}

/// Prints the bring-up banner on the serial console.
pub fn print_banner() {
    axhal::console::write_bytes(
        b"\r\n\
====================================================\r\n\
  StarryOS on ESP32-S31  (riscv32 / Sv32)\r\n\
  port bring-up OK: loader -> OpenSBI -> S-mode\r\n\
  PSRAM 16 MB | UART0 115200 | CLIC timer 320 MHz\r\n\
  console: UART0 at 115200 baud\r\n\
====================================================\r\n",
    );
}

/// Starts the LED heartbeat task.
pub fn spawn_led_task() {
    axtask::spawn_with_name(led_task, "s31-led".into());
}

/// Keeps the primary task alive so the LED heartbeat keeps running after the
/// init process exits.
pub fn park() -> ! {
    loop {
        axtask::sleep(Duration::from_secs(3600));
    }
}
