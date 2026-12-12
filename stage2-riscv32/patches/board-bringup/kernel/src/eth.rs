//! ESP32-S31 gigabit Ethernet: DesignWare GMAC 3.70a + YT8531 RGMII PHY.
//!
//! Stage-3 data path. The driver brings the MAC and the DMA engine up, runs a
//! loopback self-test of the descriptor rings, then uses the real link:
//!
//! 1. a DHCP DISCOVER goes out every few seconds;
//! 2. the RX ring is polled and every frame is decoded.
//!
//! A completed TX descriptor and a received DHCP reply prove both DMA
//! directions. Descriptors and frame buffers come from the internal-SRAM DMA
//! pool (see [`crate::dma`]), so no cache maintenance is needed.
//!
//! References are the Linux port of this chip: `dwmac-esp32s31.c` (RGMII and
//! clock glue), `stmmac` (MAC/DMA/descriptor layout), and the board device
//! tree (`phy-mode = "rgmii-id"`, PHY at address 0, reset on GPIO7).

use core::sync::atomic::Ordering;
use core::time::Duration;

use axhal::mem::{pa, phys_to_virt};

use crate::dma;

// ---------------------------------------------------------------------------
// Register map
// ---------------------------------------------------------------------------

const EMAC_BASE: usize = 0x2035_0000;

const GMAC_CONTROL: usize = EMAC_BASE + 0x0000;
const GMAC_FRAME_FILTER: usize = EMAC_BASE + 0x0004;
const GMAC_HASH_HIGH: usize = EMAC_BASE + 0x0008;
const GMAC_HASH_LOW: usize = EMAC_BASE + 0x000c;
const GMAC_MII_ADDR: usize = EMAC_BASE + 0x0010;
const GMAC_MII_DATA: usize = EMAC_BASE + 0x0014;
const GMAC_VERSION: usize = EMAC_BASE + 0x0020;
const GMAC_DEBUG: usize = EMAC_BASE + 0x0024;
const GMAC_INT_MASK: usize = EMAC_BASE + 0x003c;
const GMAC_ADDR0_HIGH: usize = EMAC_BASE + 0x0040;
const GMAC_ADDR0_LOW: usize = EMAC_BASE + 0x0044;
const GMAC_RGSMIIIS: usize = EMAC_BASE + 0x00d8;

const DMA_BUS_MODE: usize = EMAC_BASE + 0x1000;
const DMA_XMT_POLL_DEMAND: usize = EMAC_BASE + 0x1004;
const DMA_RCV_POLL_DEMAND: usize = EMAC_BASE + 0x1008;
const DMA_RCV_BASE_ADDR: usize = EMAC_BASE + 0x100c;
const DMA_TX_BASE_ADDR: usize = EMAC_BASE + 0x1010;
const DMA_STATUS: usize = EMAC_BASE + 0x1014;
const DMA_CONTROL: usize = EMAC_BASE + 0x1018;
const DMA_INTR_ENA: usize = EMAC_BASE + 0x101c;
const DMA_RX_WATCHDOG: usize = EMAC_BASE + 0x1024;
const DMA_CUR_TX_BUF_ADDR: usize = EMAC_BASE + 0x1050;
const DMA_CUR_RX_BUF_ADDR: usize = EMAC_BASE + 0x1054;
const DMA_HW_FEATURE: usize = EMAC_BASE + 0x1058;

// MMC 发送计数（DWMAC1000 布局）：用来判断 MAC 到底有没有把帧发出去。
const MMC_CONTROL: usize = EMAC_BASE + 0x0700;
const MMC_TX_FRAMECOUNT_GB: usize = EMAC_BASE + 0x0718;
const MMC_TX_UNDERFLOW: usize = EMAC_BASE + 0x0748;
const MMC_RX_FRAMECOUNT_GB: usize = EMAC_BASE + 0x0784;

const CNNT_BASE: usize = 0x2035_9000;
const CNNT_HP_EMAC_CTRL: usize = CNNT_BASE + 0x3c;
const CNNT_EMAC_REF_CTRL: usize = CNNT_BASE + 0x40;
const CNNT_RMII_PAD_CTRL: usize = CNNT_BASE + 0x44;
const CNNT_RMII_CTRL: usize = CNNT_BASE + 0x48;
const CNNT_RX_CTRL: usize = CNNT_BASE + 0x4c;
const CNNT_TX_CTRL: usize = CNNT_BASE + 0x50;
const CNNT_GMAC_CTRL0: usize = CNNT_BASE + 0x60;

const HP_SYS_CLKRST: usize = 0x2058_7000;
const HP_SYS_EMAC_CTRL0: usize = HP_SYS_CLKRST + 0xc8;

const GPIO_BASE: usize = 0x2058_3000;
const IO_MUX_BASE: usize = 0x2058_2000;
const GPIO_FUNC_OUT_SEL: usize = GPIO_BASE + 0xaf4;
const GPIO_FUNC_IN_SEL: usize = GPIO_BASE + 0x2f4;
const GPIO_ENABLE_W1TS: usize = GPIO_BASE + 0x24;
const GPIO_OUT_W1TS: usize = GPIO_BASE + 0x08;
const GPIO_OUT_W1TC: usize = GPIO_BASE + 0x0c;

const SIG_GPIO_OUT: u32 = 256;
const SIG_MDC_OUT: u32 = 108;
const SIG_MDO_OUT: u32 = 109;
const SIG_MDI_IN: u32 = 107;

const PIN_MDC: usize = 5;
const PIN_MDIO: usize = 6;
const PIN_PHY_RST: usize = 7;

/// CNNT pad-group select: bit 1 hands GPIO13..19 to the GMAC, bit 0 hands
/// GPIO20..25 to the SD host. Without it the RGMII pads stay disconnected and
/// the MAC never sees its RX clock, which in turn keeps the DMA soft reset
/// from ever completing.
const CNNT_IO_MUX_CTRL: usize = 0x2058_83f4;
const CNNT_IO_MUX_GMAC: u32 = 1 << 1;

/// An IO-MUX input: the peripheral input is taken from the pad directly.
const IN_SEL_IOMUX: u32 = 0x80;
/// A GPIO-matrix input: bits 8:0 hold the pin number.
const IN_SEL_MATRIX: u32 = 0x200;

/// RGMII receive pins: (GPIO, GPIO-matrix input signal).
const RGMII_INPUTS: [(usize, u32); 6] = [
    (14, 184), // RXC
    (15, 178), // RX_CTL / RXDV
    (19, 179), // RXD0
    (18, 180), // RXD1
    (17, 181), // RXD2
    (16, 182), // RXD3
];
/// RGMII transmit pins (IO MUX function 2, no matrix route needed).
const RGMII_OUTPUTS: [usize; 6] = [13, 12, 8, 9, 10, 11]; // TXC, TX_CTL, TXD0..3

/// GPIO-matrix input signal of the GMAC transmit clock. The receive signals
/// are 178 (RXDV), 179..182 (RXD0..3) and 184 (RX_CLK); 183 is RXER, and the
/// TX clock input is 185 (the MAC takes it back from the TXC pad).
const SIG_GMAC_TX_CLK: u32 = 185;

/// MDC divider for the ~100 MHz CSR clock: 5 = divide by 124 (~0.8 MHz).
const MDIO_CSRCLK: u32 = 5;

/// 40 MHz crystal, the parent of the MPLL.
const XTAL_HZ: u64 = 40_000_000;

// MAC control bits.
const MAC_RE: u32 = 1 << 0;
const MAC_TE: u32 = 1 << 1;
const MAC_DM: u32 = 1 << 11;
const MAC_FES: u32 = 1 << 14;
const MAC_PS: u32 = 1 << 15;
const MAC_LM: u32 = 1 << 12;
const MAC_DCRS: u32 = 1 << 16;
const MAC_BE: u32 = 1 << 21;
const MAC_JD: u32 = 1 << 22;

