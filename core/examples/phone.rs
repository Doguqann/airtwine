//! Plays the phone, so that the computer program can be tried without one.
//!
//! phone FOLDER [CODE]   then on the keyboard: `text ...`, `link ...`, `file PATH`,
//! `picture PATH`, `battery PERCENT [charging] [hot]`, `call on|off`, `notice KEY|APP|WHO|TEXT`,
//! `news KEY|APP|TITLE|TEXT`, `gone KEY`,
//! `media TITLE|ARTIST|playing|paused`, `command PLAYER play|pause|next|seek MS|volume N`, `listen FILE`,
//! `quit`

use std::{fs, io::BufRead, path::PathBuf, sync::Arc, time::SystemTime};

use airtwine_core::{
    Battery, Call, Config, Content, DeviceKind, Event, FileSource, Media, MediaAction, Node,
    Notice, NoticeLine, Peer, Player, Reach, Ticket, new_secret,
};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().expect("FOLDER"));
    fs::create_dir_all(&folder)?;
    let key = folder.join("key");
    let secret = match fs::read(&key) {
        Ok(bytes) => bytes.try_into().expect("32 bytes"),
        Err(_) => {
            let new = new_secret();
            fs::write(&key, new)?;
            new
        }
    };
    let known = folder.join("computer");
    let peers = match fs::read_to_string(&known) {
        Ok(text) => {
            let mut lines = text.lines();
            vec![Peer {
                id: lines.next().unwrap_or_default().parse()?,
                name: "PC".to_owned(),
                kind: DeviceKind::Computer,
                dials: true,
                addresses: lines.filter_map(|a| a.parse().ok()).collect(),
            }]
        }
        Err(_) => Vec::new(),
    };
    let config = Config {
        secret,
        name: "Deneme telefonu".to_owned(),
        kind: DeviceKind::Phone,
        app: "test".to_owned(),
        downloads: folder.join("gelen"),
        clipboard: folder.join("pano"),
        shelf: folder.join("kutu"),
        shelf_items: Vec::new(),
        peers,
        port: None,
        reach: Reach::Everywhere,
    };
    let start = SystemTime::now();
    let on_event = Arc::new(move |event: Event| {
        let seconds = start.elapsed().unwrap_or_default().as_secs_f64();
        println!("{seconds:7.2} {event:?}");
        match event {
            Event::PeerSaved(peer) => {
                let addresses = peer.addresses.iter().map(|a| format!("\n{a}"));
                let _ = fs::write(&known, peer.id.to_string() + &addresses.collect::<String>());
            }
            Event::PeerRemoved { .. } => drop(fs::remove_file(&known)),
            _ => {}
        }
    });
    let node = Node::start(config, on_event).await?;
    node.set_battery(Battery {
        percent: 64,
        charging: false,
        hot: false,
    });
    if let Some(code) = args.next() {
        println!("code {}", node.pair(Ticket::decode(&code)?)?);
    }
    let (tx, mut lines) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    while let Some(line) = lines.recv().await {
        let (command, rest) = line.split_once(' ').unwrap_or((&line, ""));
        let Some(computer) = node.peers().first().map(|status| status.peer.id) else {
            println!("not paired");
            continue;
        };
        match command {
            "text" => println!(
                "{:?}",
                node.send(
                    computer,
                    Content::Clipboard {
                        text: rest.to_owned(),
                        auto: false
                    }
                )
                .await
            ),
            "link" => println!(
                "{:?}",
                node.send(computer, Content::Link(rest.to_owned())).await
            ),
            // What the computer plays, as bare samples.
            "listen" | "listen-small" => {
                match node.listen(computer, command == "listen-small").await {
                    Ok(listener) => {
                        let path = rest.to_owned();
                        tokio::spawn(async move {
                            let mut all = Vec::new();
                            while let Some(piece) = listener.next().await {
                                all.extend_from_slice(&piece.samples);
                                let _ = fs::write(&path, &all);
                            }
                            println!("heard {} bytes", all.len());
                        });
                    }
                    Err(err) => println!("{err:?}"),
                }
            }
            "found" => println!("{:?}", node.send(computer, Content::Ring(false)).await),
            "battery" => node.set_battery(Battery {
                percent: rest.split(' ').next().unwrap_or_default().parse()?,
                charging: rest.contains("charging"),
                hot: rest.contains("hot"),
            }),
            "call" => println!(
                "{:?}",
                node.send(
                    computer,
                    Content::Call(Call {
                        on: rest == "on",
                        ..Call::default()
                    })
                )
                .await
            ),
            "notice" | "news" => {
                let parts: Vec<_> = rest.split('|').map(str::to_owned).collect();
                let [key, app, who, text] = parts.try_into().expect("four parts");
                let time = SystemTime::UNIX_EPOCH.elapsed()?.as_millis() as u64;
                let notice = Notice {
                    key,
                    app: format!("com.{}", app.to_lowercase()),
                    app_name: app,
                    title: who.clone(),
                    text: text.clone(),
                    time,
                    can_reply: command == "notice",
                    lines: match command {
                        "notice" => vec![NoticeLine { who, text, time }],
                        _ => Vec::new(),
                    },
                    ..Default::default()
                };
                println!("{:?}", node.send(computer, Content::Notice(notice)).await);
            }
            "gone" => {
                let time = SystemTime::UNIX_EPOCH.elapsed()?.as_millis() as u64;
                let key = rest.to_owned();
                println!(
                    "{:?}",
                    node.send(computer, Content::NoticeGone { key, time }).await
                );
            }
            "media" => {
                let parts: Vec<_> = rest.split('|').collect();
                let cover = fs::read(folder.join("kapak.jpg")).unwrap_or_default();
                let player = Player {
                    id: "deneme".to_owned(),
                    app: "Spotify".to_owned(),
                    title: parts[0].to_owned(),
                    artist: parts[1].to_owned(),
                    playing: parts[2] == "playing",
                    position: 61_000,
                    duration: 204_000,
                    can_seek: true,
                    can_next: true,
                    can_previous: true,
                    cover_id: cover.len() as u64,
                    cover,
                };
                let media = Media {
                    players: vec![player],
                    volume: Some(40),
                };
                println!("{:?}", node.send(computer, Content::Media(media)).await);
            }
            "command" => {
                let parts: Vec<_> = rest.split(' ').collect();
                let action = match parts[1] {
                    "play" => MediaAction::Play,
                    "pause" => MediaAction::Pause,
                    "next" => MediaAction::Next,
                    "seek" => MediaAction::Seek,
                    _ => MediaAction::Volume,
                };
                let command = Content::MediaCommand {
                    player: parts[0].to_owned(),
                    action,
                    value: parts.get(2).map_or(Ok(0), |value| value.parse())?,
                };
                println!("{:?}", node.send(computer, command).await);
            }
            "file" | "picture" => {
                let path = PathBuf::from(rest);
                let file = fs::File::open(&path)?;
                node.send_file(
                    computer,
                    FileSource {
                        size: file.metadata()?.len(),
                        name: path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into(),
                        modified: 0,
                        clipboard: command == "picture",
                        file,
                    },
                )?;
            }
            "quit" => break,
            _ => println!("?"),
        }
    }
    node.close().await;
    Ok(())
}
