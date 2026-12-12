use alloc::collections::{BTreeMap, VecDeque};

use axerrno::{AxError, AxResult};
use axsync::Mutex;
use smoltcp::{
    iface::{SocketHandle, SocketSet},
    socket::tcp::{self, State},
    wire::{IpEndpoint, IpListenEndpoint},
};

use crate::{SOCKET_SET, consts::LISTEN_QUEUE_SIZE, tcp::new_tcp_socket};

struct Listener {
    listen_endpoint: IpListenEndpoint,
    syn_queue: VecDeque<SocketHandle>,
}

impl Listener {
    pub fn new(listen_endpoint: IpListenEndpoint) -> Self {
        Self {
            listen_endpoint,
            syn_queue: VecDeque::new(),
        }
    }
}

// Only allocate listeners for bound ports. Packet processing enters this
// table with the socket set locked, so accept must follow the same order.
pub struct ListenTable {
    tcp: Mutex<BTreeMap<u16, Listener>>,
}

impl ListenTable {
    pub fn new() -> Self {
        Self {
            tcp: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn can_listen(&self, port: u16) -> bool {
        !self.tcp.lock().contains_key(&port)
    }

    pub fn listen(&self, listen_endpoint: IpListenEndpoint) -> AxResult {
        let port = listen_endpoint.port;
        if port == 0 {
            return Err(AxError::InvalidInput);
        }
        let mut table = self.tcp.lock();
        if table.contains_key(&port) {
            return Err(AxError::AddrInUse);
        }
        table.insert(port, Listener::new(listen_endpoint));
        Ok(())
    }

    pub fn unlisten(&self, port: u16) {
        let listener = self.tcp.lock().remove(&port);
        if let Some(listener) = listener {
            for handle in listener.syn_queue {
                SOCKET_SET.remove(handle);
            }
        }
    }

    pub fn can_accept(&self, port: u16) -> AxResult<bool> {
        let sockets = SOCKET_SET.inner.lock();
        let table = self.tcp.lock();
        let entry = table.get(&port).ok_or(AxError::InvalidInput)?;
        Ok(entry
            .syn_queue
            .iter()
            .any(|&handle| is_ready(&sockets, handle)))
    }

    pub fn accept(&self, port: u16) -> AxResult<SocketHandle> {
        let mut sockets = SOCKET_SET.inner.lock();
        let mut table = self.tcp.lock();
        let entry = table.get_mut(&port).ok_or(AxError::InvalidInput)?;
        let index = entry
            .syn_queue
            .iter()
            .position(|&handle| is_ready(&sockets, handle))
            .ok_or(AxError::WouldBlock)?;
        let handle = entry.syn_queue.remove(index).unwrap();
        if sockets.get::<tcp::Socket>(handle).state() == State::Closed {
            sockets.remove(handle);
            return Err(AxError::ConnectionReset);
        }
        Ok(handle)
    }

    pub fn incoming_tcp_packet(
        &self,
        src: IpEndpoint,
        dst: IpEndpoint,
        sockets: &mut SocketSet<'_>,
    ) {
        if let Some(entry) = self.tcp.lock().get_mut(&dst.port) {
            if entry
                .listen_endpoint
                .addr
                .is_some_and(|addr| addr != dst.addr)
            {
                return;
            }
            // A retransmitted SYN belongs to the existing handshake.
            if entry.syn_queue.iter().any(|&handle| {
                let socket = sockets.get::<tcp::Socket>(handle);
                socket.state() == State::Listen || socket.remote_endpoint() == Some(src)
            }) {
                return;
            }
            if entry.syn_queue.len() >= LISTEN_QUEUE_SIZE {
                // SYN queue is full, drop the packet
                warn!("SYN queue overflow!");
                return;
            }

            let mut socket = new_tcp_socket();
            if let Err(err) = socket.listen(entry.listen_endpoint) {
                warn!("Failed to listen on {}: {:?}", entry.listen_endpoint, err);
                return;
            }
            let handle = sockets.add(socket);
            debug!(
                "TCP socket {}: prepare for connection {} -> {}",
                handle, src, entry.listen_endpoint
            );
            entry.syn_queue.push_back(handle);
        }
    }
}

fn is_ready(sockets: &SocketSet<'_>, handle: SocketHandle) -> bool {
    !matches!(
        sockets.get::<tcp::Socket>(handle).state(),
        State::Listen | State::SynReceived
    )
}
