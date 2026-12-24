//! Two devices on one computer, without a network, a relay or a firewall question.

use std::{
    fs::{self, File},
    io::Write,
    net::UdpSocket,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU16, Ordering},
    },
    time::{Duration, Instant},
};

use airtwine_core::{
    Battery, Call, Config, Content, DeviceKind, Error, Event, Failure, FileSource, Gallery, Inbox,
    InputAction, Media, MediaAction, MoreTexts, MoreThreads, MouseButton, Move, Node, Notice,
    NoticeLine, PairingFailure, Peer, Person, Photo, Photos, Player, Press, Reach, Refusal,
    SendText, Sent, SharedFolder, ShelfContent, ShelfEntry, Texts, Threads, Ticket, TransferState,
    new_secret,
};
use tempfile::TempDir;
use tokio::{
    runtime::{Handle, Runtime},
    sync::mpsc,
    time::timeout,
};

type Events = mpsc::UnboundedReceiver<Event>;

struct Device {
    node: Node,
    events: Events,
    folder: TempDir,
}

struct Setup {
    secret: [u8; 32],
    kind: DeviceKind,
    peers: Vec<Peer>,
    port: Option<u16>,
}

fn setup(kind: DeviceKind) -> Setup {
    Setup {
        secret: new_secret(),
        kind,
        peers: Vec::new(),
        port: None,
    }
}

async fn start_in(setup: Setup, folder: TempDir) -> Device {
    start_with(setup, folder, Vec::new()).await
}

