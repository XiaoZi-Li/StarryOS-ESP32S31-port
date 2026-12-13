//! Connect the S31 GMAC to the same axnet-ng service used by socket syscalls.

use alloc::{boxed::Box, sync::Arc};
use core::sync::atomic::{AtomicU32, Ordering};
use core::time::Duration;

use axdriver::prelude::{
    BaseDriverOps, DevError, DevResult, DeviceType, EthernetAddress, NetBuf, NetBufPool, NetBufPtr,
    NetDriverOps,
};
use axhal::time::monotonic_time;

use crate::eth::{self, Eth};

/// Frame counters for the on-board status page (`/proc/s31net`).
pub struct NetStats {
    rx_packets: AtomicU32,
    tx_packets: AtomicU32,
    rx_bytes: AtomicU32,
    tx_bytes: AtomicU32,
    tx_errors: AtomicU32,
}

impl NetStats {
    const fn new() -> Self {
        Self {
            rx_packets: AtomicU32::new(0),
            tx_packets: AtomicU32::new(0),
            rx_bytes: AtomicU32::new(0),
            tx_bytes: AtomicU32::new(0),
            tx_errors: AtomicU32::new(0),
        }
    }

    fn record_rx(&self, len: usize) {
        self.rx_packets.fetch_add(1, Ordering::Relaxed);
        self.rx_bytes.fetch_add(len as u32, Ordering::Relaxed);
    }

    fn record_tx(&self, len: usize) {
        self.tx_packets.fetch_add(1, Ordering::Relaxed);
        self.tx_bytes.fetch_add(len as u32, Ordering::Relaxed);
    }
}

pub static NET_STATS: NetStats = NetStats::new();

/// Key/value snapshot read by the web dashboard's CGI script.
pub fn stats_snapshot() -> alloc::string::String {
    alloc::format!(
        "rx_packets={}\ntx_packets={}\nrx_bytes={}\ntx_bytes={}\ntx_errors={}\n\
         irq={}\nfree_pages={}\nprocs={}\n",
        NET_STATS.rx_packets.load(Ordering::Relaxed),
        NET_STATS.tx_packets.load(Ordering::Relaxed),
        NET_STATS.rx_bytes.load(Ordering::Relaxed),
        NET_STATS.tx_bytes.load(Ordering::Relaxed),
        NET_STATS.tx_errors.load(Ordering::Relaxed),
        eth::rx_irq_count(),
        axalloc::global_allocator().available_pages(),
        crate::task::tasks().len(),
    )
}

/// JSON fields for `/proc/s31json`.
pub fn json_fields() -> alloc::string::String {
    alloc::format!(
        "\"rx_packets\":{},\"tx_packets\":{},\"rx_bytes\":{},\"tx_bytes\":{},\
         \"tx_errors\":{},\"irq\":{}",
        NET_STATS.rx_packets.load(Ordering::Relaxed),
        NET_STATS.tx_packets.load(Ordering::Relaxed),
        NET_STATS.rx_bytes.load(Ordering::Relaxed),
        NET_STATS.tx_bytes.load(Ordering::Relaxed),
        NET_STATS.tx_errors.load(Ordering::Relaxed),
        eth::rx_irq_count(),
    )
}

struct S31Nic {
    eth: Eth,
    irq: Option<usize>,
    pool: Arc<NetBufPool>,
    next_link_check: Duration,
    next_report: Duration,
}

impl S31Nic {
    fn probe() -> Option<(Self, usize)> {
        // EthernetDevice handles one RX frame at a time and may transmit an
        // ARP reply while still holding it. DMA uses its own SRAM rings.
        let pool = NetBufPool::new(2, eth::BUF_SIZE).ok()?;
        let mut eth = Eth::new()?;
        let (irq, cpu) = {
            let _guard = kernel_guard::NoPreemptIrqSave::new();
            (eth::enable_rx_irq(), axhal::percpu::this_cpu_id())
        };
        eth.loopback_selftest();
        Some((
            Self {
                eth,
                irq,
                pool,
                next_link_check: monotonic_time(),
                next_report: Duration::ZERO,
            },
            cpu,
        ))
    }
}

impl BaseDriverOps for S31Nic {
    fn device_name(&self) -> &str {
        "esp32s31-gmac"
    }

    fn device_type(&self) -> DeviceType {
        DeviceType::Net
    }

    fn irq_num(&self) -> Option<usize> {
        // The dedicated worker owns the hardware IRQ. Register socket
        // waiters with EthernetDevice so they wake after a packet is queued.
        None
    }
}

impl NetDriverOps for S31Nic {
    fn mac_address(&self) -> EthernetAddress {
        EthernetAddress(self.eth.mac)
    }

    fn can_transmit(&self) -> bool {
        self.eth.can_transmit()
    }

    fn can_receive(&self) -> bool {
        self.eth.can_receive()
    }

