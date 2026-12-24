//! Programs and scripts behind the buttons. What they print goes to whoever pressed.

use std::{
    io::Read,
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{RecvTimeoutError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use airtwine_core::{Ending, Field};
use anyhow::{Context, Result, ensure};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar},
    System::{
        JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject},
        Threading::CREATE_NO_WINDOW,
    },
};

use crate::board::Script;

/// Lines come together for this long, so that a chatty program does not flood the link.
const GATHER: Duration = Duration::from_millis(120);
/// Nobody reads more than that on a phone.
const MAX_OUTPUT: usize = 256 * 1024;
const MAX_VALUE: usize = 1000;

/// Everything that a program starts belongs to it, so that all of it can be stopped.
struct Job(HANDLE);

impl Job {
    fn around(child: &Child) -> Result<Self> {
        // SAFETY: both handles are open.
        unsafe {
            let job = Self(CreateJobObjectW(None, None)?);
            AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle()))?;
            Ok(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: opened in `around` and closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Blocks until it is over. `say` gets the output in pieces.
pub fn run(
    script: &Script,
    values: &[String],
    stop: &Arc<AtomicBool>,
    mut say: impl FnMut(String),
) -> Result<Ending> {
    let mut command = prepare(script, values)?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .with_context(|| script.file.clone())?;
    let job = Job::around(&child)?;

    let (tx, rx) = sync_channel::<Vec<u8>>(64);
    let pipes: [Option<Box<dyn Read + Send>>; 2] = [
        child.stdout.take().map(|pipe| Box::new(pipe) as _),
        child.stderr.take().map(|pipe| Box::new(pipe) as _),
    ];
    for mut pipe in pipes.into_iter().flatten() {
        let tx = tx.clone();
        thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(size @ 1..) = pipe.read(&mut buffer) {
                if tx.send(buffer[..size].to_vec()).is_err() {
                    return;
                }
            }
        });
    }
    drop(tx);

    let start = Instant::now();
    let limit = (script.limit > 0).then(|| Duration::from_secs(script.limit.into()));
    let mut waiting = Vec::new();
    let mut said = 0;
    let mut open = true;
    let mut ending = None;
    let mut last = Instant::now();
    loop {
        if open {
            match rx.recv_timeout(GATHER) {
                Ok(bytes) => waiting.extend(bytes),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => open = false,
            }
        } else {
            thread::sleep(GATHER);
        }
        let over = child.try_wait()?;
        if ending.is_none() {
            if stop.load(Ordering::Relaxed) {
                ending = Some(Ending::Stopped);
            } else if limit.is_some_and(|limit| start.elapsed() > limit) {
                ending = Some(Ending::TimedOut);
            }
            if ending.is_some() {
                // SAFETY: the job is open.
                let _ = unsafe { TerminateJobObject(job.0, 1) };
            }
        }
        // What it left running keeps the pipes open, but the command itself is done.
        let done = over.is_some() && (!open || last.elapsed() > GATHER * 4);
        if last.elapsed() >= GATHER || done {
            let text = decode(&mut waiting, done);
            if !text.is_empty() && said < MAX_OUTPUT {
                said += text.len();
                say(text);
            }
            if over.is_none() || !waiting.is_empty() {
                last = Instant::now();
            }
        }
        if done {
            let good = over.is_some_and(|status| status.success());
            return Ok(ending.unwrap_or(if good { Ending::Good } else { Ending::Failed }));
        }
    }
}

fn prepare(script: &Script, values: &[String]) -> Result<Command> {
    let file = Path::new(&script.file);
    ensure!(file.is_file(), "{} is not there", script.file);
    let kind = file.extension().unwrap_or_default().to_ascii_lowercase();
    let mut command = match kind.to_str() {
        Some("py" | "pyw") => {
            let mut python = Command::new("py");
            python.arg("-u").arg(file);
            python.env("PYTHONUTF8", "1");
            python
        }
        Some("ps1") => {
            let mut shell = Command::new("powershell");
            shell.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-File"]);
            shell.arg(file);
            shell
        }
        _ => Command::new(file),
    };
    // Each value stays one argument, whatever the phone puts into it.
    command.args(fill(&script.args, values));
    if let Some(folder) = file.parent() {
        command.current_dir(folder);
    }
    Ok(command)
}

