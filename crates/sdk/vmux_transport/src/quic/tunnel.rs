use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use bytes::Bytes;
use quinn::udp::{RecvMeta, Transmit};
use quinn::{AsyncUdpSocket, UdpPoller};
use tokio::sync::{Mutex, mpsc};
use tokio::task::JoinHandle;

#[derive(Debug)]
struct PumpAbortGuard(JoinHandle<()>);

impl Drop for PumpAbortGuard {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Debug)]
pub struct TunnelSocket {
    control: quinn::Connection,
    inbox: Mutex<mpsc::Receiver<Bytes>>,
    _pump: PumpAbortGuard,
}

impl TunnelSocket {
    pub const DESKTOP_TAG: u16 = 1;
    const TAG_BYTES: usize = 2;
    const TUNNEL_LOCAL: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2)), 443);
    const INBOX_DEPTH: usize = 256;
}

impl From<quinn::Connection> for TunnelSocket {
    fn from(control: quinn::Connection) -> Self {
        let (tx, rx) = mpsc::channel(Self::INBOX_DEPTH);
        let control_pump = control.clone();
        let pump = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tx.closed() => return,
                    result = control_pump.read_datagram() => match result {
                        Ok(datagram) => {
                            if tx.send(datagram).await.is_err() {
                                return;
                            }
                        }
                        Err(_) => return,
                    }
                }
            }
        });
        Self {
            control,
            inbox: Mutex::new(rx),
            _pump: PumpAbortGuard(pump),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TunnelMtu(pub Option<usize>);

impl From<&TunnelSocket> for TunnelMtu {
    fn from(socket: &TunnelSocket) -> Self {
        Self(
            socket
                .control
                .max_datagram_size()
                .and_then(|mtu| mtu.checked_sub(TunnelSocket::TAG_BYTES)),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelayedPeerAddr(pub SocketAddr);

impl From<u16> for RelayedPeerAddr {
    fn from(tag: u16) -> Self {
        Self(SocketAddr::new(
            IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
            tag,
        ))
    }
}

impl AsyncUdpSocket for TunnelSocket {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        Box::pin(AlwaysWritable)
    }

    fn try_send(&self, transmit: &Transmit) -> io::Result<()> {
        let mut tagged = Vec::with_capacity(Self::TAG_BYTES + transmit.contents.len());
        tagged.extend_from_slice(&transmit.destination.port().to_be_bytes());
        tagged.extend_from_slice(transmit.contents);
        let _ = self.control.send_datagram(Bytes::from(tagged));
        Ok(())
    }

    fn poll_recv(
        &self,
        cx: &mut Context,
        bufs: &mut [io::IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        let (Some(buffer), Some(meta_slot)) = (bufs.first_mut(), meta.first_mut()) else {
            return Poll::Ready(Ok(0));
        };
        let Ok(mut inbox) = self.inbox.try_lock() else {
            cx.waker().wake_by_ref();
            return Poll::Pending;
        };
        let datagram = loop {
            match inbox.poll_recv(cx) {
                Poll::Ready(Some(datagram)) if datagram.len() < Self::TAG_BYTES => continue,
                Poll::Ready(Some(datagram)) => break datagram,
                Poll::Ready(None) => {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "relay control connection closed",
                    )));
                }
                Poll::Pending => return Poll::Pending,
            }
        };

        let tag = u16::from_be_bytes([datagram[0], datagram[1]]);
        let payload = &datagram[Self::TAG_BYTES..];

        let len = payload.len().min(buffer.len());
        buffer[..len].copy_from_slice(&payload[..len]);
        *meta_slot = RecvMeta {
            addr: RelayedPeerAddr::from(tag).0,
            len,
            stride: len,
            ecn: None,
            dst_ip: None,
        };
        Poll::Ready(Ok(1))
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(Self::TUNNEL_LOCAL)
    }

    fn max_transmit_segments(&self) -> usize {
        1
    }

    fn max_receive_segments(&self) -> usize {
        1
    }
}

#[derive(Debug)]
struct AlwaysWritable;

impl UdpPoller for AlwaysWritable {
    fn poll_writable(self: Pin<&mut Self>, _cx: &mut Context) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}