// Frame filter bits.
const FF_PR: u32 = 1 << 0;
const FF_RA: u32 = 1 << 31;

// DMA bus mode.
const DMA_SWR: u32 = 1 << 0;
const DMA_ATDS: u32 = 1 << 7;
const DMA_USP: u32 = 1 << 23;
const DMA_AAL: u32 = 1 << 25;

// DMA operation mode.
const DMA_OP_SR: u32 = 1 << 1;
const DMA_OP_ST: u32 = 1 << 13;
/// Transmit store-and-forward: the DMA hands a frame to the MAC only when the
/// whole frame sits in the TX FIFO.  Bit 21 of DMA_CONTROL (stmmac calls it
/// DMA_CONTROL_TSF); bit 25 is the TSO enable, not this.
const DMA_OP_TSF: u32 = 1 << 21;
/// Flush the transmit FIFO.  The MAC reads the FIFO from the head and looks
/// for the SOP marker; stale words from before the reset leave it waiting for
/// a start of packet that never comes.
const DMA_OP_FTF: u32 = 1 << 20;
/// Receive threshold 128 bytes (RTC field, bits 4:3).
const DMA_OP_RTC_128: u32 = 0x18;
/// Transmit threshold 64 bytes (TTC field, bits 16:14).  A complete frame
/// that stays below the threshold is never handed to the MAC, which then waits
/// for a start of packet forever, so keep it at the minimum.
const DMA_OP_TTC_64: u32 = 0;

// Descriptor status bits (enhanced and normal share these positions).
const DES0_OWN: u32 = 1 << 31;
const DES0_ES: u32 = 1 << 15;
const DES0_LS: u32 = 1 << 8;
const DES0_FL_SHIFT: u32 = 16;
const DES0_FL_MASK: u32 = 0x3fff << DES0_FL_SHIFT;

// TX descriptor control bits.
const TDES0_FS: u32 = 1 << 28;
const TDES0_LS: u32 = 1 << 29;
/// Enhanced TX descriptor: second address chained (TDES3 points at the next
/// descriptor).  ESP-IDF's ESP32-S31 EMAC driver sets this on every TX
/// descriptor; a ring-only descriptor with TDES3 = 0 leaves the DMA without a
/// next address and the transmit engine never starts.
const TDES0_TCH: u32 = 1 << 24;
/// Enhanced RX descriptor: second address chained (RDES3 = next descriptor).
const ERDES1_SAC: u32 = 1 << 14;

const RX_DESCS: usize = 16;
const TX_DESCS: usize = 8;
const BUF_SIZE: usize = 1536;
/// Largest descriptor: the alternate (enhanced) size is 8 words.
const DESC_MAX_SIZE: usize = 32;

/// Locally administered address; the chip has no MAC in efuse we can rely on.
const MAC_ADDR: [u8; 6] = [0x02, 0x53, 0x31, 0x00, 0x00, 0x01];

const ETH_TYPE_IPV4: u16 = 0x0800;
const ETH_TYPE_ARP: u16 = 0x0806;
const ETH_TYPE_TEST: u16 = 0x88b5;

// ---------------------------------------------------------------------------
// MMIO helpers
// ---------------------------------------------------------------------------

#[inline]
fn mmio(addr: usize) -> usize {
    phys_to_virt(pa!(addr)).as_usize()
}

#[inline]
fn rd(addr: usize) -> u32 {
    unsafe { core::ptr::read_volatile(mmio(addr) as *const u32) }
}

#[inline]
fn wr(addr: usize, value: u32) {
    unsafe { core::ptr::write_volatile(mmio(addr) as *mut u32, value) }
}

fn log(msg: &str) {
    axhal::console::write_bytes(msg.as_bytes());
}

#[inline]
fn dget(base: usize, stride: usize, idx: usize, word: usize) -> u32 {
    unsafe { core::ptr::read_volatile((base + idx * stride + word * 4) as *const u32) }
}

#[inline]
fn dset(base: usize, stride: usize, idx: usize, word: usize, value: u32) {
    unsafe { core::ptr::write_volatile((base + idx * stride + word * 4) as *mut u32, value) }
}

// ---------------------------------------------------------------------------
// Clock, pads, MDIO and PHY
// ---------------------------------------------------------------------------

fn io_mux(pin: usize, func: u32, input: bool) {
    let addr = IO_MUX_BASE + 4 * pin;
    let mut v = rd(addr);
    v = (v & !(0x7 << 12)) | (func << 12);
    v = (v & !(0x3 << 10)) | (2 << 10); // drive strength
    // Keep the input buffer on for every RGMII pad: the CNNT pads feed the
    // MAC's clock and data paths back through it, so clearing FUN_IE on an
    // output pad can starve the MAC's transmit engine even though the pad
    // itself still toggles.
    let _ = input;
    v |= 1 << 9;
    wr(addr, v);
}

fn gpio_matrix_out(pin: usize, signal: u32) {
    wr(GPIO_FUNC_OUT_SEL + 4 * pin, signal);
    wr(GPIO_ENABLE_W1TS, 1 << pin);
}

fn gpio_matrix_in(pin: usize, signal: u32) {
    // The vendor pinctrl binding routes the RGMII inputs with MATRIX_IN /
    // IOMUX_IN, i.e. "matrix input, from this pin" (0x200 | pin); the plain
    // IO MUX route (0x80) leaves the GMAC without its RX clock and data.
    wr(GPIO_FUNC_IN_SEL + 4 * signal as usize, IN_SEL_MATRIX | pin as u32);
}

/// Enables the EMAC bus clock and pulses the block reset.
fn clock_init() {
    let v = rd(HP_SYS_EMAC_CTRL0);
    wr(HP_SYS_EMAC_CTRL0, v | 1);

    let v = rd(CNNT_HP_EMAC_CTRL);
    wr(CNNT_HP_EMAC_CTRL, v | (1 << 1));
    for _ in 0..10_000 {
        core::hint::spin_loop();
    }
    wr(CNNT_HP_EMAC_CTRL, v & !(1 << 1));
}

/// RGMII interface mode, pad clocks and pins, exactly as the Linux glue does.
fn rgmii_init() {
    // GPIO13..19 only reach the GMAC when CNNT selects the pad group.
    let sel = rd(CNNT_IO_MUX_CTRL);
    wr(CNNT_IO_MUX_CTRL, sel | CNNT_IO_MUX_GMAC);

    for (pin, sig) in RGMII_INPUTS {
        io_mux(pin, 2, true);
        gpio_matrix_in(pin, sig);
    }
    for pin in RGMII_OUTPUTS {
        io_mux(pin, 2, false);
    }
    // The vendor device tree keeps the TX clock inside the SoC: the glue feeds
    // the MAC from EMAC_REF and only drives TXC out on the pad, so the TX clock
    // matrix input (signal 185) is left untouched.

    // Interface mode: RGMII.
    let mut v = rd(CNNT_GMAC_CTRL0);
    v = (v & !(0x7 << 2)) | (1 << 2);
    wr(CNNT_GMAC_CTRL0, v);

    // No RMII pad clocks; the RMII clock pad drives the PHY reference.
    let mut v = rd(CNNT_RMII_PAD_CTRL);
    v &= !((1 << 1) | (1 << 2));
    wr(CNNT_RMII_PAD_CTRL, v);

    let mut v = rd(CNNT_RMII_CTRL);
    v = (v & !((1 << 0) | (1 << 1) | (1 << 2))) | (1 << 2);
    wr(CNNT_RMII_CTRL, v);

    // RX clock from the RX_CLK pad, 180 degrees for the RGMII setup margin.
    let mut v = rd(CNNT_RX_CTRL);
    v &= !((1 << 0) | (1 << 1) | (1 << 2) | (1 << 3));
    v |= (1 << 0) | (1 << 2) | (1 << 3);
    wr(CNNT_RX_CTRL, v);

    // TX clock: only the 180 degree variant is enabled.
    let mut v = rd(CNNT_TX_CTRL);
    v &= !((1 << 0) | (1 << 2) | (1 << 3));
    v |= 1 << 3;
    wr(CNNT_TX_CTRL, v);
}

