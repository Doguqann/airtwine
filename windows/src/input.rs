//! Turns what the phone sends into mouse and keyboard.

use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
};

use airtwine_core::{DeviceId, InputAction, MouseButton, Move, Typed};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC_EX,
    MOUSE_EVENT_FLAGS, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
    VK_BACK, VK_RETURN, VK_TAB,
};

use crate::laser::Laser;

const NOTCH: f32 = 120.0;

/// One phone. The parts of a pixel that are left over wait for the next move.
#[derive(Default)]
struct Hand {
    rest: (f32, f32),
    scroll_rest: (f32, f32),
    keys: HashSet<u16>,
    buttons: HashSet<i32>,
    points: bool,
}

#[derive(Default)]
pub struct Hands {
    all: Mutex<HashMap<DeviceId, Hand>>,
    laser: Laser,
}

impl Hands {
    /// Quick enough for the network thread: Windows only puts it into a queue.
    pub fn act(&self, id: DeviceId, action: InputAction) {
        let mut all = self.all.lock().unwrap();
        let hand = all.entry(id).or_default();
        match action {
            InputAction::Move(by) => {
                let (x, y) = whole(&mut hand.rest, by, 1.0);
                if (x, y) != (0, 0) {
                    send(&[mouse(MOUSEEVENTF_MOVE, x, y, 0)]);
                }
            }
            InputAction::Scroll(by) => {
                let (x, y) = whole(&mut hand.scroll_rest, by, NOTCH);
                if y != 0 {
                    // For Windows a turn away from the person is the positive one.
                    send(&[mouse(MOUSEEVENTF_WHEEL, 0, 0, -y)]);
                }
                if x != 0 {
                    send(&[mouse(MOUSEEVENTF_HWHEEL, 0, 0, x)]);
                }
            }
            InputAction::Button(press) => {
                let changed = if press.down {
                    hand.buttons.insert(press.button)
                } else {
                    hand.buttons.remove(&press.button)
                };
                if changed {
                    send(&button(press.button(), press.down));
                }
            }
            InputAction::Key(key) => {
                let code = key.code as u16;
                // Down again and again is what a key that is held does.
                if key.down {
                    hand.keys.insert(code);
                } else if !hand.keys.remove(&code) {
                    return;
                }
                send(&[named_key(code, key.down)]);
            }
            InputAction::Text(typed) => send(&letters(&typed)),
            InputAction::Point(by) => {
                hand.points = true;
                self.laser.go(by.x, by.y);
            }
            InputAction::PointEnd(_) => {
                hand.points = false;
                self.laser.hide();
            }
        }
    }

    /// Nothing may stay pressed when the phone is gone.
    pub fn let_go(&self, id: DeviceId) {
        let Some(hand) = self.all.lock().unwrap().remove(&id) else {
            return;
        };
        let keys = hand.keys.into_iter().map(|code| named_key(code, false));
        let buttons = hand.buttons.into_iter();
        let buttons = buttons.flat_map(|which| {
            let which = MouseButton::try_from(which).unwrap_or(MouseButton::Unknown);
            button(which, false)
        });
        send(&keys.chain(buttons).collect::<Vec<_>>());
        if hand.points {
            self.laser.hide();
        }
    }
}

/// All of them down, then up again the other way round.
pub fn chord(keys: &[u16]) {
    let down = keys.iter().map(|code| named_key(*code, true));
    let up = keys.iter().rev().map(|code| named_key(*code, false));
    send(&down.chain(up).collect::<Vec<_>>());
}

pub fn write(text: &str) {
    let typed = Typed {
        erase: 0,
        text: text.to_owned(),
    };
    send(&letters(&typed));
}

fn whole(rest: &mut (f32, f32), by: Move, unit: f32) -> (i32, i32) {
    let sum = (rest.0 + by.x * unit, rest.1 + by.y * unit);
    let whole = (sum.0.trunc(), sum.1.trunc());
    *rest = (sum.0 - whole.0, sum.1 - whole.1);
    (whole.0 as i32, whole.1 as i32)
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) -> INPUT {
    let mi = MOUSEINPUT {
        dx,
        dy,
        mouseData: data as u32,
        dwFlags: flags,
        ..Default::default()
    };
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi },
    }
}

fn button(which: MouseButton, down: bool) -> Vec<INPUT> {
    let (press, release) = match which {
        MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        MouseButton::Unknown => return Vec::new(),
    };
    vec![mouse(if down { press } else { release }, 0, 0, 0)]
}

fn key(code: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let ki = KEYBDINPUT {
        wVk: VIRTUAL_KEY(code),
        wScan: scan,
        dwFlags: flags,
        ..Default::default()
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki },
    }
}

/// With the number of the place on the keyboard too, because games look only at that.
fn named_key(code: u16, down: bool) -> INPUT {
    // SAFETY: looks something up.
    let scan = unsafe { MapVirtualKeyW(code.into(), MAPVK_VK_TO_VSC_EX) };
    let mut flags = KEYBD_EVENT_FLAGS::default();
    if scan >> 8 == 0xe0 || is_extended(code) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    key(code, (scan & 0xff) as u16, flags)
}

/// Arrows and their neighbours have twins on the number pad.
fn is_extended(code: u16) -> bool {
    // Page up to down arrow, insert, delete, the Windows keys and the menu key.
    matches!(code, 0x21..=0x28 | 0x2d | 0x2e | 0x5b..=0x5d)
}

fn letters(typed: &Typed) -> Vec<INPUT> {
    let tap = |code: VIRTUAL_KEY| [named_key(code.0, true), named_key(code.0, false)];
    let mut all: Vec<_> = (0..typed.erase).flat_map(|_| tap(VK_BACK)).collect();
    for letter in typed.text.replace("\r\n", "\n").encode_utf16() {
        match letter {
            // Programs wait for the key, not for the sign.
            0x0a => all.extend(tap(VK_RETURN)),
            0x09 => all.extend(tap(VK_TAB)),
            _ => {
                all.push(key(0, letter, KEYEVENTF_UNICODE));
                all.push(key(0, letter, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
        }
    }
    all
}

fn send(inputs: &[INPUT]) {
    if inputs.is_empty() {
        return;
    }
    // SAFETY: the size is the one of the elements.
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        // Such as when a program that runs as administrator is in front.
        tracing::debug!("Windows took {sent} of {} inputs", inputs.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_moves_add_up() {
        let mut rest = (0.0, 0.0);
        let by = Move { x: 0.4, y: -0.4 };
        let steps: Vec<_> = (0..5).map(|_| whole(&mut rest, by, 1.0)).collect();
        assert_eq!(steps.iter().map(|s| s.0).sum::<i32>(), 2);
        assert_eq!(steps.iter().map(|s| s.1).sum::<i32>(), -2);
    }

    #[test]
    fn types_every_letter() {
        let typed = Typed {
            erase: 2,
            text: "ğ😀\n".to_owned(),
        };
        // Two times back, one letter, two halves of the face, Enter; each down and up.
        assert_eq!(letters(&typed).len(), 2 * (2 + 1 + 2 + 1));
    }
}
