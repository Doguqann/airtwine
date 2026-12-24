//! How the computer is doing. Nothing is measured unless a phone looks.

use std::{
    collections::HashMap,
    ffi::c_void,
    mem::size_of,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use airtwine_core::{Content, DeviceId, Disk, Health, Process};
use tauri::async_runtime;
use windows::{
    Win32::{
        Foundation::{CloseHandle, FILETIME},
        NetworkManagement::{
            IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2},
            Ndis::IfOperStatusUp,
        },
        Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            ProcessStatus::{
                K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
            },
            SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::{
                GetProcessTimes, GetSystemTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
    },
    core::HSTRING,
};

use crate::app::App;

const EVERY: Duration = Duration::from_secs(2);
/// A phone says every few seconds that it still looks. After this it does not any more.
const PATIENCE: Duration = Duration::from_secs(12);
/// The first look needs something to compare with.
const FIRST: Duration = Duration::from_millis(400);
const DRIVE_FIXED: u32 = 3;
const PROCESSES: usize = 8;

#[derive(Default)]
pub struct Watchers(Mutex<Watching>);

#[derive(Default)]
struct Watching {
    since: HashMap<DeviceId, Instant>,
    /// Somebody measures already, or still.
    measured: bool,
}

impl App {
    pub fn on_watch(self: &Arc<Self>, id: DeviceId, on: bool) {
        let mut watchers = self.watchers.0.lock().unwrap();
        if !on {
            watchers.since.remove(&id);
            return;
        }
        let first = !std::mem::replace(&mut watchers.measured, true);
        watchers.since.insert(id, Instant::now());
        drop(watchers);
        if first {
            let app = self.clone();
            thread::spawn(move || app.tell_health());
        }
    }

    fn tell_health(&self) {
        let mut before = Sample::take();
        thread::sleep(FIRST);
        loop {
            let now = Sample::take();
            let health = now.since(&before);
            before = now;
            let mut watchers = self.watchers.0.lock().unwrap();
            watchers.since.retain(|_, at| at.elapsed() < PATIENCE);
            let looking: Vec<_> = watchers.since.keys().copied().collect();
            // Still locked, so that whoever comes now starts anew.
            if looking.is_empty() {
                watchers.measured = false;
                return;
            }
            drop(watchers);
            if let Some(node) = self.node() {
                for id in looking {
                    let content = Content::Health(health.clone());
                    // Offline ones leave by themselves.
                    let _ = async_runtime::block_on(node.send(id, content));
                }
            }
            thread::sleep(EVERY);
        }
    }
}

/// What Windows has counted up to one moment.
struct Sample {
    at: Instant,
    idle: u64,
    total: u64,
    received: u64,
    sent: u64,
    /// By process number: name, time on the processor, memory.
    processes: HashMap<u32, (String, u64, u64)>,
}

impl Sample {
    fn take() -> Self {
        let (idle, total) = processor_times();
        let (received, sent) = traffic();
        Self {
            at: Instant::now(),
            idle,
            total,
            received,
            sent,
            processes: processes(),
        }
    }

    fn since(&self, before: &Self) -> Health {
        let total = self.total.saturating_sub(before.total).max(1);
        let idle = self.idle.saturating_sub(before.idle).min(total);
        let percent = |time: u64| (time * 100).div_ceil(total).min(100) as u32;
        let seconds = self.at.duration_since(before.at).as_secs_f64().max(0.001);
        let rate = |now: u64, then: u64| (now.saturating_sub(then) as f64 / seconds) as u64;
        let mut programs: HashMap<&str, (u64, u64)> = HashMap::new();
        for (id, (name, time, memory)) in &self.processes {
            // The number of an ended process may belong to another one by now.
            let old = before.processes.get(id).filter(|old| old.0 == *name);
            let program = programs.entry(name).or_default();
            program.0 += old.map_or(0, |old| time.saturating_sub(old.1));
            program.1 += memory;
        }
        let mut processes: Vec<_> = programs
            .into_iter()
            .map(|(name, (time, memory))| Process {
                name: name.strip_suffix(".exe").unwrap_or(name).to_owned(),
                processor: (time * 100 / total).min(100) as u32,
                memory,
            })
            .collect();
        processes.sort_by_key(|one| std::cmp::Reverse((one.processor, one.memory)));
        processes.truncate(PROCESSES);
        let (memory_used, memory) = memory();
        Health {
            processor: percent(total - idle),
            memory_used,
            memory,
            received: rate(self.received, before.received),
            sent: rate(self.sent, before.sent),
            disks: disks(),
            processes,
            // SAFETY: a plain question.
            running_for: unsafe { GetTickCount64() } / 1000,
        }
    }
}

fn ticks(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

/// Idle, and all of it.
fn processor_times() -> (u64, u64) {
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    // SAFETY: all three outlive the call.
    let done = unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) };
    match done {
        // The time of the kernel includes being idle.
        Ok(()) => (ticks(idle), ticks(kernel) + ticks(user)),
        Err(_) => (0, 0),
    }
}

