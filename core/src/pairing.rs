//! The QR code on the PC and the six digits both screens show.

use std::{
    net::{IpAddr, SocketAddr},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use data_encoding::BASE32_NOPAD;
use iroh::{EndpointAddr, EndpointId, TransportAddr};
use prost::Message;

/// Upper case, because QR codes store that in fewer dots.
const PREFIX: &str = "AIRTWINE:";
const TOKEN: usize = 16;
/// More addresses make the QR code harder to read and rarely help.
const MAX_ADDRESSES: usize = 4;
pub const VALID_FOR: Duration = Duration::from_secs(120);
const MAX_WRONG: u32 = 5;

/// Everything a phone needs to reach this computer once.
#[derive(Clone, PartialEq)]
pub struct Ticket {
    pub peer: EndpointAddr,
    pub(crate) token: Vec<u8>,
}

#[derive(Clone, PartialEq, Message)]
struct Packed {
    #[prost(bytes = "vec", tag = "1")]
    id: Vec<u8>,
    #[prost(bytes = "vec", tag = "2")]
    token: Vec<u8>,
    /// 4 or 16 address bytes, then 2 for the port.
    #[prost(bytes = "vec", repeated, tag = "3")]
    addresses: Vec<Vec<u8>>,
}

impl Ticket {
    pub fn encode(&self) -> String {
        let mut addresses: Vec<SocketAddr> = self.peer.ip_addrs().copied().collect();
        // A home network address works without the internet, so those go first.
        addresses.sort_by_key(|a| match a.ip() {
            IpAddr::V4(ip) if ip.is_private() || ip.is_loopback() => 0,
            IpAddr::V4(_) => 1,
            IpAddr::V6(_) => 2,
        });
        addresses.truncate(MAX_ADDRESSES);
        let packed = Packed {
            id: self.peer.id.as_bytes().to_vec(),
            token: self.token.clone(),
            addresses: addresses.iter().map(pack).collect(),
        };
        format!("{PREFIX}{}", BASE32_NOPAD.encode(&packed.encode_to_vec()))
    }

    pub fn decode(text: &str) -> Result<Self> {
        // Typed or pasted codes may carry spaces, line breaks and small letters.
        let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let text = text.to_ascii_uppercase();
        let code = text.strip_prefix(PREFIX).context("not an Airtwine code")?;
        let packed = Packed::decode(&BASE32_NOPAD.decode(code.as_bytes())?[..])?;
        if packed.token.len() != TOKEN {
            bail!("wrong token length");
        }
        let id = EndpointId::try_from(&packed.id[..])?;
        let addresses = packed.addresses.iter().take(MAX_ADDRESSES);
        let addresses = addresses
            .filter_map(|bytes| unpack(bytes))
            .map(TransportAddr::Ip);
        Ok(Self {
            peer: EndpointAddr::from_parts(id, addresses),
            token: packed.token,
        })
    }
}

impl std::fmt::Debug for Ticket {
    /// Without the token, so that it never ends up in a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Ticket({})", self.peer.id)
    }
}

fn pack(address: &SocketAddr) -> Vec<u8> {
    let mut bytes = match address.ip() {
        IpAddr::V4(ip) => ip.octets().to_vec(),
        IpAddr::V6(ip) => ip.octets().to_vec(),
    };
    bytes.extend(address.port().to_be_bytes());
    bytes
}

fn unpack(bytes: &[u8]) -> Option<SocketAddr> {
    let (ip, port) = bytes.split_last_chunk::<2>()?;
    let ip = match ip.len() {
        4 => IpAddr::from(<[u8; 4]>::try_from(ip).ok()?),
        16 => IpAddr::from(<[u8; 16]>::try_from(ip).ok()?),
        _ => return None,
    };
    Some(SocketAddr::new(ip, u16::from_be_bytes(*port)))
}

/// An open invitation. Good for one device and two minutes.
pub struct Invitation {
    token: [u8; TOKEN],
    until: Instant,
    wrong: u32,
}

impl Invitation {
    pub fn new() -> Self {
        Self {
            token: rand::random(),
            until: Instant::now() + VALID_FOR,
            wrong: 0,
        }
    }

    pub fn token(&self) -> Vec<u8> {
        self.token.to_vec()
    }

    pub fn accepts(&mut self, token: &[u8]) -> bool {
        // Comparing hashes takes the same time wherever the first difference is.
        let right = blake3::hash(token) == blake3::hash(&self.token);
        if !right {
            self.wrong += 1;
        }
        right && !self.is_over()
    }

    pub fn is_over(&self) -> bool {
        Instant::now() >= self.until || self.wrong >= MAX_WRONG
    }
}

/// Six digits that match only when both sides mean the same two devices and the same code.
pub fn code(token: &[u8], inviting: EndpointId, joining: EndpointId) -> String {
    let mut hash = blake3::Hasher::new_derive_key("airtwine 2026-12-23 pairing code");
    for part in [token, inviting.as_bytes(), joining.as_bytes()] {
        hash.update(&(part.len() as u64).to_be_bytes());
        hash.update(part);
    }
    let bytes = hash.finalize();
    let number = u64::from_be_bytes(bytes.as_bytes()[..8].try_into().unwrap());
    format!("{:06}", number % 1_000_000)
}

#[cfg(test)]
mod tests {
    use iroh::SecretKey;

    use super::*;

    fn id() -> EndpointId {
        SecretKey::generate().public()
    }

    fn ticket() -> Ticket {
        let addresses = [
            "[2a02:ff0:1:2::10]:9000",
            "88.1.2.3:4000",
            "192.168.1.5:5000",
        ];
        Ticket {
            peer: EndpointAddr::from_parts(
                id(),
                addresses.map(|a| TransportAddr::Ip(a.parse().unwrap())),
            ),
            token: vec![7; TOKEN],
        }
    }

    #[test]
    fn survives_being_typed_by_hand() {
        let ticket = ticket();
        let text = ticket.encode();
        assert!(text.len() < 250, "{} letters", text.len());
        assert_eq!(Ticket::decode(&text).unwrap(), ticket);
        let typed = format!(" {}\n{} ", text[..20].to_lowercase(), &text[20..]);
        assert_eq!(Ticket::decode(&typed).unwrap(), ticket);
    }

    #[test]
    fn rejects_everything_else() {
        let text = ticket().encode();
        for bad in [
            "",
            "AIRTWINE:",
            "https://example.com",
            &text[..60],
            "AIRTWINE:ĞĞ",
        ] {
            assert!(Ticket::decode(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hides_the_token_in_logs() {
        let ticket = ticket();
        assert_eq!(format!("{ticket:?}"), format!("Ticket({})", ticket.peer.id));
    }

    #[test]
    fn an_invitation_ends_after_a_few_wrong_tries() {
        let mut open = Invitation::new();
        assert!(open.accepts(&open.token()));
        for _ in 0..MAX_WRONG {
            assert!(!open.accepts(b"guess"));
        }
        assert!(open.is_over());
        assert!(!open.accepts(&open.token()));

        let mut late = Invitation::new();
        late.until = Instant::now();
        assert!(!late.accepts(&late.token()));
    }

    #[test]
    fn the_code_depends_on_every_part() {
        let (pc, phone) = (id(), id());
        let right = code(b"token", pc, phone);
        assert_eq!(right.len(), 6);
        assert_eq!(right, code(b"token", pc, phone));
        assert_ne!(right, code(b"Token", pc, phone));
        assert_ne!(right, code(b"token", phone, pc));
        assert_ne!(right, code(b"token", pc, id()));
    }
}
