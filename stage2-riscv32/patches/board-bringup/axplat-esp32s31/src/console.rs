use axplat::console::ConsoleIf;
use axplat::mem::{pa, phys_to_virt};
use kspin::SpinNoIrq;
use lazyinit::LazyInit;

use crate::config::devices::UART_PADDR;

/// Register offsets of the ESP32-S31 UART (ESP32-S3 style layout).
const REG_FIFO: usize = 0x00;
const REG_INT_ENA: usize = 0x0c;
const REG_INT_CLR: usize = 0x10;
const REG_STATUS: usize = 0x1c;
const REG_CONF1: usize = 0x24;
const REG_TOUT_CONF: usize = 0x64;

const INT_RXFIFO_FULL: u32 = 1 << 0;
const INT_RXFIFO_TOUT: u32 = 1 << 8;

const RX_FIFO_FULL_THRHD: u32 = 1;
const RX_TOUT_THRHD: u32 = 10;

const RING_SIZE: usize = 256;

struct Ring {
    buf: [u8; RING_SIZE],
    head: usize,
    tail: usize,
}

impl Ring {
    const fn new() -> Self {
        Self {
            buf: [0; RING_SIZE],
            head: 0,
            tail: 0,
        }
    }

    fn push(&mut self, byte: u8) {
        let next = (self.head + 1) % RING_SIZE;
        if next != self.tail {
            self.buf[self.head] = byte;
            self.head = next;
        }
    }

    fn pop(&mut self) -> Option<u8> {
        if self.head == self.tail {
            return None;
        }
        let byte = self.buf[self.tail];
        self.tail = (self.tail + 1) % RING_SIZE;
        Some(byte)
    }
}

static RX_RING: SpinNoIrq<Ring> = SpinNoIrq::new(Ring::new());
static UART_INIT: LazyInit<()> = LazyInit::new();

#[inline]
fn uart_base() -> usize {
    phys_to_virt(pa!(UART_PADDR)).as_usize()
}

#[inline]
fn read_reg(offset: usize) -> u32 {
    unsafe { core::ptr::read_volatile((uart_base() + offset) as *const u32) }
}

#[inline]
fn write_reg(offset: usize, value: u32) {
    unsafe { core::ptr::write_volatile((uart_base() + offset) as *mut u32, value) }
}

fn try_recv() -> Option<u8> {
    if read_reg(REG_STATUS) & 0xff == 0 {
        None
    } else {
        Some(read_reg(REG_FIFO) as u8)
    }
}

/// Called from the platform IRQ handler when the UART raises an interrupt.
///
/// The FIFO is drained here, so the CLIC level interrupt deasserts while the
/// tty task is woken; later reads take the bytes from the ring buffer.
pub(crate) fn handle_irq() {
    let mut ring = RX_RING.lock();
    let mut drained = 0;
    while drained < 128 {
        let Some(byte) = try_recv() else { break };
        ring.push(byte);
        drained += 1;
    }
    drop(ring);
    write_reg(REG_INT_CLR, INT_RXFIFO_FULL | INT_RXFIFO_TOUT);
}

pub(crate) fn init_early() {
    UART_INIT.init_once(());
    // Keep the baud rate configured by the boot loader / OpenSBI.
    write_reg(REG_INT_ENA, 0);
    write_reg(REG_INT_CLR, INT_RXFIFO_FULL | INT_RXFIFO_TOUT);

    // Trigger when one byte arrives, and use the timeout so short bursts are
    // not held in the FIFO.
    let conf1 = read_reg(REG_CONF1);
    write_reg(
        REG_CONF1,
        (conf1 & !0xff) | RX_FIFO_FULL_THRHD,
    );
    let tout = read_reg(REG_TOUT_CONF);
    write_reg(
        REG_TOUT_CONF,
        (tout & !(0x3ff << 2 | 1)) | (RX_TOUT_THRHD << 2) | 1,
    );
    write_reg(REG_INT_ENA, INT_RXFIFO_FULL | INT_RXFIFO_TOUT);
}

struct ConsoleIfImpl;

#[impl_plat_interface]
impl ConsoleIf for ConsoleIfImpl {
    /// Writes bytes to the console from input u8 slice.
    ///
    /// TX is delegated to OpenSBI's debug console extension (DBCN). Polling
    /// the UART's `UART_STATUS.txfifo_cnt` field directly occasionally reports
    /// a permanently full FIFO on this board (the loader on hart 0 shares
    /// UART0), which wedges the hart inside `send_byte`. OpenSBI's M-mode
    /// console driver keeps working in that situation, so all kernel output
    /// goes through it. RX still uses the local UART driver below.
    fn write_bytes(bytes: &[u8]) {
        for &c in bytes {
            if c == b'\n' {
                sbi_rt::console_write_byte(b'\r');
            }
            sbi_rt::console_write_byte(c);
        }
    }

    /// Reads bytes from the console into the given mutable slice.
    ///
    /// Returns the number of bytes read.
    fn read_bytes(bytes: &mut [u8]) -> usize {
        let mut count = 0;
        {
            let mut ring = RX_RING.lock();
            while count < bytes.len() {
                let Some(byte) = ring.pop() else { break };
                bytes[count] = byte;
                count += 1;
            }
        }
        // Also poll the FIFO directly: the early console and the first
        // keystrokes may arrive before the IRQ is enabled.
        while count < bytes.len() {
            let Some(byte) = try_recv() else { break };
            bytes[count] = byte;
            count += 1;
        }
        count
    }

    /// Returns the IRQ number for the console, if applicable.
    #[cfg(feature = "irq")]
    fn irq_num() -> Option<usize> {
        Some(crate::config::devices::UART_IRQ)
    }
}