async fn start_with(setup: Setup, folder: TempDir, shelf_items: Vec<u8>) -> Device {
    if let Some(port) = setup.port {
        // The one before may need a moment to let go of it.
        let free = async {
            while UdpSocket::bind(("127.0.0.1", port)).is_err() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let free = timeout(Duration::from_secs(5), free).await;
        free.expect("the port is still taken");
    }
    let (tx, events) = mpsc::unbounded_channel();
    let config = Config {
        secret: setup.secret,
        name: format!("{:?}", setup.kind),
        kind: setup.kind,
        app: "test".to_owned(),
        downloads: folder.path().join("gelen"),
        clipboard: folder.path().join("pano"),
        shelf: folder.path().join("kutu"),
        shelf_items,
        peers: setup.peers,
        port: setup.port,
        reach: Reach::Loopback,
    };
    let node = Node::start(config, Arc::new(move |event| drop(tx.send(event)))).await;
    Device {
        node: node.unwrap(),
        events,
        folder,
    }
}

async fn start(setup: Setup) -> Device {
    start_in(setup, tempfile::tempdir().unwrap()).await
}

async fn wait_for<T>(events: &mut Events, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
    let found = async {
        loop {
            let event = events.recv().await.expect("node stopped");
            if let Some(found) = pick(&event) {
                return found;
            }
        }
    };
    timeout(Duration::from_secs(30), found)
        .await
        .expect("the event never came")
}

fn online(event: &Event) -> Option<()> {
    matches!(event, Event::Online { .. }).then_some(())
}

fn offline(event: &Event) -> Option<()> {
    matches!(event, Event::Offline { .. }).then_some(())
}

fn saved(event: &Event) -> Option<Peer> {
    match event {
        Event::PeerSaved(peer) => Some(peer.clone()),
        _ => None,
    }
}

fn finished(event: &Event) -> Option<TransferState> {
    match event {
        Event::Transfer(t) => matches!(
            t.state,
            TransferState::Finished { .. } | TransferState::Failed(_)
        )
        .then(|| t.state.clone()),
        _ => None,
    }
}

/// A computer and a phone that know each other and are connected.
async fn pair() -> (Device, Device) {
    let mut pc = start(setup(DeviceKind::Computer)).await;
    let mut phone = start(setup(DeviceKind::Phone)).await;
    let ticket = Ticket::decode(&pc.node.invite().encode()).unwrap();
    let shown = phone.node.pair(ticket).unwrap();
    let (id, code) = wait_for(&mut pc.events, |e| match e {
        Event::PairingAsked { id, code, name, .. } => {
            assert_eq!(name, "Phone");
            Some((*id, code.clone()))
        }
        _ => None,
    })
    .await;
    assert_eq!(code, shown);
    pc.node.answer_pairing(id, true);
    wait_for(&mut pc.events, online).await;
    wait_for(&mut phone.events, online).await;
    (pc, phone)
}

fn source(folder: &Path, name: &str, content: &[u8]) -> FileSource {
    let path = folder.join("gonder");
    File::create(&path).unwrap().write_all(content).unwrap();
    FileSource {
        file: File::open(path).unwrap(),
        name: name.to_owned(),
        size: content.len() as u64,
        modified: 1_700_000_000_000,
        clipboard: false,
    }
}

/// Different everywhere, so that a wrong offset cannot go unnoticed.
fn noise(size: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut bytes = Vec::with_capacity(size + 8);
    while bytes.len() < size {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend(state.to_le_bytes());
    }
    bytes.truncate(size);
    bytes
}

fn parts(device: &Device) -> usize {
    let entries = fs::read_dir(device.folder.path().join("gelen")).unwrap();
    entries
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".part")
        })
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn pairs_and_talks() {
    let (mut pc, mut phone) = pair().await;
    let (pc_id, phone_id) = (pc.node.id(), phone.node.id());
    let known = &pc.node.peers()[0];
    assert_eq!(known.peer.kind, DeviceKind::Phone);
    assert!(known.online && !known.peer.dials);
    assert!(phone.node.peers()[0].peer.dials);

    let battery = Battery {
        percent: 63,
        charging: true,
        hot: false,
    };
    phone.node.set_battery(battery);
    let got = wait_for(&mut pc.events, |e| match e {
        Event::Battery { battery, .. } => Some(*battery),
        _ => None,
    });
    assert_eq!(got.await, battery);
    assert_eq!(pc.node.peers()[0].battery, Some(battery));

    let start = Instant::now();
    let sent = pc.node.send(phone_id, Content::Ring(true)).await.unwrap();
    println!("ring took {:?}", start.elapsed());
    assert_eq!(sent, Sent::Delivered);
    wait_for(&mut phone.events, |e| {
        matches!(e, Event::Ring { on: true, .. }).then_some(())
    })
    .await;

    let link = Content::Link("https://example.com/a".to_owned());
    phone.node.send(pc_id, link).await.unwrap();
    let url = wait_for(&mut pc.events, |e| match e {
        Event::Link { url, .. } => Some(url.clone()),
        _ => None,
    });
    assert_eq!(url.await, "https://example.com/a");
    let bad = phone
        .node
        .send(pc_id, Content::Link("file:///C:/x.exe".to_owned()))
        .await;
    assert!(matches!(bad, Err(Error::BadLink)));

    let text = "Ağaç\n".repeat(20_000);
    pc.node
        .send(
            phone_id,
            Content::Clipboard {
                text: text.clone(),
                auto: false,
            },
        )
        .await
        .unwrap();
    let got = wait_for(&mut phone.events, |e| match e {
        Event::Clipboard { text, .. } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(got.await, text);
    let long = Content::Clipboard {
        text: "x".repeat(2 * 1024 * 1024),
        auto: false,
    };
    assert!(matches!(
        pc.node.send(phone_id, long).await,
        Err(Error::TooLong)
    ));
}

fn notice(key: &str, text: &str) -> Notice {
    Notice {
        key: key.to_owned(),
        app: "com.whatsapp".to_owned(),
        app_name: "WhatsApp".to_owned(),
        title: "Ece Yılmaz".to_owned(),
        text: text.to_owned(),
        time: 7,
        can_reply: true,
        picture: vec![1; 4000],
        lines: vec![NoticeLine {
            who: "Ece".to_owned(),
            text: text.to_owned(),
            time: 7,
        }],
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn notifications_go_there_and_answers_come_back() {
    let (mut pc, mut phone) = pair().await;
    let (pc_id, phone_id) = (pc.node.id(), phone.node.id());
    let (one, two) = (notice("1", "Pizza mı söylesek 🍕"), notice("2", ""));

    let sent = phone.node.send(pc_id, Content::Notice(one.clone())).await;
    assert_eq!(sent.unwrap(), Sent::Delivered);
    let got = wait_for(&mut pc.events, |e| match e {
        Event::Notice { notice, .. } => Some(notice.clone()),
        _ => None,
    });
    assert_eq!(got.await, one);
    let all = vec![one.clone(), two];
    let sent = phone.node.send(pc_id, Content::Notices(all.clone())).await;
    assert_eq!(sent.unwrap(), Sent::Delivered);
    let got = wait_for(&mut pc.events, |e| match e {
        Event::Notices { all, .. } => Some(all.clone()),
        _ => None,
    });
    assert_eq!(got.await, all);

    let reply = |text: String| Content::NoticeReply {
        key: "1".to_owned(),
        text,
    };
    let sent = pc.node.send(phone_id, reply("Olur".to_owned())).await;
    assert_eq!(sent.unwrap(), Sent::Delivered);
    let got = wait_for(&mut phone.events, |e| match e {
        Event::NoticeReply { key, text, .. } => Some((key.clone(), text.clone())),
        _ => None,
    });
    assert_eq!(got.await, ("1".to_owned(), "Olur".to_owned()));
    let long = pc.node.send(phone_id, reply("x".repeat(100_000))).await;
    assert!(matches!(long, Err(Error::TooLong)));

    // Nothing without a key, and nothing that would not fit.
    let nameless = phone.node.send(pc_id, Content::Notice(notice("", "x")));
    assert!(matches!(
        nameless.await,
        Err(Error::Refused(Refusal::Invalid))
    ));
    let many = Content::Notices(vec![one; 400]);
    assert!(matches!(
        phone.node.send(pc_id, many).await,
        Err(Error::TooLong)
    ));

    // Taking one away waits for the phone, an answer does not.
    pc.node.disconnect_for_tests();
    wait_for(&mut pc.events, offline).await;
    let answer = pc.node.send(phone_id, reply("Geç kaldı".to_owned())).await;
    let away = Content::DismissNotice {
        key: "1".to_owned(),
        time: 7,
    };
    let dismissed = pc.node.send(phone_id, away).await;
    assert!(dismissed.is_ok());
    // It may have been back already.
    assert!(matches!(answer, Err(Error::Offline) | Ok(Sent::Delivered)));
    let got = wait_for(&mut phone.events, |e| match e {
        Event::DismissNotice { key, time, .. } => Some((key.clone(), *time)),
        _ => None,
    });
    assert_eq!(got.await, ("1".to_owned(), 7));
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_needs_the_code_and_a_yes() {
    let mut pc = start(setup(DeviceKind::Computer)).await;
    let mut phone = start(setup(DeviceKind::Phone)).await;
    let failed = |e: &Event| match e {
        Event::PairingFailed { why, .. } => Some(*why),
        _ => None,
    };

    // An older code stops working when a new one is shown.
    let old = pc.node.invite();
    let ticket = pc.node.invite();
    phone.node.pair(old).unwrap();
    assert_eq!(
        wait_for(&mut phone.events, failed).await,
        PairingFailure::BadCode
    );

    phone.node.pair(ticket.clone()).unwrap();
    let asked = |e: &Event| match e {
        Event::PairingAsked { id, .. } => Some(*id),
        _ => None,
    };
    let id = wait_for(&mut pc.events, asked).await;
    // Someone else's yes does not count.
    pc.node.answer_pairing(pc.node.id(), true);
    pc.node.answer_pairing(id, false);
    assert_eq!(
        wait_for(&mut phone.events, failed).await,
        PairingFailure::Declined
    );

    // A new code while the question about the old one is open: the new one stays good.
    phone.node.pair(pc.node.invite()).unwrap();
    wait_for(&mut pc.events, asked).await;
    let newer = pc.node.invite();
    assert_eq!(
        wait_for(&mut phone.events, failed).await,
        PairingFailure::Declined
    );
    phone.node.pair(newer).unwrap();
    let id = wait_for(&mut pc.events, asked).await;
    pc.node.answer_pairing(id, false);
    assert_eq!(
        wait_for(&mut phone.events, failed).await,
        PairingFailure::Declined
    );

    // Used up by the refusal.
    phone.node.pair(ticket).unwrap();
    assert_eq!(
        wait_for(&mut phone.events, failed).await,
        PairingFailure::BadCode
    );
    assert!(pc.node.peers().is_empty() && phone.node.peers().is_empty());
    let own = pc.node.invite();
    assert!(
        pc.node.pair(own).is_err(),
        "a device cannot pair with itself"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn giving_up_reaches_the_computer() {
    let mut pc = start(setup(DeviceKind::Computer)).await;
    let mut phone = start(setup(DeviceKind::Phone)).await;
    phone.node.pair(pc.node.invite()).unwrap();
    let asked = |e: &Event| matches!(e, Event::PairingAsked { .. }).then_some(());
    wait_for(&mut pc.events, asked).await;
    phone.node.stop_pairing();
    let failed = |e: &Event| matches!(e, Event::PairingFailed { .. }).then_some(());
    wait_for(&mut pc.events, failed).await;
    assert!(pc.node.peers().is_empty() && phone.node.peers().is_empty());
    assert!(phone.events.try_recv().is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stranger_is_told_that_it_is_not_paired() {
    let (pc, _friend) = pair().await;
    let ticket = pc.node.invite();
    let mut setup = setup(DeviceKind::Phone);
    setup.peers.push(Peer {
        id: pc.node.id(),
        name: "PC".to_owned(),
        kind: DeviceKind::Computer,
        dials: true,
        addresses: ticket.peer.ip_addrs().copied().collect(),
    });
    let mut stranger = start(setup).await;
    wait_for(&mut stranger.events, |e| match e {
        Event::PeerRemoved { by_peer, .. } => {
            assert!(by_peer);
            Some(())
        }
        Event::Online { .. } => panic!("got in"),
        _ => None,
    })
    .await;
    assert!(stranger.node.peers().is_empty());
    assert_eq!(pc.node.peers().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_name_reaches_the_other_device() {
    let (pc, mut phone) = pair().await;
    pc.node.set_name("  Çalışma\u{7} odası ");
    let peer = wait_for(&mut phone.events, |e| {
        saved(e).filter(|p| p.name != "Computer")
    })
    .await;
    assert_eq!(peer.name, "Çalışma odası");
    assert_eq!(phone.node.peers()[0].peer.name, "Çalışma odası");
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_device_deletes_it_on_both_sides() {
    let (pc, mut phone) = pair().await;
    pc.node.forget(phone.node.id()).await.unwrap();
    assert!(pc.node.peers().is_empty());
    wait_for(&mut phone.events, |e| {
        matches!(e, Event::PeerRemoved { by_peer: true, .. }).then_some(())
    })
    .await;
    assert!(phone.node.peers().is_empty());
    let refused = pc.node.send(phone.node.id(), Content::Ring(true)).await;
    assert!(matches!(refused, Err(Error::NotPaired)));
}

/// A free port that a restarted computer can take again.
/// One that the system does not hand out by itself, or another test could get it in the meantime.
fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let first = 20_000 + (std::process::id() % 10_000) as u16;
    loop {
        let port = first + NEXT.fetch_add(1, Ordering::Relaxed);
        if UdpSocket::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

/// Like [`pair`], but the computer can come back under the same address.
async fn pair_restartable() -> (Device, impl Fn() -> Setup, Device) {
    pair_restartable_on(Handle::current()).await
}

async fn pair_restartable_on(computer: Handle) -> (Device, impl Fn() -> Setup, Device) {
    let (secret, port) = (new_secret(), free_port());
    let first = Setup {
        secret,
        port: Some(port),
        ..setup(DeviceKind::Computer)
    };
    let mut pc = computer.spawn(start(first)).await.unwrap();
    let mut phone = start(setup(DeviceKind::Phone)).await;
    phone.node.pair(pc.node.invite()).unwrap();
    let id = phone.node.id();
    wait_for(&mut pc.events, |e| {
        matches!(e, Event::PairingAsked { .. }).then_some(())
    })
    .await;
    pc.node.answer_pairing(id, true);
    let peer = wait_for(&mut pc.events, saved).await;
    wait_for(&mut phone.events, online).await;
    wait_for(&mut pc.events, online).await;
    let again = move || Setup {
        secret,
        kind: DeviceKind::Computer,
        peers: vec![peer.clone()],
        port: Some(port),
    };
    (pc, again, phone)
}

/// A program that is killed says no goodbye, and the next one knows nothing about the phone.
#[tokio::test(flavor = "multi_thread")]
async fn a_killed_program_is_noticed_when_it_comes_back() {
    let killed = Runtime::new().unwrap();
    let (mut pc, again, mut phone) = pair_restartable_on(killed.handle().clone()).await;
    // The phone still believes in the old link, so the computer has to find the phone.
    let address = wait_for(&mut pc.events, |event| match event {
        Event::RouteChanged { route, .. } => route.address,
        _ => None,
    })
    .await;
    killed.shutdown_background();
    drop(pc);
    let mut setup = again();
    setup.peers[0].addresses = vec![address];
    let mut pc = start(setup).await;
    wait_for(&mut pc.events, online).await;
    wait_for(&mut phone.events, online).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_wait_for_the_other_device() {
    let (pc, again, mut phone) = pair_restartable().await;
    let id = pc.node.id();
    phone.node.set_battery(Battery {
        percent: 40,
        charging: false,
        hot: false,
    });
    pc.node.close().await;
    drop(pc);
    wait_for(&mut phone.events, offline).await;

    for text in ["eski", "yeni"] {
        let sent = phone
            .node
            .send(
                id,
                Content::Clipboard {
                    text: text.to_owned(),
                    auto: true,
                },
            )
            .await;
        assert_eq!(sent.unwrap(), Sent::Queued);
    }
    let link = Content::Link("https://example.com/".to_owned());
    assert_eq!(phone.node.send(id, link).await.unwrap(), Sent::Queued);
    let ring = phone.node.send(id, Content::Ring(true)).await;
    assert!(matches!(ring, Err(Error::Offline)), "too late to ring");

    let mut pc = start(again()).await;
    let mut got = Vec::new();
    while got.len() < 3 {
        got.push(
            wait_for(&mut pc.events, |e| match e {
                Event::Battery { battery, .. } => Some(battery.percent.to_string()),
                Event::Clipboard { text, .. } => Some(text.clone()),
                Event::Link { url, .. } => Some(url.clone()),
                _ => None,
            })
            .await,
        );
    }
    assert_eq!(got, ["40", "yeni", "https://example.com/"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn files_arrive_whole() {
    let (mut pc, mut phone) = pair().await;
    let id = pc.node.id();
    let content = noise(5 * 1024 * 1024 + 17);
    for (expected, content) in [
        ("tatil.jpg", &content[..]),
        ("tatil (1).jpg", &content[1..]),
        ("tatil (2).jpg", &[]),
    ] {
        let file = source(phone.folder.path(), "../../tatil.jpg", content);
        // From a thread that knows nothing about Tokio, as when a window receives the file.
        std::thread::scope(|scope| {
            scope.spawn(|| phone.node.send_file(id, file).unwrap());
        });
        let done = wait_for(&mut pc.events, finished).await;
        let path = pc.folder.path().join("gelen").join(expected);
        assert_eq!(
            done,
            TransferState::Finished {
                path: Some(path.clone())
            }
        );
        assert!(fs::read(path).unwrap() == content, "{expected} differs");
        let done = wait_for(&mut phone.events, finished).await;
        assert_eq!(done, TransferState::Finished { path: None });
    }
    assert_eq!(parts(&pc), 0);

    // More than there really is.
    let mut file = source(phone.folder.path(), "kisa.txt", b"abc");
    file.size = 1000;
    phone.node.send_file(id, file).unwrap();
    let state = wait_for(&mut phone.events, finished).await;
    assert_eq!(state, TransferState::Failed(Failure::Unreadable));
    let state = wait_for(&mut pc.events, finished).await;
    assert!(matches!(state, TransferState::Failed(_)));
    assert_eq!(parts(&pc), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn either_side_can_cancel_a_file() {
    let (mut pc, mut phone) = pair().await;
    let running = |e: &Event| match e {
        Event::Transfer(t) if t.state == TransferState::Running && t.done > 0 => Some(t.id),
        _ => None,
    };
    for by_receiver in [false, true] {
        // Two empty gigabytes take no space and enough time.
        let path = phone.folder.path().join("buyuk");
        let file = File::create(&path).unwrap();
        file.set_len(2 << 30).unwrap();
        let source = FileSource {
            file: File::open(&path).unwrap(),
            name: "büyük.bin".to_owned(),
            size: 2 << 30,
            modified: 0,
            clipboard: false,
        };
        phone.node.send_file(pc.node.id(), source).unwrap();
        if by_receiver {
            pc.node
                .cancel_transfer(wait_for(&mut pc.events, running).await);
        } else {
            phone
                .node
                .cancel_transfer(wait_for(&mut phone.events, running).await);
        }
        for events in [&mut pc.events, &mut phone.events] {
            let state = wait_for(events, finished).await;
            assert_eq!(
                state,
                TransferState::Failed(Failure::Cancelled),
                "{by_receiver}"
            );
        }
        assert_eq!(parts(&pc), 0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interrupted_file_goes_on_where_it_stopped() {
    let (mut pc, again, mut phone) = pair_restartable().await;
    let content = noise(48 * 1024 * 1024);
    let file = source(phone.folder.path(), "film.mp4", &content);
    phone
        .node
        .allow_relay(phone.node.send_file(pc.node.id(), file).unwrap());
    wait_for(&mut pc.events, |e| match e {
        Event::Transfer(t) => (t.done > 1024 * 1024).then_some(()),
        _ => None,
    })
    .await;
    let Device { node, folder, .. } = pc;
    node.close().await;
    drop(node);
    wait_for(&mut phone.events, offline).await;

    let mut pc = start_in(again(), folder).await;
    let mut first = None;
    let path = wait_for(&mut pc.events, |e| match e {
        Event::Transfer(t) => {
            if t.state == TransferState::Running {
                first.get_or_insert(t.done);
            }
            match &t.state {
                TransferState::Finished { path } => path.clone(),
                TransferState::Failed(why) => panic!("{why:?}"),
                _ => None,
            }
        }
        _ => None,
    })
    .await;
    println!("went on at {first:?}");
    assert!(first.unwrap() >= 1024 * 1024, "started over");
    assert!(fs::read(path).unwrap() == content, "the file differs");
    let state = wait_for(&mut phone.events, finished).await;
    assert_eq!(state, TransferState::Finished { path: None });
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_can_be_cancelled_while_apart() {
    let (mut pc, mut phone) = pair().await;
    let path = phone.folder.path().join("buyuk");
    File::create(&path).unwrap().set_len(2 << 30).unwrap();
    let source = FileSource {
        file: File::open(&path).unwrap(),
        name: "büyük.bin".to_owned(),
        size: 2 << 30,
        modified: 0,
        clipboard: false,
    };
    phone.node.send_file(pc.node.id(), source).unwrap();
    wait_for(&mut pc.events, |e| match e {
        Event::Transfer(t) => (t.done > 0).then_some(()),
        _ => None,
    })
    .await;
    // The phone dials again a second later.
    pc.node.disconnect_for_tests();
    let id = wait_for(&mut pc.events, |e| match e {
        Event::Transfer(t) if t.state == TransferState::Waiting && t.done > 0 => Some(t.id),
        _ => None,
    })
    .await;
    pc.node.cancel_transfer(id);
    for events in [&mut pc.events, &mut phone.events] {
        let state = wait_for(events, finished).await;
        assert_eq!(state, TransferState::Failed(Failure::Cancelled));
    }
    assert_eq!(parts(&pc), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn says_when_a_file_cannot_be_saved() {
    let (mut pc, mut phone) = pair().await;
    // A file where the folder should be.
    fs::write(pc.folder.path().join("gelen"), b"").unwrap();
    let file = source(phone.folder.path(), "a.txt", b"abc");
    phone.node.send_file(pc.node.id(), file).unwrap();
    for events in [&mut pc.events, &mut phone.events] {
        let state = wait_for(events, finished).await;
        assert_eq!(state, TransferState::Failed(Failure::NotSaved));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_working_link_survives_a_network_change() {
    let (_pc, mut phone) = pair().await;
    phone.node.network_changed(true).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    while let Ok(event) = phone.events.try_recv() {
        assert!(offline(&event).is_none(), "gave up a working link");
    }
    assert!(phone.node.peers()[0].online);
}

#[test]
fn a_silent_link_is_given_up_after_a_network_change() {
    let pc_runtime = tokio::runtime::Runtime::new().unwrap();
    let phone_runtime = tokio::runtime::Runtime::new().unwrap();
    // The computer has its own runtime, so it can vanish without saying goodbye.
    let mut pc = pc_runtime.block_on(start(setup(DeviceKind::Computer)));
    let ticket = pc.node.invite();
    let mut phone = phone_runtime.block_on(async {
        let phone = start(setup(DeviceKind::Phone)).await;
        phone.node.pair(ticket).unwrap();
        phone
    });
    let id = phone.node.id();
    pc_runtime.block_on(wait_for(&mut pc.events, |e| {
        matches!(e, Event::PairingAsked { .. }).then_some(())
    }));
    pc.node.answer_pairing(id, true);
    phone_runtime.block_on(wait_for(&mut phone.events, online));
    pc_runtime.shutdown_background();
    std::mem::forget(pc);

    phone_runtime.block_on(async {
        // Without a network there is nobody to ask, so nothing may be given up yet.
        phone.node.network_changed(false).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(phone.node.peers()[0].online);
        let start = Instant::now();
        phone.node.network_changed(true).await;
        wait_for(&mut phone.events, offline).await;
        println!("gave up after {:?}", start.elapsed());
        assert!(start.elapsed() < Duration::from_secs(3));
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn music_and_calls_reach_the_other_side() {
    let (mut pc, mut phone) = pair().await;
    let (pc_id, phone_id) = (pc.node.id(), phone.node.id());
    let media = Media {
        players: vec![Player {
            id: "spotify".to_owned(),
            title: "Şarkı".to_owned(),
            playing: true,
            position: 61_000,
            duration: 180_000,
            cover_id: 7,
            cover: noise(80_000),
            ..Default::default()
        }],
        volume: Some(40),
    };
    pc.node
        .send(phone_id, Content::Media(media.clone()))
        .await
        .unwrap();
    let got = wait_for(&mut phone.events, |e| match e {
        Event::Media { media, .. } => Some(media.clone()),
        _ => None,
    });
    assert_eq!(got.await, media);

    let seek = Content::MediaCommand {
        player: "spotify".to_owned(),
        action: MediaAction::Seek,
        value: 90_000,
    };
    phone.node.send(pc_id, seek).await.unwrap();
    let call = Call {
        on: true,
        ringing: true,
        who: "Ayşe".to_owned(),
        ..Call::default()
    };
    let content = Content::Call(call.clone());
    phone.node.send(pc_id, content).await.unwrap();
    let got = wait_for(&mut pc.events, |e| match e {
        Event::MediaCommand { action, value, .. } => Some((*action, *value)),
        _ => None,
    });
    assert_eq!(got.await, (MediaAction::Seek, 90_000));
    wait_for(&mut pc.events, |e| {
        matches!(e, Event::Call { call: got, .. } if *got == call).then_some(())
    })
    .await;
    let content = Content::AnswerCall(false);
    pc.node.send(phone_id, content).await.unwrap();
    wait_for(&mut phone.events, |e| {
        matches!(e, Event::AnswerCall { accept: false, .. }).then_some(())
    })
    .await;
    pc.node.send(phone_id, Content::Focus(90)).await.unwrap();
    wait_for(&mut phone.events, |e| {
        matches!(e, Event::Focus { seconds: 90, .. }).then_some(())
    })
    .await;
    let loud = Media {
        volume: Some(900),
        ..Default::default()
    };
    let refused = pc.node.send(phone_id, Content::Media(loud)).await;
    assert!(matches!(refused, Err(Error::Refused(Refusal::Invalid))));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copied_picture_stays_out_of_the_downloads() {
    let (pc, mut phone) = pair().await;
    let content = noise(300_000);
    let picture = FileSource {
        clipboard: true,
        ..source(pc.folder.path(), "pano.png", &content)
    };
    pc.node.send_file(phone.node.id(), picture).unwrap();
    let path = wait_for(&mut phone.events, |e| match e {
        Event::Transfer(t) if t.clipboard => match &t.state {
            TransferState::Finished { path } => path.clone(),
            _ => None,
        },
        _ => None,
    })
    .await;
    assert_eq!(path, phone.folder.path().join("pano").join("pano.png"));
    assert_eq!(fs::read(path).unwrap(), content);
    assert!(!phone.folder.path().join("gelen").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_controls_the_computer_only_with_permission() {
    let (phone, mut computer) = pair().await;
    let (from, to) = (phone.node.id(), computer.node.id());
    let refused = phone.node.control(to).await.err();
    assert!(matches!(refused, Some(Error::Refused(Refusal::NotAllowed))));
    wait_for(&mut computer.events, |event| {
        (*event == Event::ControlWanted { id: from }).then_some(())
    })
    .await;

    computer.node.allow_control(from, true);
    let control = phone.node.control(to).await.unwrap();
    let click = |down| {
        InputAction::Button(Press {
            button: MouseButton::Left.into(),
            down,
        })
    };
    for _ in 0..100 {
        assert!(control.send(InputAction::Move(Move { x: 1.0, y: -0.5 })));
    }
    control.send(click(true));
    control.send(InputAction::Move(Move { x: 7.0, y: 0.0 }));
    control.send(click(false));

    // However the moves were packed, all of them come before the click.
    let mut way = (0.0, 0.0);
    let mut clicks = 0;
    while clicks < 2 {
        let action = wait_for(&mut computer.events, |event| match event {
            Event::Input { action, .. } => Some(action.clone()),
            _ => None,
        })
        .await;
        match action {
            InputAction::Move(by) => way = (way.0 + by.x, way.1 + by.y),
            InputAction::Button(press) => {
                clicks += 1;
                assert_eq!(press.down, clicks == 1);
                let expected = if clicks == 1 { 100.0 } else { 107.0 };
                assert_eq!(way, (expected, -50.0));
            }
            other => panic!("nobody sent {other:?}"),
        }
    }

    let ended = |event: &Event| (*event == Event::ControlEnded { id: from }).then_some(());
    drop(control);
    wait_for(&mut computer.events, ended).await;

    // A lost link lets go of the keys, and so does taking the permission back.
    let control = phone.node.control(to).await.unwrap();
    computer.node.allow_control(from, false);
    control.send(click(true));
    wait_for(&mut computer.events, ended).await;
    computer.node.allow_control(from, true);
    let _control = phone.node.control(to).await.unwrap();
    phone.node.disconnect_for_tests();
    wait_for(&mut computer.events, ended).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_gets_files_out_of_shared_folders() {
    let (mut phone, computer) = pair().await;
    let to = computer.node.id();
    let folder = computer.folder.path().join("Ders");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("not.txt"), "yarın sınav var").unwrap();
    assert_eq!(
        phone.node.list(to, String::new()).await.unwrap().entries,
        []
    );
    computer.node.share_folders(vec![SharedFolder {
        name: "Ders".to_owned(),
        path: folder.clone(),
        trash: Some("Çöp".to_owned()),
    }]);

    let inside = phone.node.list(to, "Ders".to_owned()).await.unwrap();
    assert_eq!(inside.entries[0].name, "not.txt");
    let missing = phone.node.fetch(to, "Ders/yok.txt".to_owned()).await;
    assert!(matches!(missing, Err(Error::Refused(Refusal::NotFound))));
    phone
        .node
        .fetch(to, "Ders/not.txt".to_owned())
        .await
        .unwrap();
    let path = wait_for(&mut phone.events, |event| match event {
        Event::Transfer(transfer) => match &transfer.state {
            TransferState::Finished { path } => path.clone(),
            _ => None,
        },
        _ => None,
    })
    .await;
    assert_eq!(fs::read_to_string(path).unwrap(), "yarın sınav var");

    let (old, new) = ("Ders/not.txt".to_owned(), "sınav.txt".to_owned());
    phone.node.rename(to, old.clone(), new).await.unwrap();
    assert!(folder.join("sınav.txt").exists());
    let gone = phone.node.delete(to, old).await;
    assert!(matches!(gone, Err(Error::Refused(Refusal::NotFound))));
    let new = "Ders/sınav.txt".to_owned();
    phone.node.delete(to, new).await.unwrap();
    assert!(!folder.join("sınav.txt").exists() && folder.join("Çöp").exists());
}

struct OnePicture(std::path::PathBuf);

impl Gallery for OnePicture {
    fn photos(&self, skip: u32, _: u32) -> Option<Photos> {
        let photo = Photo {
            id: 7,
            name: "kedi.jpg".to_owned(),
            ..Photo::default()
        };
        Some(Photos {
            some: vec![photo; usize::from(skip == 0)],
            count: 1,
        })
    }

    fn preview(&self, id: u64, side: u32) -> Option<Vec<u8>> {
        (id == 7).then(|| vec![1; side as usize])
    }

    fn open(&self, id: u64) -> Option<FileSource> {
        (id == 7).then(|| source(&self.0, "kedi.jpg", b"miyav"))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_sees_the_pictures_only_when_it_may() {
    let (phone, mut computer) = pair().await;
    let from = phone.node.id();
    let refused = computer.node.photos(from, 0, 10).await;
    assert!(matches!(refused, Err(Error::Refused(Refusal::NotAllowed))));

    let folder = phone.folder.path().to_owned();
    phone.node.show_gallery(Some(Arc::new(OnePicture(folder))));
    let photos = computer.node.photos(from, 0, 10).await.unwrap();
    assert_eq!((photos.count, photos.some[0].id), (1, 7));
    assert_eq!(
        computer.node.preview(from, 7, 200).await.unwrap().len(),
        200
    );
    let missing = computer.node.preview(from, 8, 200).await;
    assert!(matches!(missing, Err(Error::Refused(Refusal::NotFound))));
    computer.node.fetch_photo(from, 7).await.unwrap();
    let path = wait_for(&mut computer.events, |event| match event {
        Event::Transfer(transfer) => match &transfer.state {
            TransferState::Finished { path } => path.clone(),
            _ => None,
        },
        _ => None,
    })
    .await;
    assert_eq!(fs::read_to_string(path).unwrap(), "miyav");
    phone.node.show_gallery(None);
    assert!(computer.node.photos(from, 0, 10).await.is_err());
}

#[derive(Default)]
struct OneLetter(Mutex<Vec<SendText>>);

impl Inbox for OneLetter {
    fn threads(&self, wanted: MoreThreads) -> Option<Threads> {
        let people = vec![Person::default(); usize::from(!wanted.query.is_empty())];
        Some(Threads {
            people,
            ..Threads::default()
        })
    }

    fn texts(&self, _: MoreTexts) -> Option<Texts> {
        Some(Texts::default())
    }

    fn send(&self, text: SendText) -> Option<()> {
        self.0.lock().unwrap().push(text);
        Some(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_writes_text_messages_only_when_it_may() {
    let (phone, mut computer) = pair().await;
    let to = phone.node.id();
    let text = SendText {
        thread: 0,
        number: "0555 000 00 00".to_owned(),
        text: "Geldim".to_owned(),
    };
    let refused = computer.node.send_text(to, text.clone()).await;
    assert!(matches!(refused, Err(Error::Refused(Refusal::NotAllowed))));

    let inbox = Arc::new(OneLetter::default());
    phone.node.show_inbox(Some(inbox.clone()));
    computer.node.send_text(to, text.clone()).await.unwrap();
    assert_eq!(*inbox.0.lock().unwrap(), std::slice::from_ref(&text));
    let company = SendText {
        number: "BANKA".to_owned(),
        ..text
    };
    let refused = computer.node.send_text(to, company).await;
    assert!(matches!(refused, Err(Error::Refused(Refusal::Invalid))));
    let query = MoreThreads {
        query: "ali".to_owned(),
        ..MoreThreads::default()
    };
    let found = computer.node.threads(to, query).await.unwrap();
    assert_eq!(found.people.len(), 1);
    let content = Content::TextsChanged;
    phone.node.send(computer.node.id(), content).await.unwrap();
    wait_for(&mut computer.events, |event| {
        matches!(event, Event::TextsChanged { .. }).then_some(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_hears_the_computer_only_when_it_may() {
    let (mut pc, phone) = pair().await;
    let (pc_id, phone_id) = (pc.node.id(), phone.node.id());
    let refused = phone.node.listen(pc_id, false).await;
    assert!(matches!(refused, Err(Error::Refused(Refusal::NotAllowed))));
    wait_for(&mut pc.events, |e| {
        matches!(e, Event::ControlWanted { .. }).then_some(())
    })
    .await;

    pc.node.allow_control(phone_id, true);
    let listener = phone.node.listen(pc_id, false).await.unwrap();
    wait_for(&mut pc.events, |e| {
        matches!(e, Event::Listening { on: true, .. }).then_some(())
    })
    .await;
    assert_eq!(pc.node.listeners(), 1);
    pc.node.play(vec![1, 2, 3, 4]);
    assert_eq!(listener.next().await.unwrap(), [1, 2, 3, 4][..]);

    // Nobody hears old sound: whoever was away goes on with the newest.
    for number in 0..100 {
        pc.node.play(vec![number; 4]);
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    pc.node.play(vec![200; 4]);
    assert_eq!(listener.next().await.unwrap(), [200; 4][..]);

    drop(listener);
    wait_for(&mut pc.events, |e| {
        matches!(e, Event::Listening { on: false, .. }).then_some(())
    })
    .await;
    assert_eq!(pc.node.listeners(), 0);

    // With less data it arrives in packets of 20 ms.
    let listener = phone.node.listen(pc_id, true).await.unwrap();
    wait_for(&mut pc.events, |e| {
        matches!(e, Event::Listening { on: true, .. }).then_some(())
    })
    .await;
    pc.node.play(vec![0; 3000]);
    pc.node.play(vec![0; 840]);
    assert_eq!(listener.next().await.unwrap().len(), 3840);
    drop(listener);

    // Taking the permission back ends it too.
    let listener = phone.node.listen(pc_id, false).await.unwrap();
    pc.node.allow_control(phone_id, false);
    pc.node.play(vec![0; 4]);
    assert!(listener.next().await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_computer_knows_that_the_other_one_is_used() {
    let (desk, mut phone) = pair().await;
    let mut laptop = start(setup(DeviceKind::Computer)).await;
    let shown = phone.node.pair(laptop.node.invite()).unwrap();
    let id = wait_for(&mut laptop.events, |e| match e {
        Event::PairingAsked { id, code, .. } => {
            assert_eq!(*code, shown);
            Some(*id)
        }
        _ => None,
    })
    .await;
    // Also counts for one that only comes later.
    desk.node.set_in_use(true);
    laptop.node.answer_pairing(id, true);
    wait_for(&mut laptop.events, online).await;
    wait_for(&mut phone.events, online).await;

    let becomes = async |device: &Device, wanted: bool| {
        let same = async {
            while device.node.is_other_in_use() != wanted {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        let same = timeout(Duration::from_secs(20), same).await;
        same.expect("it never learned that");
    };
    becomes(&laptop, true).await;
    assert!(!desk.node.is_other_in_use(), "it is not its own neighbour");
    laptop.node.set_in_use(true);
    becomes(&desk, true).await;
    desk.node.set_in_use(false);
    becomes(&laptop, false).await;
    // One that is switched off is not used any more.
    laptop.node.close().await;
    becomes(&desk, false).await;
}

/// Waits until the box of this device looks like that.
async fn shelf_until(device: &mut Device, fits: impl Fn(&[ShelfEntry]) -> bool) -> Vec<ShelfEntry> {
    let looks = async {
        loop {
            let now = device.node.shelf();
            if fits(&now) {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(30), looks)
        .await
        .expect("the box never looked like that")
}

fn file_here(entry: &ShelfEntry) -> Option<&Path> {
    match &entry.content {
        ShelfContent::File { path, .. } => path.as_deref(),
        ShelfContent::Note(_) => None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_devices_have_the_same_box() {
    let (mut pc, mut phone) = pair().await;
    let note = pc.node.shelve_note(" süt al ".to_owned()).await.unwrap();
    let small = noise(300_000);
    let file = source(phone.folder.path(), "liste.pdf", &small);
    phone.node.shelve_file(file).await.unwrap();
    for device in [&mut pc, &mut phone] {
        let all = shelf_until(device, |all| {
            all.len() == 2 && all.iter().any(|one| file_here(one).is_some())
        })
        .await;
        assert!(all.iter().any(|one| {
            one.content == ShelfContent::Note("süt al".to_owned()) && one.from == "Computer"
        }));
        let path = all.iter().find_map(file_here).unwrap();
        assert_eq!(path.file_name().unwrap(), "liste.pdf");
        assert_eq!(fs::read(path).unwrap(), small);
        let id = all.iter().find(|one| file_here(one).is_some()).unwrap().id;
        for name in ["liste.pdf", "liste (1).pdf"] {
            let folder = device.folder.path().join("masaüstü");
            let copy = device.node.save_shelved(id, folder).await.unwrap();
            assert_eq!(copy.file_name().unwrap(), name);
            assert_eq!(fs::read(&copy).unwrap(), small);
            assert!(!fs::metadata(&copy).unwrap().permissions().readonly());
        }
    }
    // It is no download, so it does not show up among them.
    assert!(!pc.folder.path().join("gelen/liste.pdf").exists());
    while let Ok(event) = pc.events.try_recv() {
        assert!(!matches!(event, Event::Transfer(_)));
    }

    phone.node.pin_shelved(note, true).await;
    shelf_until(&mut pc, |all| all[0].pinned && all[0].id == note).await;
    pc.node.remove_shelved(note).await;
    shelf_until(&mut phone, |all| all.len() == 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_large_file_in_the_box_comes_when_it_is_wanted() {
    let (pc, mut phone) = pair().await;
    let large = noise(21 * 1024 * 1024);
    let file = source(pc.folder.path(), "video.mp4", &large);
    let id = pc.node.shelve_file(file).await.unwrap();
    let all = shelf_until(&mut phone, |all| all.len() == 1).await;
    assert_eq!(file_here(&all[0]), None);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(file_here(&phone.node.shelf()[0]), None);
    phone.node.fetch_shelved(id).await.unwrap();
    let all = shelf_until(&mut phone, |all| file_here(&all[0]).is_some()).await;
    assert!(fs::read(file_here(&all[0]).unwrap()).unwrap() == large);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_box_catches_up_after_time_apart() {
    let (pc, again, mut phone) = pair_restartable().await;
    let old = phone.node.shelve_note("eski".to_owned()).await.unwrap();
    let mut pc = pc;
    shelf_until(&mut pc, |all| all.len() == 1).await;
    let mut saved = Vec::new();
    while let Ok(event) = pc.events.try_recv() {
        if let Event::ShelfSaved(bytes) = event {
            saved = bytes;
        }
    }
    let Device { node, folder, .. } = pc;
    node.close().await;
    drop(node);
    wait_for(&mut phone.events, offline).await;
    phone.node.remove_shelved(old).await;
    phone.node.shelve_note("yeni".to_owned()).await.unwrap();
    let mut pc = start_with(again(), folder, saved).await;
    assert_eq!(pc.node.shelf().len(), 1);
    let all = shelf_until(&mut pc, |all| {
        all.len() == 1 && all[0].content == ShelfContent::Note("yeni".to_owned())
    })
    .await;
    assert_eq!(all, phone.node.shelf());
}
