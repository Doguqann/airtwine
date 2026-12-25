//! What a link has to offer, no matter what carries it. iroh today, Bluetooth later.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    pin::Pin,
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

use anyhow::Result;
use bytes::Bytes;
use iroh::{
    TransportAddr,
    endpoint::{Connection, ConnectionError, LocalTransportAddr, PathEvent},
};
use n0_future::StreamExt;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::broadcast,
    task::AbortHandle,
    time::{interval, timeout},
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type Incoming = Box<dyn AsyncRead + Send + Unpin>;
/// Shutting it down tells the other side that nothing more follows.
pub type Outgoing = Box<dyn AsyncWrite + Send + Unpin>;

/// Which traffic goes first when the link is full.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    /// Mouse and keyboard. Nobody likes a pointer that comes late.
    Input,
    Event,
    /// Files wait for everything else.
    Bulk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteKind {
    /// Same network.
    Local,
    /// Different networks, no server in between.
    Direct,
    /// Through a relay server.
    Relay,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub kind: RouteKind,
    /// Set only when a later dial can use it.
    pub address: Option<SocketAddr>,
    pub rtt: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum CloseCode {
    /// The app is closing.
    Bye = 0,
    NotPaired = 1,
    /// A better link took over.
    Replaced = 2,
    /// Nothing came back on a new network.
    Silent = 3,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Closed {
    pub reason: String,
    /// The other side does not know this device.
    pub not_paired: bool,
}

pub trait Carrier: Send + Sync {
    fn open(&self, priority: Priority) -> BoxFuture<'_, Result<(Outgoing, Incoming)>>;
    fn accept(&self) -> BoxFuture<'_, Result<(Outgoing, Incoming)>>;
    /// Beside the streams, at once. It can get lost, and it does when it does not fit.
    fn throw(&self, packet: Bytes);
    /// What the other side threw from now on.
    fn caught(&self) -> broadcast::Receiver<Bytes>;
    /// How long a packet may be right now. 0 when the other side takes none.
    fn room(&self) -> usize;
    /// Whether the other side answers within `limit`.
    fn alive(&self, limit: Duration) -> BoxFuture<'_, bool>;
    fn route(&self) -> Option<Route>;
    /// Returns when the route may have changed, `false` once the link is gone.
    fn route_change(&self) -> BoxFuture<'_, bool>;
    fn close(&self, code: CloseCode);
    fn closed(&self) -> BoxFuture<'_, Closed>;
}

const PING: u8 = b'?';
const PONG: u8 = b'!';
const PING_INTERVAL: Duration = Duration::from_millis(100);

pub struct IrohCarrier {
    conn: Connection,
    pongs: broadcast::Sender<Bytes>,
    caught: broadcast::Sender<Bytes>,
    routes: tokio::sync::Mutex<iroh::endpoint::PathEventStream>,
    echo: AbortHandle,
}

impl IrohCarrier {
    pub fn new(conn: Connection) -> Self {
        let pongs = broadcast::channel(64).0;
        let caught = broadcast::channel(256).0;
        let echo = echo(conn.clone(), pongs.clone(), caught.clone());
        let echo = tokio::spawn(echo).abort_handle();
        Self {
            routes: tokio::sync::Mutex::new(conn.path_events()),
            conn,
            pongs,
            caught,
            echo,
        }
    }
}

impl Drop for IrohCarrier {
    fn drop(&mut self) {
        self.echo.abort();
    }
}

async fn echo(conn: Connection, pongs: broadcast::Sender<Bytes>, caught: broadcast::Sender<Bytes>) {
    while let Ok(data) = conn.read_datagram().await {
        match data.first() {
            Some(&PING) => {
                let mut reply = data.to_vec();
                reply[0] = PONG;
                let _ = conn.send_datagram(reply.into());
            }
            Some(&PONG) => {
                let _ = pongs.send(data);
            }
            _ => {
                let _ = caught.send(data);
            }
        }
    }
}

impl Carrier for IrohCarrier {
    fn open(&self, priority: Priority) -> BoxFuture<'_, Result<(Outgoing, Incoming)>> {
        Box::pin(async move {
            let (send, recv) = self.conn.open_bi().await?;
            send.set_priority(match priority {
                Priority::Input => 1,
                Priority::Event => 0,
                Priority::Bulk => -1,
            })?;
            Ok((Box::new(send) as Outgoing, Box::new(recv) as Incoming))
        })
    }

    fn accept(&self) -> BoxFuture<'_, Result<(Outgoing, Incoming)>> {
        Box::pin(async move {
            let (send, recv) = self.conn.accept_bi().await?;
            Ok((Box::new(send) as Outgoing, Box::new(recv) as Incoming))
        })
    }

    fn throw(&self, packet: Bytes) {
        let _ = self.conn.send_datagram(packet);
    }

    fn caught(&self) -> broadcast::Receiver<Bytes> {
        self.caught.subscribe()
    }

    fn room(&self) -> usize {
        self.conn.max_datagram_size().unwrap_or(0)
    }

    fn alive(&self, limit: Duration) -> BoxFuture<'_, bool> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed).to_be_bytes();
        let mut pongs = self.pongs.subscribe();
        Box::pin(async move {
            let mut ping = vec![PING];
            ping.extend(number);
            let ping = Bytes::from(ping);
            // Many small ones, because QUIC never resends a datagram that went down a dead path.
            let mut ticks = interval(PING_INTERVAL);
            let answered = async {
                loop {
                    tokio::select! {
                        _ = ticks.tick() => {
                            let _ = self.conn.send_datagram(ping.clone());
                        }
                        pong = pongs.recv() => match pong {
                            Ok(data) if data[1..] == number => return true,
                            Err(broadcast::error::RecvError::Closed) => return false,
                            _ => {}
                        },
                    }
                }
            };
            timeout(limit, answered).await.unwrap_or(false)
        })
    }

    fn route(&self) -> Option<Route> {
        let paths = self.conn.paths();
        let path = paths.iter().find(|path| path.is_selected())?;
        let (kind, address) = match path.remote_addr() {
            TransportAddr::Relay(_) => (RouteKind::Relay, None),
            TransportAddr::Ip(remote) => {
                let own = match path.local_addr() {
                    LocalTransportAddr::Ip(ip) => *ip,
                    _ => None,
                };
                // Often not known, and then two devices at home would count as far away.
                let own = own.filter(|ip| !ip.is_unspecified());
                let own = own.or_else(|| source_for(*remote));
                let local = same_network(remote.ip(), own);
                let kind = if local {
                    RouteKind::Local
                } else {
                    RouteKind::Direct
                };
                (kind, local.then_some(*remote))
            }
            _ => (RouteKind::Direct, None),
        };
        Some(Route {
            kind,
            address,
            rtt: path.rtt(),
        })
    }

    fn route_change(&self) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            let mut routes = self.routes.lock().await;
            loop {
                match routes.next().await {
                    None => return false,
                    Some(PathEvent::Selected { .. } | PathEvent::Lagged { .. }) => return true,
                    Some(_) => {}
                }
            }
        })
    }

    fn close(&self, code: CloseCode) {
        self.conn
            .close((code as u32).into(), format!("{code:?}").as_bytes());
    }

    fn closed(&self) -> BoxFuture<'_, Closed> {
        Box::pin(async move { describe(&self.conn.closed().await) })
    }
}