fn memory() -> (u64, u64) {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the size is set.
    match unsafe { GlobalMemoryStatusEx(&mut status) } {
        Ok(()) => (
            status.ullTotalPhys - status.ullAvailPhys,
            status.ullTotalPhys,
        ),
        Err(_) => (0, 0),
    }
}

fn disks() -> Vec<Disk> {
    // SAFETY: a plain question.
    let drives = unsafe { GetLogicalDrives() };
    let letters = (0..26).filter(|bit| drives & 1 << bit != 0);
    letters
        .filter_map(|bit| {
            let name = format!("{}:", char::from(b'A' + bit));
            let root = HSTRING::from(format!(r"{name}\"));
            let (mut free, mut size) = (0, 0);
            // SAFETY: the text and both numbers outlive the calls. Only built-in disks are asked,
            // because others may have to wake up first.
            unsafe {
                if GetDriveTypeW(&root) != DRIVE_FIXED {
                    return None;
                }
                GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut size), None).ok()?;
            }
            Some(Disk { name, free, size })
        })
        .collect()
}

/// Bytes since Windows started, of what is a real piece of hardware.
fn traffic() -> (u64, u64) {
    /// The first bit of `InterfaceAndOperStatusFlags`.
    const HARDWARE: u8 = 1;
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: Windows allocates the table, and it is freed after the last look at it.
    unsafe {
        if GetIfTable2(&mut table).is_err() || table.is_null() {
            return (0, 0);
        }
        let count = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), count);
        let real = rows.iter().filter(|row| {
            row.OperStatus == IfOperStatusUp
                && row.InterfaceAndOperStatusFlags._bitfield & HARDWARE != 0
        });
        let sum = real.fold((0, 0), |sum, row| {
            (sum.0 + row.InOctets, sum.1 + row.OutOctets)
        });
        FreeMibTable(table as *const c_void);
        sum
    }
}

fn processes() -> HashMap<u32, (String, u64, u64)> {
    let mut all = HashMap::new();
    // SAFETY: the size is set, and the snapshot is closed at the end.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return all;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            // 0 stands for doing nothing. Some belong to Windows and do not tell anything.
            if entry.th32ProcessID != 0
                && let Some((time, memory)) = usage(entry.th32ProcessID)
            {
                let end = entry.szExeFile.iter().position(|c| *c == 0);
                let name = &entry.szExeFile[..end.unwrap_or(entry.szExeFile.len())];
                all.insert(
                    entry.th32ProcessID,
                    (String::from_utf16_lossy(name), time, memory),
                );
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    all
}

/// Time on the processor and memory of its own.
fn usage(id: u32) -> Option<(u64, u64)> {
    let mut times = [FILETIME::default(); 4];
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: everything outlives the calls, and the longer struct starts like the shorter one.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let [made, ended, kernel, user] = &mut times;
        let done = GetProcessTimes(process, made, ended, kernel, user);
        let counters: *mut PROCESS_MEMORY_COUNTERS = (&raw mut memory).cast();
        let _ = K32GetProcessMemoryInfo(process, counters, size);
        let _ = CloseHandle(process);
        done.ok()?;
    }
    Some((
        ticks(times[2]) + ticks(times[3]),
        memory.PrivateUsage as u64,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_this_very_program_working() {
        let before = Sample::take();
        let until = Instant::now() + Duration::from_millis(400);
        let mut n = 0_u64;
        while Instant::now() < until {
            n = std::hint::black_box(n.wrapping_mul(31) + 7);
        }
        let now = Sample::take();
        let me = &now.processes[&std::process::id()];
        assert!(me.1 > before.processes[&std::process::id()].1);
        assert!(me.2 > 100_000);
        let health = now.since(&before);
        assert!(health.processor > 0 && health.processor <= 100);
        assert!(health.memory_used > 0 && health.memory_used < health.memory);
        assert!(
            health
                .disks
                .iter()
                .any(|d| d.name == "C:" && d.free < d.size && d.free > 0)
        );
        assert!(!health.processes.is_empty() && health.running_for > 0);
    }
}