/// `{Name}` and `{Name=what it starts with}` in the arguments are asked for on the phone.
pub fn fields(args: &str) -> Vec<Field> {
    let mut all: Vec<Field> = Vec::new();
    for part in args.split('{').skip(1) {
        let Some((inside, _)) = part.split_once('}') else {
            continue;
        };
        let (name, value) = inside.split_once('=').unwrap_or((inside, ""));
        let name = name.trim();
        if !name.is_empty() && all.iter().all(|field| field.name != name) {
            all.push(Field {
                name: name.to_owned(),
                value: value.trim().to_owned(),
            });
        }
    }
    all
}

fn fill(args: &str, values: &[String]) -> Vec<String> {
    let fields = fields(args);
    let value = |inside: &str| {
        let name = inside.split('=').next().unwrap_or_default().trim();
        let at = fields.iter().position(|field| field.name == name)?;
        let given = values.get(at).unwrap_or(&fields[at].value);
        Some(given.chars().take(MAX_VALUE).collect::<String>())
    };
    split(args)
        .into_iter()
        .map(|word| {
            let mut done = String::new();
            let mut rest = word.as_str();
            while let Some((before, after)) = rest.split_once('{') {
                let Some((inside, next)) = after.split_once('}') else {
                    break;
                };
                done += before;
                done += &value(inside).unwrap_or_default();
                rest = next;
            }
            done + rest
        })
        .collect()
}

/// At spaces, except inside quotes and braces.
fn split(args: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = None::<String>;
    let (mut quoted, mut braced) = (false, false);
    for letter in args.chars() {
        match letter {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_default();
            }
            ' ' if !quoted && !braced => words.extend(word.take()),
            _ => {
                braced = letter == '{' || braced && letter != '}';
                word.get_or_insert_default().push(letter);
            }
        }
    }
    words.extend(word);
    words
}

/// Takes what is complete out of `bytes`. A letter can be cut in two.
fn decode(bytes: &mut Vec<u8>, last: bool) -> String {
    let good = match std::str::from_utf8(bytes) {
        Ok(_) => bytes.len(),
        Err(err) if err.error_len().is_none() && !last => err.valid_up_to(),
        // Old programs write in the alphabet of the console.
        Err(_) => {
            let text = from_console(bytes);
            bytes.clear();
            return text;
        }
    };
    let rest = bytes.split_off(good);
    String::from_utf8(std::mem::replace(bytes, rest)).unwrap_or_default()
}

fn from_console(bytes: &[u8]) -> String {
    let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    let mut wide = vec![0; bytes.len()];
    // SAFETY: writes at most as many letters as there are bytes.
    let size = unsafe { MultiByteToWideChar(CP_OEMCP, flags, bytes, Some(&mut wide)) };
    String::from_utf16_lossy(&wide[..size.max(0) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_stays_one_argument() {
        let args = r#"--ad {Ad} "{Yol=C:\Yeni klasör}\x" son"#;
        let names: Vec<_> = fields(args)
            .into_iter()
            .map(|f| (f.name, f.value))
            .collect();
        assert_eq!(names[0], ("Ad".into(), String::new()));
        assert_eq!(names[1], ("Yol".into(), r"C:\Yeni klasör".into()));
        let evil = r#"a" & del *"#.to_owned();
        let filled = fill(args, std::slice::from_ref(&evil));
        assert_eq!(filled, ["--ad", &evil, r"C:\Yeni klasör\x", "son"]);
    }

    #[test]
    fn half_a_letter_waits() {
        let mut bytes = "ağ".as_bytes()[..2].to_vec();
        assert_eq!(decode(&mut bytes, false), "a");
        bytes.push("ğ".as_bytes()[1]);
        assert_eq!(decode(&mut bytes, false), "ğ");
    }

    fn script(name: &str, text: &str, limit: u32) -> (tempfile::TempDir, Script) {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join(name);
        std::fs::write(&file, text).unwrap();
        let script = Script {
            file: file.display().to_string(),
            args: "{Ad}".to_owned(),
            limit,
        };
        (folder, script)
    }

    #[test]
    fn output_comes_back_and_time_runs_out() {
        let go = Arc::new(AtomicBool::new(false));
        let mut heard = String::new();
        let (_folder, echo) = script("a.cmd", "@echo selam %~1\r\n@exit /b 3\r\n", 20);
        let ending = run(&echo, &["Ece".to_owned()], &go, |text| heard += &text).unwrap();
        assert_eq!((ending, heard.trim()), (Ending::Failed, "selam Ece"));

        let (_folder, slow) = script("b.cmd", "@ping -n 30 127.0.0.1 >nul\r\n", 1);
        let start = Instant::now();
        assert_eq!(run(&slow, &[], &go, |_| {}).unwrap(), Ending::TimedOut);
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