    fn rx_queue_size(&self) -> usize {
        eth::RX_DESCS
    }

    fn tx_queue_size(&self) -> usize {
        eth::TX_DESCS
    }

    fn receive(&mut self) -> DevResult<NetBufPtr> {
        let now = monotonic_time();
        if now >= self.next_link_check {
            self.eth.poll_link();
            self.next_link_check = now + Duration::from_millis(500);
            if now >= self.next_report {
                self.next_report = now + Duration::from_secs(10);
                let free_pages = axalloc::global_allocator().available_pages();
                #[cfg(feature = "net-diag")]
                crate::net_diag::note_free_pages(free_pages);
                #[cfg(feature = "net-diag")]
                crate::net_diag::net_print_begin();
                let msg = alloc::format!(
                    "[s31-net] irq={} rx={} tx={} rxerr={} txerr={} free_pages={}\r\n",
                    eth::rx_irq_count(),
                    self.eth.rx_frames,
                    self.eth.tx_frames,
                    self.eth.rx_errors,
                    self.eth.tx_errors,
                    free_pages
                );
                axhal::console::write_bytes(msg.as_bytes());
                #[cfg(feature = "net-diag")]
                crate::net_diag::net_print_end();
            }
        }
        if !self.can_receive() {
            return Err(DevError::Again);
        }
        let mut packet = self.pool.alloc_boxed().ok_or(DevError::NoMemory)?;
        let len = self
            .eth
            .poll_rx(packet.raw_buf_mut())
            .ok_or(DevError::Again)?;
        packet.set_packet_len(len);
        NET_STATS.record_rx(len);
        Ok(packet.into_buf_ptr())
    }

    fn recycle_rx_buffer(&mut self, rx_buf: NetBufPtr) -> DevResult {
        // SAFETY: EthernetDevice returns the unique pointer from receive once.
        drop(unsafe { NetBuf::from_buf_ptr(rx_buf) });
        Ok(())
    }

    fn alloc_tx_buffer(&mut self, size: usize) -> DevResult<NetBufPtr> {
        if size > eth::BUF_SIZE {
            return Err(DevError::InvalidParam);
        }
        let mut packet = self.pool.alloc_boxed().ok_or(DevError::NoMemory)?;
        packet.set_packet_len(size);
        Ok(packet.into_buf_ptr())
    }

    fn transmit(&mut self, tx_buf: NetBufPtr) -> DevResult {
        // SAFETY: EthernetDevice hands back the unique pointer allocated above.
        // The synchronous send copies into SRAM before this buffer is dropped.
        let packet = unsafe { NetBuf::from_buf_ptr(tx_buf) };
        if self.eth.send_frame(packet.packet()) {
            NET_STATS.record_tx(packet.packet().len());
            Ok(())
        } else {
            NET_STATS.tx_errors.fetch_add(1, Ordering::Relaxed);
            Err(DevError::Io)
        }
    }

    fn recycle_tx_buffers(&mut self) -> DevResult {
        Ok(())
    }
}

/// Install loopback and the board NIC before userspace starts opening sockets.
pub fn init() {
    let ip = option_env!("S31_IP").unwrap_or("192.168.1.51");
    let gateway = option_env!("S31_GW").unwrap_or("192.168.1.50");
    let task = axtask::TaskInner::new(network_task, "s31-net".into(), axconfig::TASK_STACK_SIZE);
    let nic = if let Some((dev, cpu)) = S31Nic::probe() {
        // Keep the timeout and its cancellation on the same CPU as RX IRQs.
        let mut mask = axtask::AxCpuMask::new();
        mask.set(cpu, true);
        task.set_cpumask(mask);
        axhal::console::write_bytes(
            alloc::format!(
                "[s31-net] eth0 {ip}/24 gw={gateway} cpu={cpu} irq={:?} rx_irq={}\r\n",
                dev.irq,
                eth::rx_irq_count()
            )
            .as_bytes(),
        );
        Some(Box::new(dev) as axdriver::AxNetDevice)
    } else {
        axhal::console::write_bytes(b"[s31-net] GMAC probe failed, loopback only\r\n");
        None
    };
    axnet::init_network_with_device(nic, ip, gateway);
    axtask::spawn_task(task);
}

fn network_task() {
    #[cfg(feature = "net-diag")]
    crate::net_diag::note_stack_top();
    loop {
        #[cfg(feature = "net-diag")]
        {
            crate::net_diag::set_phase(1);
            crate::net_diag::inc_poll();
            crate::net_diag::note_sp();
        }
        axnet::poll_interfaces();
        #[cfg(feature = "net-diag")]
        crate::net_diag::set_phase(2);
        // ARP expiry, TCP retransmits and a missed IRQ all need a deadline.
        eth::wait_rx(Duration::from_millis(10));
        #[cfg(feature = "net-diag")]
        crate::net_diag::set_phase(3);
    }
}