/// RGMII TX clock: 125 MHz at 1000M, 25 MHz at 100M, 2.5 MHz at 10M. The
/// divider field holds DIV_NUM, so the real divider is DIV_NUM + 1. The
/// source is the MPLL, whose rate the firmware programs for the PSRAM.
fn set_ref_clock(hz: u32) {
    let div = (mpll_hz() as u32 / hz).clamp(1, 256);
    let mut v = rd(CNNT_EMAC_REF_CTRL);
    v &= !(0x3 | (0xff << 8) | (1 << 2));
    v |= (div - 1) << 8; // source stays MPLL (0)
    v |= 1 << 2; // gate on
    wr(CNNT_EMAC_REF_CTRL, v);
}

/// MPLL = XTAL * (FB + 1) / (REF + 1), from LP_AONCLKRST.
fn mpll_hz() -> u64 {
    const LP_MSPI_DIV: usize = 0x2070_1054;
    let v = rd(LP_MSPI_DIV);
    let fb = ((v >> 3) & 0x1f) as u64 + 1;
    let rf = (v & 0x7) as u64 + 1;
    XTAL_HZ * fb / rf
}

fn mdio_init() {
    io_mux(PIN_MDC, 1, false);
    io_mux(PIN_MDIO, 1, true);
    gpio_matrix_out(PIN_MDC, SIG_MDC_OUT);
    gpio_matrix_out(PIN_MDIO, SIG_MDO_OUT);
    // MDIO is the one GMAC signal that goes through the GPIO matrix.
    wr(
        GPIO_FUNC_IN_SEL + 4 * SIG_MDI_IN as usize,
        IN_SEL_MATRIX | PIN_MDIO as u32,
    );
}

fn phy_reset() {
    io_mux(PIN_PHY_RST, 1, false);
    wr(GPIO_FUNC_OUT_SEL + 4 * PIN_PHY_RST, SIG_GPIO_OUT);
    wr(GPIO_ENABLE_W1TS, 1 << PIN_PHY_RST);
    // YT8531 reset is active low: 10 ms low, then 50 ms before MDIO.
    wr(GPIO_OUT_W1TC, 1 << PIN_PHY_RST);
    axtask::sleep(Duration::from_millis(10));
    wr(GPIO_OUT_W1TS, 1 << PIN_PHY_RST);
    axtask::sleep(Duration::from_millis(50));
}

fn mdio_cmd(dev: u32, reg: u32, write: bool) -> u32 {
    (dev << 11) | (reg << 6) | (MDIO_CSRCLK << 2) | ((write as u32) << 1)
}

