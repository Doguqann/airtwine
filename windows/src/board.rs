//! The buttons that the person makes for the phone, and what they do.
//!
//! The phone never says what to run. It sends the id of a button that was made here.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use airtwine_core::{
    Board, Content, DeviceId, Ending, Field, Output, Page as SentPage, Pressed, Tile as SentTile,
};
use serde::{Deserialize, Serialize};
use tauri::{Emitter, State, async_runtime};

use crate::{
    app::{Answer, App},
    commands, input, media, system,
    text::TEXT,
};

const MAX_RUNS: usize = 8;
const MAX_WAIT: u64 = 60_000;

#[derive(Clone, Serialize, Deserialize)]
pub struct Page {
    pub id: String,
    pub name: String,
    /// Such as `powerpnt.exe`. The phone shows this page while that program is in front.
    #[serde(default)]
    pub program: String,
    pub tiles: Vec<Tile>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Tile {
    pub id: String,
    pub label: String,
    pub icon: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub confirm: bool,
    pub action: Action,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Action {
    /// All of them together, by the numbers that Windows has for them.
    Keys {
        keys: Vec<u16>,
    },
    /// A program, a file, a folder or a web page.
    Open {
        what: String,
    },
    Text {
        text: String,
    },
    /// Mutes the microphone, or gives it its voice back.
    Microphone,
    Command(Script),
    /// In milliseconds. Only between other steps.
    Wait {
        time: u64,
    },
    Steps {
        steps: Vec<Action>,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Script {
    pub file: String,
    #[serde(default)]
    pub args: String,
    /// Seconds, 0 for no limit.
    #[serde(default)]
    pub limit: u32,
}

/// Who pressed, nobody for the computer itself, and the number they gave it.
type Run = (Option<DeviceId>, u64);

#[derive(Default)]
pub struct Boards {
    pub pages: Mutex<Vec<Page>>,
    /// Set to stop it.
    runs: Mutex<HashMap<Run, Arc<AtomicBool>>>,
    /// The page that was shown last because of the program in front.
    shown: Mutex<String>,
    next_test: AtomicU64,
}

impl Boards {
    pub fn new(pages: Vec<Page>) -> Self {
        Self {
            pages: Mutex::new(pages),
            ..Default::default()
        }
    }
}

/// What a new computer starts with.
pub fn first_pages() -> Vec<Page> {
    let words = &TEXT.first_tiles;
    let tile = |at: usize, icon: &str, color: &str, action| Tile {
        id: format!("first-{at}"),
        label: words[at].to_owned(),
        icon: icon.to_owned(),
        color: color.to_owned(),
        confirm: false,
        action,
    };
    let keys = |keys: &[u16]| Action::Keys {
        keys: keys.to_vec(),
    };
    vec![Page {
        id: "first".to_owned(),
        name: TEXT.first_page.to_owned(),
        program: String::new(),
        tiles: vec![
            tile(0, "skip-back-fill", "", keys(&[0xb1])),
            tile(1, "play-fill", "orange", keys(&[0xb3])),
            tile(2, "skip-forward-fill", "", keys(&[0xb0])),
            tile(3, "speaker-low", "", keys(&[0xae])),
            tile(4, "speaker-slash", "", keys(&[0xad])),
            tile(5, "speaker-high", "", keys(&[0xaf])),
            tile(6, "desktop", "", keys(&[0x5b, 0x44])),
            tile(7, "cards", "", keys(&[0x5b, 0x09])),
            tile(8, "microphone-slash", "red", Action::Microphone),
        ],
    }]
}

impl Action {
    fn script(&self) -> Option<&Script> {
        match self {
            Self::Command(script) => Some(script),
            _ => None,
        }
    }

    /// Everything but a command, which takes longer and has something to say.
    fn act(&self, stop: &Arc<AtomicBool>) -> Result<(), &'static str> {
        match self {
            Self::Keys { keys } => input::chord(keys),
            Self::Open { what } => {
                let what = what.trim();
                if what.is_empty() {
                    return Err("failed");
                }
                system::open(what.as_ref());
            }
            Self::Text { text } => input::write(text),
            Self::Microphone => media::flip_microphone().map_err(|err| {
                tracing::warn!("microphone: {err}");
                "failed"
            })?,
            Self::Wait { time } => {
                let start = Instant::now();
                let time = Duration::from_millis((*time).min(MAX_WAIT));
                while !stop.load(Ordering::Relaxed) {
                    let left = time.saturating_sub(start.elapsed());
                    if left.is_zero() {
                        break;
                    }
                    thread::sleep(left.min(Duration::from_millis(100)));
                }
            }
            Self::Steps { steps } => {
                for step in steps {
                    if stop.load(Ordering::Relaxed) {
                        return Err("stopped");
                    }
                    match step {
                        // One inside the other could go on forever.
                        Self::Steps { .. } => return Err("failed"),
                        Self::Command(script) => {
                            let ending = commands::run(script, &[], stop, |_| {});
                            if !matches!(ending, Ok(Ending::Good)) {
                                return Err("failed");
                            }
                        }
                        _ => step.act(stop)?,
                    }
                }
            }
            Self::Command(_) => return Err("failed"),
        }
        Ok(())
    }
}

impl App {
    /// Tells one phone, or all of them, which buttons there are.
    pub fn share_board(self: &Arc<Self>, only: Option<DeviceId>) {
        let pages = self.boards.pages.lock().unwrap().clone();
        let app = self.clone();
        async_runtime::spawn(async move {
            // Asking for the microphone can take a moment.
            let board = async_runtime::spawn_blocking(move || to_send(&pages)).await;
            let Ok(board) = board else { return };
            for id in app.online_phones(only) {
                if let Some(node) = app.node() {
                    let _ = node.send(id, Content::Board(board.clone())).await;
                }
            }
            app.boards.shown.lock().unwrap().clear();
            app.on_front();
        });
    }

    /// Another program came to the front.
    pub fn on_front(self: &Arc<Self>) {
        let page = {
            let pages = self.boards.pages.lock().unwrap();
            if pages.iter().all(|page| page.program.is_empty()) {
                return;
            }
            let program = system::program_in_front().unwrap_or_default();
            let fits = |page: &&Page| page.program.eq_ignore_ascii_case(&program);
            let found = pages.iter().filter(|p| !p.program.is_empty()).find(fits);
            found.map(|page| page.id.clone()).unwrap_or_default()
        };
        if std::mem::replace(&mut *self.boards.shown.lock().unwrap(), page.clone()) == page {
            return;
        }
        let app = self.clone();
        async_runtime::spawn(async move {
            for id in app.online_phones(None) {
                if let Some(node) = app.node() {
                    let _ = node.send(id, Content::ShowPage(page.clone())).await;
                }
            }
        });
    }

    pub fn on_pressed(self: &Arc<Self>, id: DeviceId, pressed: Pressed) {
        self.press(Some(id), &pressed.tile, pressed.values, pressed.run);
    }

    /// `from` is empty when the person tries the button on the computer itself.
    fn press(self: &Arc<Self>, from: Option<DeviceId>, tile: &str, values: Vec<String>, run: u64) {
        let action = {
            let pages = self.boards.pages.lock().unwrap();
            let mut tiles = pages.iter().flat_map(|page| &page.tiles);
            tiles
                .find(|one| one.id == tile)
                .map(|one| one.action.clone())
        };
        let Some(action) = action else {
            // The phone still shows a button that was deleted meanwhile.
            return self.share_board(from);
        };
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut runs = self.boards.runs.lock().unwrap();
            if runs.len() >= MAX_RUNS {
                return self.say(from, run, TEXT.too_many.to_owned(), Ending::Failed);
            }
            runs.insert((from, run), stop.clone());
        }
        let app = self.clone();
        thread::spawn(move || {
            let ending = match action.script() {
                Some(script) => commands::run(script, &values, &stop, |text| {
                    app.say(from, run, text, Ending::None);
                })
                .unwrap_or_else(|err| {
                    app.say(from, run, format!("{err:#}"), Ending::None);
                    Ending::Failed
                }),
                None => match system::with_com(|| action.act(&stop)) {
                    _ if stop.load(Ordering::Relaxed) => Ending::Stopped,
                    Ok(()) => Ending::Good,
                    Err(_) => Ending::Failed,
                },
            };
            app.boards.runs.lock().unwrap().remove(&(from, run));
            app.say(from, run, String::new(), ending);
            if matches!(action, Action::Microphone) {
                app.share_board(None);
            }
        });
    }

    /// Waits until it is out, so that the lines stay in order.
    fn say(&self, to: Option<DeviceId>, run: u64, text: String, ending: Ending) {
        let Some(id) = to else {
            let word = match ending {
                Ending::None => "",
                Ending::Good => "good",
                Ending::Failed => "failed",
                Ending::Stopped => "stopped",
                Ending::TimedOut => "timed-out",
            };
            let _ = self.handle.emit("output", (run, text, word));
            return;
        };
        let output = Output {
            run,
            text,
            ending: ending.into(),
        };
        if let Some(node) = self.node() {
            let _ = async_runtime::block_on(node.send(id, Content::Output(output)));
        }
    }

    pub fn stop_run(&self, from: Option<DeviceId>, run: u64) {
        if let Some(stop) = self.boards.runs.lock().unwrap().get(&(from, run)) {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

fn to_send(pages: &[Page]) -> Board {
    let quiet = system::with_com(media::is_microphone_off).unwrap_or(false);
    let tile = |tile: &Tile| SentTile {
        id: tile.id.clone(),
        label: tile.label.clone(),
        icon: tile.icon.clone(),
        color: tile.color.clone(),
        on: quiet && matches!(tile.action, Action::Microphone),
        confirm: tile.confirm,
        fields: tile
            .action
            .script()
            .map_or_else(Vec::<Field>::new, |script| commands::fields(&script.args)),
        talks: tile.action.script().is_some(),
    };
    Board {
        pages: pages
            .iter()
            .map(|page| SentPage {
                id: page.id.clone(),
                name: page.name.clone(),
                tiles: page.tiles.iter().map(tile).collect(),
            })
            .collect(),
    }
}

type Shared<'a> = State<'a, Arc<App>>;

#[tauri::command]
pub fn board(app: Shared<'_>) -> Vec<Page> {
    app.boards.pages.lock().unwrap().clone()
}

#[tauri::command]
pub fn save_board(app: Shared<'_>, pages: Vec<Page>) {
    app.store.save_board(&pages);
    *app.boards.pages.lock().unwrap() = pages;
    app.share_board(None);
}

/// Returns the number that comes back with the output.
#[tauri::command]
pub fn try_tile(app: Shared<'_>, tile: &str, values: Vec<String>) -> u64 {
    let run = app.boards.next_test.fetch_add(1, Ordering::Relaxed);
    app.press(None, tile, values, run);
    run
}

#[tauri::command]
pub fn stop_test(app: Shared<'_>, run: u64) {
    app.stop_run(None, run);
}

#[tauri::command]
pub async fn pick_program(window: tauri::WebviewWindow) -> Option<String> {
    let picker = rfd::AsyncFileDialog::new().set_parent(&window);
    let file = picker.pick_file().await?;
    Some(file.path().display().to_string())
}

/// What runs with a window right now, such as `chrome.exe`.
#[tauri::command]
pub fn open_programs() -> Vec<String> {
    system::open_programs()
}

/// Whether a phone may be mouse and keyboard and press the buttons.
#[tauri::command]
pub fn allow_control(app: Shared<'_>, id: &str, yes: bool) -> Answer {
    let id: DeviceId = id.parse().map_err(|_| "failed")?;
    app.allow_control(id, yes);
    Ok("ok")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_can_be_stopped() {
        let stop = Arc::new(AtomicBool::new(false));
        let wait = || Action::Wait { time: MAX_WAIT };
        let steps = Action::Steps {
            steps: vec![wait(), wait()],
        };
        let start = Instant::now();
        let later = stop.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            later.store(true, Ordering::Relaxed);
        });
        assert_eq!(steps.act(&stop), Err("stopped"));
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
