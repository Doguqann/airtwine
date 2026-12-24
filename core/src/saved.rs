//! How a host keeps its devices between two starts.

use iroh::EndpointId;
use prost::Message;

use crate::{node::Peer, proto::DeviceKind};

#[derive(Clone, PartialEq, Message)]
struct SavedPeers {
    #[prost(message, repeated, tag = "1")]
    peers: Vec<SavedPeer>,
}

#[derive(Clone, PartialEq, Message)]
struct SavedPeer {
    #[prost(bytes = "vec", tag = "1")]
    id: Vec<u8>,
    #[prost(string, tag = "2")]
    name: String,
    #[prost(enumeration = "DeviceKind", tag = "3")]
    kind: i32,
    #[prost(bool, tag = "4")]
    dials: bool,
    #[prost(string, repeated, tag = "5")]
    addresses: Vec<String>,
}

pub fn save_peers(peers: &[Peer]) -> Vec<u8> {
    let peers = peers.iter().map(|peer| SavedPeer {
        id: peer.id.as_bytes().to_vec(),
        name: peer.name.clone(),
        kind: peer.kind.into(),
        dials: peer.dials,
        addresses: peer.addresses.iter().map(ToString::to_string).collect(),
    });
    SavedPeers {
        peers: peers.collect(),
    }
    .encode_to_vec()
}

/// Leaves out what cannot be read, so that one damaged entry does not cost the others.
pub fn load_peers(bytes: &[u8]) -> Vec<Peer> {
    let saved = SavedPeers::decode(bytes).unwrap_or_default();
    let peers = saved.peers.into_iter().filter_map(|peer| {
        Some(Peer {
            id: EndpointId::try_from(&peer.id[..]).ok()?,
            kind: peer.kind(),
            name: peer.name,
            dials: peer.dials,
            addresses: peer
                .addresses
                .iter()
                .filter_map(|a| a.parse().ok())
                .collect(),
        })
    });
    peers.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peers_survive_and_damage_does_not_spread() {
        let peer = Peer {
            id: iroh::SecretKey::generate().public(),
            name: "Çalışma odası".to_owned(),
            kind: DeviceKind::Computer,
            dials: true,
            addresses: vec![
                "192.168.1.5:5000".parse().unwrap(),
                "[::1]:1".parse().unwrap(),
            ],
        };
        let bytes = save_peers(std::slice::from_ref(&peer));
        assert_eq!(load_peers(&bytes), [peer]);
        assert!(load_peers(b"damaged").is_empty());
        assert!(load_peers(b"").is_empty());
    }
}