fn mdio_wait_idle() -> bool {
    for _ in 0..200_000 {
        if rd(GMAC_MII_ADDR) & 1 == 0 {
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

fn mdio_read(dev: u32, reg: u32) -> Result<u16, ()> {
    if !mdio_wait_idle() {
        return Err(());
    }
    wr(GMAC_MII_ADDR, mdio_cmd(dev, reg, false) | 1);
    if !mdio_wait_idle() {
        return Err(());
    }
    Ok((rd(GMAC_MII_DATA) & 0xffff) as u16)
}

fn mdio_write(dev: u32, reg: u32, value: u16) -> Result<(), ()> {
    if !mdio_wait_idle() {
        return Err(());
    }
    wr(GMAC_MII_DATA, value as u32);
    wr(GMAC_MII_ADDR, mdio_cmd(dev, reg, true) | 1);
    if !mdio_wait_idle() {
        return Err(());
    }
    Ok(())
}

fn phy_ext_read(dev: u32, ext: u16) -> Result<u16, ()> {
    mdio_write(dev, 0x1e, ext)?;
    mdio_read(dev, 0x1f)
}

fn phy_ext_write(dev: u32, ext: u16, value: u16) -> Result<(), ()> {
    mdio_write(dev, 0x1e, ext)?;
    mdio_write(dev, 0x1f, value)
}

fn find_phy() -> Option<u32> {
    for addr in 0..32u32 {
        let id1 = mdio_read(addr, 2).unwrap_or(0xffff);
        let id2 = mdio_read(addr, 3).unwrap_or(0xffff);
        if id2 != 0xffff && (id1 != 0xffff || id2 != 0) {
            log(&alloc::format!(
                "[s31-eth] PHY at addr {addr}: id1=0x{id1:04x} id2=0x{id2:04x}\r\n"
            ));
            return Some(addr);
        }
    }
    None
}

/// YT8531 quirks: autoneg off after reset, and the RGMII delays that
/// `phy-mode = "rgmii-id"` asks for.
fn yt8531_patch(addr: u32) {
    if let Ok(mut bmcr) = mdio_read(addr, 0) {
        bmcr |= 1 << 12; // autoneg enable
        bmcr &= !(1 << 9); // restart later
        let _ = mdio_write(addr, 0, bmcr);
    }
    if let Ok(mut v) = phy_ext_read(addr, 0xa001) {
        v |= 1 << 8; // RX clock delay
        let _ = phy_ext_write(addr, 0xa001, v);
    }
    if let Ok(mut v) = phy_ext_read(addr, 0xa003) {
        v = (v & !0x00ff) | (13 << 4) | 13; // TX and RX ~1.95 ns
        let _ = phy_ext_write(addr, 0xa003, v);
    }
}

fn phy_start_autoneg(addr: u32) {
    let _ = mdio_write(addr, 4, 0x01e1); // 10/100 full and half
    let _ = mdio_write(addr, 9, 0x0200); // 1000BASE-T full duplex
    let _ = mdio_write(addr, 0, 0x1300); // autoneg enable + restart
}

/// Reads the resolved link from the PHY: (up, speed, full duplex).
fn phy_link(addr: u32) -> (bool, u32, bool) {
    let bmsr = mdio_read(addr, 1).unwrap_or(0);
    if bmsr & (1 << 2) == 0 {
        return (false, 0, false);
    }
    let gb = mdio_read(addr, 0x0f).unwrap_or(0);
    if gb & (1 << 15) != 0 {
        return (true, 1000, true);
    }
    let full = bmsr & (1 << 13) != 0;
    if bmsr & (1 << 6) != 0 {
        (true, 100, full)
    } else if bmsr & (1 << 5) != 0 {
        (true, 10, full)
    } else {
        (true, 100, full)
    }
}

// ---------------------------------------------------------------------------
// Driver
// ---------------------------------------------------------------------------

/// Polled DWMAC driver: the descriptor rings live in internal SRAM, so no
/// cache maintenance is involved.
pub struct Eth {
    rx_base: usize,
    rx_stride: usize,
    tx_base: usize,
    tx_stride: usize,
    rx_ring_paddr: usize,
    tx_ring_paddr: usize,
    rx_buf_paddr: usize,
    rx_buf_vaddr: usize,
    tx_buf_paddr: usize,
    tx_buf_vaddr: usize,
    rx_cur: usize,
    tx_head: usize,
    pub mac: [u8; 6],
    pub phy_addr: u32,
    pub link_up: bool,
    pub speed: u32,
    pub duplex_full: bool,
    pub tx_frames: u32,
    pub tx_errors: u32,
    pub rx_frames: u32,
    pub rx_errors: u32,
}

impl Eth {
    /// Powers the MAC up and brings the link and the DMA engine online.
    pub fn new() -> Option<Eth> {
        log("[s31-eth] GMAC 3.70a: clock, RGMII pads and PHY reset\r\n");
        clock_init();
        rgmii_init();
        log(&alloc::format!(
            "[s31-eth] MPLL={} MHz ref_ctrl=0x{:08x}\r\n",
            mpll_hz() / 1_000_000,
            rd(CNNT_EMAC_REF_CTRL)
        ));
        set_ref_clock(125_000_000);
        mdio_init();
        phy_reset();

        let phy_addr = find_phy()?;
        let _ = mdio_write(phy_addr, 0, 0x8000); // PHY soft reset
        axtask::sleep(Duration::from_millis(100));
        yt8531_patch(phy_addr);
        phy_start_autoneg(phy_addr);
        log("[s31-eth] autoneg started, waiting for the link...\r\n");

        let mut link = (false, 0u32, false);
        for _ in 0..60 {
            link = phy_link(phy_addr);
            if link.0 {
                break;
            }
            axtask::sleep(Duration::from_millis(100));
        }
        if !link.0 {
            log(&alloc::format!(
                "[s31-eth] link down (BMSR=0x{:04x}), DMA test continues\r\n",
                mdio_read(phy_addr, 1).unwrap_or(0)
            ));
        } else {
            log(&alloc::format!(
                "[s31-eth] LINK UP: {} Mbps {} duplex\r\n",
                link.1,
                if link.2 { "full" } else { "half" }
            ));
        }

        let mut eth = Eth {
            rx_base: 0,
            rx_stride: DESC_MAX_SIZE,
            tx_base: 0,
            tx_stride: DESC_MAX_SIZE,
            rx_ring_paddr: 0,
            tx_ring_paddr: 0,
            rx_buf_paddr: 0,
            rx_buf_vaddr: 0,
            tx_buf_paddr: 0,
            tx_buf_vaddr: 0,
            rx_cur: 0,
            tx_head: 0,
            mac: MAC_ADDR,
            phy_addr,
            link_up: true,
            speed: link.1,
            duplex_full: link.2,
            tx_frames: 0,
            tx_errors: 0,
            rx_frames: 0,
            rx_errors: 0,
        };

        if !eth.alloc_rings() {
            log("[s31-eth] out of DMA memory in the SRAM pool\r\n");
            return None;
        }
        // The DMA software reset also resets the MAC side of the block (its
        // control and filter registers read back zero afterwards), so the DMA
        // comes first and the MAC is configured once the reset is done.
        eth.dma_init();
        eth.mac_init();
        eth.apply_link();
        Some(eth)
    }

    fn alloc_rings(&mut self) -> bool {
        let Some(rings) = dma::alloc_coherent(RX_DESCS * DESC_MAX_SIZE + TX_DESCS * DESC_MAX_SIZE, 64)
        else {
            return false;
        };
        let Some(rx_buf) = dma::alloc_coherent(RX_DESCS * BUF_SIZE, 64) else {
            return false;
        };
        let Some(tx_buf) = dma::alloc_coherent(TX_DESCS * BUF_SIZE, 64) else {
            return false;
        };

        self.rx_base = rings.vaddr;
        self.tx_base = rings.vaddr + RX_DESCS * DESC_MAX_SIZE;
        self.rx_ring_paddr = rings.paddr;
        self.tx_ring_paddr = rings.paddr + RX_DESCS * DESC_MAX_SIZE;
        self.rx_buf_paddr = rx_buf.paddr;
        self.rx_buf_vaddr = rx_buf.vaddr;
        self.tx_buf_paddr = tx_buf.paddr;
        self.tx_buf_vaddr = tx_buf.vaddr;

        log(&alloc::format!(
            "[s31-eth] DMA rings in SRAM: rx=0x{:08x} tx=0x{:08x} size={} KiB\r\n",
            rings.paddr,
            rings.paddr + RX_DESCS * DESC_MAX_SIZE,
            (rings.size + rx_buf.size + tx_buf.size) / 1024
        ));
        true
    }

    fn mac_init(&mut self) {
        let version = rd(GMAC_VERSION);
        let hw = rd(DMA_HW_FEATURE);
        log(&alloc::format!(
            "[s31-eth] MAC version=0x{version:08x} DMA hw_feature=0x{hw:08x} enh={}\r\n",
            (hw >> 24) & 1
        ));

        let mut ctrl = rd(GMAC_CONTROL);
        ctrl |= MAC_BE | MAC_JD | MAC_DCRS;
        wr(GMAC_CONTROL, ctrl);

        // Perfect filter for our station address.
        let [m0, m1, m2, m3, m4, m5] = self.mac;
        wr(
            GMAC_ADDR0_HIGH,
            ((m5 as u32) << 8 | m4 as u32) | (1 << 31),
        );
        wr(
            GMAC_ADDR0_LOW,
            (m3 as u32) << 24 | (m2 as u32) << 16 | (m1 as u32) << 8 | m0 as u32,
        );

        // Bring-up receives everything; the stack filters later.
        wr(GMAC_HASH_HIGH, 0);
        wr(GMAC_HASH_LOW, 0);
        wr(GMAC_FRAME_FILTER, FF_PR | FF_RA);

        // Mask RGMII/PCS link and timestamp interrupts; the driver polls.
        wr(GMAC_INT_MASK, (1 << 0) | (1 << 1) | (1 << 2) | (1 << 9));

        log(&alloc::format!(
            "[s31-eth] mac_init done: ctrl=0x{:08x} addr0=0x{:08x}/0x{:08x} ff=0x{:08x}\r\n",
            rd(GMAC_CONTROL),
            rd(GMAC_ADDR0_HIGH),
            rd(GMAC_ADDR0_LOW),
            rd(GMAC_FRAME_FILTER)
        ));
    }

    fn rx_ring_init(&mut self) {
        for i in 0..RX_DESCS {
            let buf = self.rx_buf_paddr + i * BUF_SIZE;
            let next = self.rx_ring_paddr + ((i + 1) % RX_DESCS) * self.rx_stride;
            // Chained: RDES3 holds the next descriptor, RDES1 bit 14 marks it.
            dset(self.rx_base, self.rx_stride, i, 3, next as u32);
            dset(self.rx_base, self.rx_stride, i, 2, buf as u32);
            dset(self.rx_base, self.rx_stride, i, 1, BUF_SIZE as u32 | ERDES1_SAC);
            dset(self.rx_base, self.rx_stride, i, 0, DES0_OWN);
        }
        self.rx_cur = 0;
    }

    fn tx_ring_init(&mut self) {
        for i in 0..TX_DESCS {
            for w in 0..4 {
                dset(self.tx_base, self.tx_stride, i, w, 0);
            }
            let next = self.tx_ring_paddr + ((i + 1) % TX_DESCS) * self.tx_stride;
            dset(self.tx_base, self.tx_stride, i, 3, next as u32);
        }
        self.tx_head = 0;
    }

    fn dma_init(&mut self) {
        // 1. Software reset. A revision that does not run its DMA clock keeps
        //    SWR set, so log the value and never let it block the bring-up:
        //    the loader never used the DMA, the block reset already cleared
        //    the registers.
        let before = rd(DMA_BUS_MODE);
        wr(DMA_BUS_MODE, before | DMA_SWR);
        let mut after = before;
        let mut waited = 0u32;
        for _ in 0..100 {
            after = rd(DMA_BUS_MODE);
            if after & DMA_SWR == 0 {
                break;
            }
            axtask::sleep(Duration::from_millis(1));
            waited += 1;
        }
        log(&alloc::format!(
            "[s31-eth] DMA reset: before=0x{before:08x} after=0x{after:08x} waited={waited}ms \
             emac_sys=0x{:08x} cnnt_ref=0x{:08x} gmac=0x{:08x} mac_debug=0x{:08x}\r\n",
            rd(HP_SYS_EMAC_CTRL0),
            rd(CNNT_EMAC_REF_CTRL),
            rd(CNNT_GMAC_CTRL0),
            rd(GMAC_DEBUG)
        ));
        if after & DMA_SWR != 0 {
            wr(DMA_BUS_MODE, after & !DMA_SWR);
        }

        // 2. Burst length 16 in both directions, address-aligned beats.
        //    The alternate descriptor size is fixed by the hardware.
        let hw = rd(DMA_HW_FEATURE);
        let enh = hw == 0 || (hw >> 24) & 1 != 0;
        self.rx_stride = if enh { 32 } else { 16 };
        self.tx_stride = self.rx_stride;
        let mut bus = (16 << 8) | (16 << 17) | DMA_USP | DMA_AAL;
        if enh {
            bus |= DMA_ATDS;
        }
        wr(DMA_BUS_MODE, bus);

        // 3. Descriptor rings. The DMA needs the physical addresses; the CPU
        //    reaches the same memory through the MMIO window.
        self.rx_ring_init();
        self.tx_ring_init();
        wr(DMA_RCV_BASE_ADDR, self.rx_ring_paddr as u32);
        wr(DMA_TX_BASE_ADDR, self.tx_ring_paddr as u32);

        // 4. Flush the transmit FIFO.  Leftover words keep the MAC waiting for
        //    a start-of-packet marker that never arrives (TFCSTS = 2 with a
        //    non-empty FIFO and no frame count), so do it before any traffic.
        let level_before = (rd(DMA_STATUS) >> 16) & 0x1ff;
        wr(DMA_CONTROL, rd(DMA_CONTROL) | DMA_OP_FTF);
        let mut flush_waited = 0u32;
        for _ in 0..200_000 {
            if rd(DMA_CONTROL) & DMA_OP_FTF == 0 {
                break;
            }
            flush_waited += 1;
            core::hint::spin_loop();
        }
        log(&alloc::format!(
            "[s31-eth] tx fifo flush: level {} -> {}, waited={}\r\n",
            level_before,
            (rd(DMA_STATUS) >> 16) & 0x1ff,
            flush_waited
        ));

        // 5. Threshold mode for RX: the RX FIFO is smaller than a 1500-byte
        //    frame, so store-and-forward cannot be used there.  TX uses
        //    store-and-forward: it keeps a partially fetched frame away from
        //    the MAC, which otherwise aborts on a FIFO underflow and never
        //    writes a status back.  Flow control stays off (needs a 4 KiB FIFO).
        let op = DMA_OP_RTC_128 | DMA_OP_TTC_64 | DMA_OP_TSF;
        wr(DMA_CONTROL, op);
        wr(DMA_RX_WATCHDOG, 0);
        wr(DMA_INTR_ENA, 0);

        // 5. Start the DMA and the MAC.
        wr(DMA_CONTROL, op | DMA_OP_SR | DMA_OP_ST);
        wr(DMA_RCV_POLL_DEMAND, 1);
        let mut ctrl = rd(GMAC_CONTROL);
        ctrl |= MAC_RE | MAC_TE;
        wr(GMAC_CONTROL, ctrl);

        axtask::sleep(Duration::from_millis(5));
        log(&alloc::format!(
            "[s31-eth] DMA up: bus_mode=0x{:08x} op=0x{:08x} status=0x{:08x} \
             cur_rx=0x{:08x} cur_tx=0x{:08x} mac_ctrl=0x{:08x} ff=0x{:08x}\r\n",
            rd(DMA_BUS_MODE),
            rd(DMA_CONTROL),
            rd(DMA_STATUS),
            rd(DMA_CUR_RX_BUF_ADDR),
            rd(DMA_CUR_TX_BUF_ADDR),
            rd(GMAC_CONTROL),
            rd(GMAC_FRAME_FILTER)
        ));
    }

    /// Programs the MAC and the TX clock for the negotiated speed.
    fn apply_link(&mut self) {
        let hz = match self.speed {
            1000 => 125_000_000,
            100 => 25_000_000,
            _ => 2_500_000,
        };
        set_ref_clock(hz);

        let mut ctrl = rd(GMAC_CONTROL);
        ctrl &= !(MAC_PS | MAC_FES | MAC_DM);
        if self.speed != 1000 {
            ctrl |= MAC_PS; // MII timing for 10/100
        }
        if self.speed == 100 {
            ctrl |= MAC_FES;
        }
        if self.duplex_full {
            ctrl |= MAC_DM;
        }
        wr(GMAC_CONTROL, ctrl);
        log(&alloc::format!(
            "[s31-eth] speed {} Mb/s: ref_ctrl=0x{:08x} mac_ctrl=0x{:08x}\r\n",
            self.speed,
            rd(CNNT_EMAC_REF_CTRL),
            rd(GMAC_CONTROL)
        ));
    }

    /// Re-reads the PHY and applies a speed change.
    pub fn poll_link(&mut self) {
        let (up, speed, full) = phy_link(self.phy_addr);
        if up != self.link_up || (up && speed != self.speed) {
            log(&alloc::format!(
                "[s31-eth] link {}: {} Mbps {} duplex\r\n",
                if up { "up" } else { "down" },
                speed,
                if full { "full" } else { "half" }
            ));
            self.link_up = up;
            self.speed = speed;
            self.duplex_full = full;
            if up {
                self.apply_link();
            }
        }
    }

    /// Fills the next TX descriptor and rings the doorbell.
    fn start_tx(&mut self, frame: &[u8]) -> Option<usize> {
        if frame.len() > BUF_SIZE {
            return None;
        }
        let i = self.tx_head;
        let va = self.tx_buf_vaddr + i * BUF_SIZE;
        unsafe {
            core::ptr::copy_nonoverlapping(frame.as_ptr(), va as *mut u8, frame.len());
        }
        let buf = self.tx_buf_paddr + i * BUF_SIZE;
        dset(self.tx_base, self.tx_stride, i, 1, frame.len() as u32);
        dset(self.tx_base, self.tx_stride, i, 2, buf as u32);
        // des3 keeps the next-descriptor address written by tx_ring_init.
        let mut des0 = DES0_OWN | TDES0_FS | TDES0_LS | TDES0_TCH;
        dset(self.tx_base, self.tx_stride, i, 0, des0);
        // The descriptor is in normal memory and the doorbell is device
        // memory: order the two before the DMA may read them.
        core::sync::atomic::fence(Ordering::SeqCst);
        wr(DMA_XMT_POLL_DEMAND, 1);
        Some(i)
    }

    /// Waits for the DMA to release a descriptor, re-ringing the doorbell
    /// between rounds in case it polled before the owner bit was visible.
    fn wait_tx(&mut self, i: usize, rounds: u32) -> bool {
        for _ in 0..rounds {
            for _ in 0..200_000 {
                if dget(self.tx_base, self.tx_stride, i, 0) & DES0_OWN == 0 {
                    let status = dget(self.tx_base, self.tx_stride, i, 0);
                    self.tx_head = (i + 1) % TX_DESCS;
                    if status & DES0_ES != 0 {
                        self.tx_errors += 1;
                        log(&alloc::format!("[s31-eth] tx error: tdes0=0x{status:08x}\r\n"));
                        return false;
                    }
                    self.tx_frames += 1;
                    dset(self.tx_base, self.tx_stride, i, 0, 0);
                    return true;
                }
                core::hint::spin_loop();
            }
            core::sync::atomic::fence(Ordering::SeqCst);
            wr(DMA_XMT_POLL_DEMAND, 1);
        }
        self.tx_errors += 1;
        // 发送超时时把 MMC 的发送计数与 FIFO 水位打出来：
        // 帧计数不增长说明 MAC 根本没发；下溢计数增长说明 DMA 没喂够数据。
        log(&alloc::format!(
            "[s31-eth] tx timeout: tdes0=0x{:08x} dma_status=0x{:08x} cur_tx=0x{:08x} \
             mac_debug=0x{:08x} mmc_tx_frames={} mmc_tx_underflow={} tx_fifo_level={}\r\n",
            dget(self.tx_base, self.tx_stride, i, 0),
            rd(DMA_STATUS),
            rd(DMA_CUR_TX_BUF_ADDR),
            rd(GMAC_DEBUG),
            rd(MMC_TX_FRAMECOUNT_GB),
            rd(MMC_TX_UNDERFLOW),
            (rd(DMA_STATUS) >> 16) & 0x1ff
        ));
        false
    }

    /// Samples the transmit state for ~80 ms: if `GMAC_DEBUG` keeps changing,
    /// the MAC's transmit side is clocked and only the frame hand-over is
    /// wrong; a frozen value means the MAC never gets a tx clock.
    fn trace_tx(&mut self) {
        let mut line = alloc::string::String::new();
        for n in 0..8 {
            line.push_str(&alloc::format!(
                " {n}:{:08x}/{:08x}",
                rd(GMAC_DEBUG),
                rd(DMA_STATUS)
            ));
            axtask::sleep(Duration::from_millis(10));
        }
        log(&alloc::format!(
            "[s31-eth] tx trace (debug/status):{line} mmc_frames={}\r\n",
            rd(MMC_TX_FRAMECOUNT_GB)
        ));
    }

    /// Queues one frame and waits for the DMA to release the descriptor.
    pub fn send_frame(&mut self, frame: &[u8]) -> bool {
        let Some(i) = self.start_tx(frame) else {
            return false;
        };
        if self.tx_errors == 0 {
            self.trace_tx();
        }
        if self.wait_tx(i, 4) {
            return true;
        }
        // Keep the serial log usable while the transmit path is dormant.
        if self.tx_errors <= 2 {
            log(&alloc::format!(
                "[s31-eth] tx timeout: tdes0=0x{:08x} dma_status=0x{:08x} cur_tx=0x{:08x} \
                 mac_debug=0x{:08x} mac_ctrl=0x{:08x}\r\n",
                dget(self.tx_base, self.tx_stride, i, 0),
                rd(DMA_STATUS),
                rd(DMA_CUR_TX_BUF_ADDR),
                rd(GMAC_DEBUG),
                rd(GMAC_CONTROL)
            ));
        }
        false
    }

    /// Returns one received frame, copying it into `out`.
    pub fn poll_rx(&mut self, out: &mut [u8]) -> Option<usize> {
        let i = self.rx_cur;
        let des0 = dget(self.rx_base, self.rx_stride, i, 0);
        if des0 & DES0_OWN != 0 {
            return None;
        }
        let len = ((des0 & DES0_FL_MASK) >> DES0_FL_SHIFT) as usize;
        let ok = des0 & DES0_ES == 0 && des0 & DES0_LS != 0 && len <= BUF_SIZE;

        let va = self.rx_buf_vaddr + i * BUF_SIZE;
        let copy = len.min(out.len());
        if ok && copy > 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(va as *const u8, out.as_mut_ptr(), copy);
            }
        }

        // Re-arm the descriptor before the next poll.  The chained next
        // address stays as the ring walk depends on it.
        let buf = self.rx_buf_paddr + i * BUF_SIZE;
        let next = self.rx_ring_paddr + self.rx_stride * i;
        dset(self.rx_base, self.rx_stride, i, 3, next as u32);
        dset(self.rx_base, self.rx_stride, i, 2, buf as u32);
        dset(self.rx_base, self.rx_stride, i, 1, BUF_SIZE as u32 | ERDES1_SAC);
        dset(self.rx_base, self.rx_stride, i, 0, DES0_OWN);
        wr(DMA_RCV_POLL_DEMAND, 1);
        self.rx_cur = (i + 1) % RX_DESCS;

        if !ok {
            self.rx_errors += 1;
            log(&alloc::format!(
                "[s31-eth] rx error: rdes0=0x{des0:08x} len={len}\r\n"
            ));
            return None;
        }
        self.rx_frames += 1;
        Some(copy)
    }

    /// Samples the TXC (GPIO13) and RXC (GPIO14) pad levels: a static level
    /// means the CNNT clock generator (TXC) or the PHY link clock (RXC) is not
    /// running, which would leave the MAC's frame engine without a clock.
    fn probe_pad_clock(&mut self) {
        const GPIO_IN: usize = GPIO_BASE + 0x64;
        let mut tx_edges = 0u32;
        let mut rx_edges = 0u32;
        let mut last = rd(GPIO_IN);
        for _ in 0..20_000 {
            let v = rd(GPIO_IN);
            if (v ^ last) & (1 << 13) != 0 {
                tx_edges += 1;
            }
            if (v ^ last) & (1 << 14) != 0 {
                rx_edges += 1;
            }
            last = v;
            core::hint::spin_loop();
        }
        log(&alloc::format!(
            "[s31-eth] pad clock: txc_edges={tx_edges} rxc_edges={rx_edges} in=0x{last:08x} \
             tx_ctrl=0x{:08x} rx_ctrl=0x{:08x}\r\n",
            rd(CNNT_TX_CTRL),
            rd(CNNT_RX_CTRL)
        ));
    }

    /// Sweeps the clock/reset gate bits of the two EMAC control registers that
    /// the driver does not use, looking for the one that brings the frame
    /// engine alive (both directions are dead, so the MAC clock domain is the
    /// prime suspect).
    fn probe_clock_gates(&mut self) {
        let hp = rd(HP_SYS_EMAC_CTRL0);
        let cnnt = rd(CNNT_HP_EMAC_CTRL);
        log(&alloc::format!(
            "[s31-eth] gates: hp=0x{hp:08x} cnnt=0x{cnnt:08x} ref=0x{:08x}\r\n",
            rd(CNNT_EMAC_REF_CTRL)
        ));

        let mut frame = [0u8; 64];
        frame[0..6].fill(0xff);
        frame[6..12].copy_from_slice(&self.mac);
        for (i, b) in frame.iter_mut().enumerate().skip(12) {
            *b = i as u8;
        }

        for (reg, name, base) in [
            (HP_SYS_EMAC_CTRL0, "hp", hp),
            (CNNT_HP_EMAC_CTRL, "cnnt", cnnt),
        ] {
            for bit in 0..12u32 {
                if base & (1 << bit) != 0 {
                    continue;
                }
                wr(reg, base | (1 << bit));
                self.tx_ring_init();
                wr(DMA_TX_BASE_ADDR, self.tx_ring_paddr as u32);
                wr(DMA_CONTROL, rd(DMA_CONTROL) | DMA_OP_FTF);
                for _ in 0..100_000 {
                    if rd(DMA_CONTROL) & DMA_OP_FTF == 0 {
                        break;
                    }
                    core::hint::spin_loop();
                }
                let _ = self.start_tx(&frame);
                axtask::sleep(Duration::from_millis(20));
                let tx = rd(MMC_TX_FRAMECOUNT_GB);
                let rx = rd(MMC_RX_FRAMECOUNT_GB);
                if tx != 0 || rx != 0 {
                    log(&alloc::format!(
                        "[s31-eth] gates: {name} bit {bit} -> tx={tx} rx={rx} mac_debug=0x{:08x}\r\n",
                        rd(GMAC_DEBUG)
                    ));
                }
                dset(self.tx_base, self.tx_stride, 0, 0, 0);
                self.tx_head = 0;
                wr(reg, base);
            }
        }
        // Leave the ref clock gate on, as the Linux clock framework would.
        wr(CNNT_EMAC_REF_CTRL, rd(CNNT_EMAC_REF_CTRL) | (1 << 2));
        log("[s31-eth] gates: sweep done\r\n");
    }

    /// Sweeps the DMA transmit modes (threshold and the three candidate
    /// store-and-forward bit positions) and reports whether any of them makes
    /// the MAC transmit a frame.
    fn probe_tx_mode(&mut self) {
        // Base: start TX/RX DMA + 128-byte RX threshold, no TSF bit.
        let base = (DMA_OP_SR | DMA_OP_ST | DMA_OP_RTC_128) as u32;
        let modes = [
            (0u32, "thresh"),
            (1 << 21, "sf21"),
            (1 << 24, "sf24"),
            (1 << 25, "sf25"),
            (1 << 2, "osf"),
            ((1 << 21) | (1 << 2), "sf21+osf"),
        ];
        let mut frame = [0u8; 64];
        for b in frame.iter_mut().take(6) {
            *b = 0xff;
        }
        frame[6..12].copy_from_slice(&self.mac);
        for (i, b) in frame.iter_mut().enumerate().skip(12) {
            *b = i as u8;
        }

        for (bits, name) in modes {
            wr(DMA_CONTROL, base | bits);
            self.tx_ring_init();
            wr(DMA_TX_BASE_ADDR, self.tx_ring_paddr as u32);
            wr(DMA_CONTROL, (base | bits) | DMA_OP_FTF);
            for _ in 0..100_000 {
                if rd(DMA_CONTROL) & DMA_OP_FTF == 0 {
                    break;
                }
                core::hint::spin_loop();
            }
            wr(DMA_CONTROL, base | bits);

            let queued = self.start_tx(&frame);
            axtask::sleep(Duration::from_millis(20));
            log(&alloc::format!(
                "[s31-eth] tx mode {name}: queued={queued:?} op=0x{:08x} mac_debug=0x{:08x} \
                 mmc_frames={} tdes0=0x{:08x}\r\n",
                rd(DMA_CONTROL),
                rd(GMAC_DEBUG),
                rd(MMC_TX_FRAMECOUNT_GB),
                dget(self.tx_base, self.tx_stride, 0, 0)
            ));
            dset(self.tx_base, self.tx_stride, 0, 0, 0);
            self.tx_head = 0;
        }
    }

    /// Tries the TX clock input routings on the live chip and reports whether
    /// the MAC transmits for any of them.  The vendor device tree does not
    /// touch the TX clock matrix input at all (the glue feeds the MAC from the
    /// internal EMAC_REF), so "default" is the reference case.
    fn probe_tx_clock(&mut self) {
        // GPIO_FUNC_IN_SEL of matrix signal 185 (GMAC_TX_CLK_PAD_IN).
        const IN_SEL_185: usize = GPIO_FUNC_IN_SEL + 4 * SIG_GMAC_TX_CLK as usize;
        let variants = [
            (None, "default"),
            (Some(IN_SEL_IOMUX), "iomux"),
            (Some(IN_SEL_MATRIX | 13), "matrix13"),
        ];
        let mut frame = [0u8; 64];
        for b in frame.iter_mut().take(6) {
            *b = 0xff;
        }
        frame[6..12].copy_from_slice(&self.mac);
        for (i, b) in frame.iter_mut().enumerate().skip(12) {
            *b = i as u8;
        }

        // Vendor glue value: only the 180 degree variant of the TX clock.
        let base = rd(CNNT_TX_CTRL) & !((1 << 0) | (1 << 2) | (1 << 3));
        wr(CNNT_TX_CTRL, base | (1 << 3));

        for (sel, name) in variants {
            if let Some(v) = sel {
                wr(IN_SEL_185, v);
            }

            // Fresh ring and empty FIFO for every attempt.
            self.tx_ring_init();
            wr(DMA_TX_BASE_ADDR, self.tx_ring_paddr as u32);
            wr(DMA_CONTROL, rd(DMA_CONTROL) | DMA_OP_FTF);
            for _ in 0..100_000 {
                if rd(DMA_CONTROL) & DMA_OP_FTF == 0 {
                    break;
                }
                core::hint::spin_loop();
            }

            let queued = self.start_tx(&frame);
            axtask::sleep(Duration::from_millis(20));
            log(&alloc::format!(
                "[s31-eth] tx clk in={name}: queued={queued:?} in185=0x{:08x} \
                 mac_debug=0x{:08x} mmc_frames={} tdes0=0x{:08x}\r\n",
                rd(IN_SEL_185),
                rd(GMAC_DEBUG),
                rd(MMC_TX_FRAMECOUNT_GB),
                dget(self.tx_base, self.tx_stride, 0, 0)
            ));
            dset(self.tx_base, self.tx_stride, 0, 0, 0);
            self.tx_head = 0;
        }

        // Long frame, threshold mode: if the DMA really reads memory, its
        // current-buffer pointer walks through the 1536-byte buffer; a frozen
        // pointer means the DMA never got the data out of the buffer.
        let mut big = [0u8; 1500];
        big[0..6].fill(0xff);
        big[6..12].copy_from_slice(&self.mac);
        for (i, b) in big.iter_mut().enumerate().skip(12) {
            *b = i as u8;
        }
        self.tx_ring_init();
        wr(DMA_TX_BASE_ADDR, self.tx_ring_paddr as u32);
        wr(DMA_CONTROL, (rd(DMA_CONTROL) & !DMA_OP_TSF) | DMA_OP_FTF);
        for _ in 0..100_000 {
            if rd(DMA_CONTROL) & DMA_OP_FTF == 0 {
                break;
            }
            core::hint::spin_loop();
        }
        let queued = self.start_tx(&big);
        let mut cur = alloc::string::String::from(" cur_tx:");
        for _ in 0..5 {
            axtask::sleep(Duration::from_millis(5));
            cur.push_str(&alloc::format!(" {:08x}", rd(DMA_CUR_TX_BUF_ADDR)));
        }
        log(&alloc::format!(
            "[s31-eth] big frame 1500: queued={queued:?}{cur} mac_debug=0x{:08x} \
             mmc_frames={} tdes0=0x{:08x}\r\n",
            rd(GMAC_DEBUG),
            rd(MMC_TX_FRAMECOUNT_GB),
            dget(self.tx_base, self.tx_stride, 0, 0)
        ));
        dset(self.tx_base, self.tx_stride, 0, 0, 0);
        self.tx_head = 0;
    }

    /// MAC loopback test of the descriptor rings, independent of the PHY.
    pub fn loopback_selftest(&mut self) -> bool {
        log("[s31-eth] loopback selftest: TX ring -> MAC -> RX ring\r\n");
        log(&alloc::format!(
            "[s31-eth] mmc before: ctrl=0x{:08x} tx_frames={} rx_frames={} rdes0=0x{:08x}\r\n",
            rd(MMC_CONTROL),
            rd(MMC_TX_FRAMECOUNT_GB),
            rd(MMC_RX_FRAMECOUNT_GB),
            dget(self.rx_base, self.rx_stride, 0, 0)
        ));
        self.probe_pad_clock();
        self.probe_tx_mode();
        self.probe_clock_gates();
        axtask::sleep(Duration::from_millis(300));
        log(&alloc::format!(
            "[s31-eth] mmc after:  tx_frames={} rx_frames={} rdes0=0x{:08x} cur_rx=0x{:08x}\r\n",
            rd(MMC_TX_FRAMECOUNT_GB),
            rd(MMC_RX_FRAMECOUNT_GB),
            dget(self.rx_base, self.rx_stride, 0, 0),
            rd(DMA_CUR_RX_BUF_ADDR)
        ));
        let mut ctrl = rd(GMAC_CONTROL);
        ctrl |= MAC_LM;
        wr(GMAC_CONTROL, ctrl);

        let mut frame = [0u8; 64];
        for b in frame.iter_mut().take(6) {
            *b = 0xff;
        }
        frame[6..12].copy_from_slice(&self.mac);
        frame[12] = (ETH_TYPE_TEST >> 8) as u8;
        frame[13] = ETH_TYPE_TEST as u8;
        for (i, b) in frame.iter_mut().enumerate().skip(14) {
            *b = i as u8;
        }

        let sent = self.send_frame(&frame);
        let mut buf = [0u8; 1600];
        let mut got = None;
        for _ in 0..20 {
            if let Some(len) = self.poll_rx(&mut buf) {
                if len >= 14 && u16::from_be_bytes([buf[12], buf[13]]) == ETH_TYPE_TEST {
                    let mut same = true;
                    for i in 14..64.min(len) {
                        if buf[i] != frame[i] {
                            same = false;
                            break;
                        }
                    }
                    got = Some((len, same));
                    break;
                }
            }
            axtask::sleep(Duration::from_millis(1));
        }

        let mut ctrl = rd(GMAC_CONTROL);
        ctrl &= !MAC_LM;
        wr(GMAC_CONTROL, ctrl);

        match got {
            Some((len, true)) => {
                log(&alloc::format!(
                    "[s31-eth] loopback OK: sent 64 bytes, got {len} bytes, payload matches\r\n"
                ));
                sent
            }
            Some((len, false)) => {
                log(&alloc::format!(
                    "[s31-eth] loopback payload mismatch ({len} bytes)\r\n"
                ));
                false
            }
            None => {
                log(&alloc::format!(
                    "[s31-eth] loopback FAILED (tx={sent}) dma_status=0x{:08x}\r\n",
                    rd(DMA_STATUS)
                ));
                false
            }
        }
    }
}

// ---------------------------------------------------------------------------
// A DHCP DISCOVER, so that the link answers without any IP configuration
// ---------------------------------------------------------------------------

fn ipv4_checksum(data: &[u8]) -> u16 {
    let mut sum = 0u32;
    let mut i = 0;
    while i + 1 < data.len() {
        sum += u16::from_be_bytes([data[i], data[i + 1]]) as u32;
        i += 2;
    }
    if i < data.len() {
        sum += (data[i] as u32) << 8;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

fn build_dhcp_discover(mac: [u8; 6], xid: u32, out: &mut [u8]) -> usize {
    out[..320].fill(0);
    out[..6].fill(0xff);
    out[6..12].copy_from_slice(&mac);
    out[12..14].copy_from_slice(&ETH_TYPE_IPV4.to_be_bytes());

    // IPv4 header.
    let ip = 14;
    out[ip] = 0x45;
    out[ip + 1] = 0;
    let total = (20 + 8 + 259) as u16;
    out[ip + 2..ip + 4].copy_from_slice(&total.to_be_bytes());
    out[ip + 4..ip + 6].copy_from_slice(&xid.to_be_bytes()[2..]);
    out[ip + 6..ip + 8].copy_from_slice(&0u16.to_be_bytes());
    out[ip + 8] = 64; // ttl
    out[ip + 9] = 17; // udp
    // src 0.0.0.0, dst 255.255.255.255
    out[ip + 16..ip + 20].fill(0xff);
    let csum = ipv4_checksum(&out[ip..ip + 20]);
    out[ip + 10..ip + 12].copy_from_slice(&csum.to_be_bytes());

    // UDP header: 68 -> 67, checksum 0 is legal for IPv4.
    let udp = ip + 20;
    out[udp..udp + 2].copy_from_slice(&68u16.to_be_bytes());
    out[udp + 2..udp + 4].copy_from_slice(&67u16.to_be_bytes());
    out[udp + 4..udp + 6].copy_from_slice(&(8u16 + 259).to_be_bytes());

    // BOOTP fixed part.
    let dh = udp + 8;
    out[dh] = 1; // BOOTREQUEST
    out[dh + 1] = 1; // Ethernet
    out[dh + 2] = 6; // address length
    out[dh + 4..dh + 8].copy_from_slice(&xid.to_be_bytes());
    out[dh + 10..dh + 12].copy_from_slice(&0x8000u16.to_be_bytes()); // broadcast
    out[dh + 28..dh + 34].copy_from_slice(&mac);
    out[dh + 236..dh + 240].copy_from_slice(&[0x63, 0x82, 0x53, 0x63]);

    // Options: message type = DISCOVER, client id, parameter request list.
    let mut o = dh + 240;
    out[o..o + 3].copy_from_slice(&[53, 1, 1]);
    o += 3;
    out[o..o + 9].copy_from_slice(&[61, 7, 1, mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]]);
    o += 9;
    out[o..o + 6].copy_from_slice(&[55, 4, 1, 3, 6, 15]);
    o += 6;
    out[o] = 255;
    o + 1
}

fn decode_frame(frame: &[u8]) {
    if frame.len() < 14 {
        return;
    }
    let src = &frame[6..12];
    let etype = u16::from_be_bytes([frame[12], frame[13]]);
    log(&alloc::format!(
        "[s31-eth] rx {} bytes type=0x{etype:04x} src={:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}\r\n",
        frame.len(),
        src[0],
        src[1],
        src[2],
        src[3],
        src[4],
        src[5]
    ));

    match etype {
        ETH_TYPE_ARP if frame.len() >= 42 => {
            log(&alloc::format!(
                "[s31-eth]   ARP op={} sender={}.{}.{}.{}\r\n",
                u16::from_be_bytes([frame[20], frame[21]]),
                frame[28],
                frame[29],
                frame[30],
                frame[31]
            ));
        }
        ETH_TYPE_IPV4 if frame.len() >= 42 => {
            let ip = 14;
            let proto = frame[ip + 9];
            let src_ip = [frame[ip + 12], frame[ip + 13], frame[ip + 14], frame[ip + 15]];
            let ihl = (frame[ip] & 0x0f) as usize * 4;
            if proto == 17 && frame.len() >= ip + ihl + 8 {
                let udp = ip + ihl;
                let sport = u16::from_be_bytes([frame[udp], frame[udp + 1]]);
                let dport = u16::from_be_bytes([frame[udp + 2], frame[udp + 3]]);
                if dport == 68 && frame.len() >= udp + 8 + 244 {
                    let dh = udp + 8;
                    let yiaddr = [frame[dh + 16], frame[dh + 17], frame[dh + 18], frame[dh + 19]];
                    log(&alloc::format!(
                        "[s31-eth]   DHCP reply from {}.{}.{}.{}: offered {}.{}.{}.{}\r\n",
                        src_ip[0],
                        src_ip[1],
                        src_ip[2],
                        src_ip[3],
                        yiaddr[0],
                        yiaddr[1],
                        yiaddr[2],
                        yiaddr[3]
                    ));
                } else {
                    log(&alloc::format!(
                        "[s31-eth]   UDP {sport}->{dport} from {}.{}.{}.{}\r\n",
                        src_ip[0],
                        src_ip[1],
                        src_ip[2],
                        src_ip[3]
                    ));
                }
            }
        }
        _ => {}
    }
}

fn eth_task() {
    // Let the shell and the LED task come up first.
    axtask::sleep(Duration::from_millis(1500));

    log("\r\n[s31-eth] stage-3 data path: GMAC + DMA descriptor rings\r\n");
    log(&alloc::format!(
        "[s31-eth] cache sync SBI extension: {}\r\n",
        if dma::cache_ops_available() {
            "available"
        } else {
            "missing (SRAM DMA pool only)"
        }
    ));

    let Some(mut eth) = Eth::new() else {
        log("[s31-eth] driver init stopped\r\n");
        return;
    };

    if !eth.loopback_selftest() {
        log("[s31-eth] TX does not start on this silicon revision; RX ring stays armed\r\n");
    }

    log(&alloc::format!(
        "[s31-eth] link={} speed={} RGSMIIIS=0x{:08x}\r\n",
        if eth.link_up { "up" } else { "down" },
        eth.speed,
        rd(GMAC_RGSMIIIS)
    ));

    let mut ms = 0u32;
    let mut xid = 0x5331_0001u32;
    let mut buf = [0u8; 1600];
    let mut frame = [0u8; 512];
    loop {
        eth.poll_link();

        // One DISCOVER every 3 seconds while the link is up.
        if eth.link_up && ms % 3000 < 2 {
            let len = build_dhcp_discover(eth.mac, xid, &mut frame);
            xid = xid.wrapping_add(1);
            let ok = eth.send_frame(&frame[..len]);
            log(&alloc::format!(
                "[s31-eth] DHCP DISCOVER sent ({len} bytes, tx {}), tx={} err={}\r\n",
                if ok { "done" } else { "failed" },
                eth.tx_frames,
                eth.tx_errors
            ));
        }

        while let Some(len) = eth.poll_rx(&mut buf) {
            decode_frame(&buf[..len]);
        }

        axtask::sleep(Duration::from_millis(2));
        ms += 2;
    }
}

/// Starts the Ethernet data-path task.
pub fn spawn() {
    axtask::spawn_with_name(eth_task, "s31-eth".into());
}