fn describe(err: &ConnectionError) -> Closed {
    let not_paired = matches!(err, ConnectionError::ApplicationClosed(close)
        if close.error_code == (CloseCode::NotPaired as u32).into());
    Closed {
        reason: err.to_string(),
        not_paired,
    }
}

/// The address from which this device would send there. Asks the system and sends nothing.
fn source_for(remote: SocketAddr) -> Option<IpAddr> {
    let any: IpAddr = match remote {
        SocketAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        SocketAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
    };
    let socket = std::net::UdpSocket::bind((any, 0)).ok()?;
    socket.connect(remote).ok()?;
    socket.local_addr().ok().map(|own| own.ip())
}

fn same_network(remote: IpAddr, local: Option<IpAddr>) -> bool {
    match remote.to_canonical() {
        IpAddr::V4(ip) if ip.is_loopback() || ip.is_link_local() => true,
        // A private address can also be the outside of a router whose operator shares addresses.
        IpAddr::V4(ip) if ip.is_private() => match local.map(|own| own.to_canonical()) {
            Some(IpAddr::V4(own)) if own.is_private() => own.octets()[..2] == ip.octets()[..2],
            _ => true,
        },
        IpAddr::V4(_) => false,
        IpAddr::V6(ip) if ip.is_loopback() => true,
        IpAddr::V6(ip) if ip.is_unique_local() || ip.is_unicast_link_local() => true,
        // Home networks hand out public IPv6 addresses, so compare the network half.
        IpAddr::V6(ip) => matches!(local, Some(IpAddr::V6(own)) if prefix(own) == prefix(ip)),
    }
}

fn prefix(ip: Ipv6Addr) -> [u16; 4] {
    let s = ip.segments();
    [s[0], s[1], s[2], s[3]]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(remote: &str, local: Option<&str>) -> bool {
        same_network(remote.parse().unwrap(), local.map(|ip| ip.parse().unwrap()))
    }

    #[test]
    fn private_v4_is_local_and_public_is_not() {
        assert!(same("192.168.1.20", None));
        assert!(same("::ffff:10.0.0.4", None));
        assert!(!same("88.230.1.2", None));
        assert!(same("192.168.1.20", Some("192.168.1.7")));
        assert!(!same("10.240.168.5", Some("192.168.1.7")));
        // Mobile operators put many customers behind 100.64.0.0/10.
        assert!(!same("100.70.1.2", None));
    }

    #[test]
    fn knows_where_it_would_send_from() {
        let here = "127.0.0.1:9".parse().unwrap();
        assert_eq!(source_for(here), Some(Ipv4Addr::LOCALHOST.into()));
    }

    #[test]
    fn public_v6_is_local_only_with_the_same_prefix() {
        let own = Some("2a02:ff0:1:2::10");
        assert!(same("2a02:ff0:1:2::99", own));
        assert!(!same("2a02:ff0:1:3::99", own));
        assert!(!same("2a02:ff0:1:2::99", None));
    }
}
