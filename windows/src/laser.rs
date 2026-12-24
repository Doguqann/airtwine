//! The red dot of a presentation. It lies above everything and nothing notices it.

use std::sync::{Mutex, mpsc};

use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
            CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject,
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, SelectObject,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetMessageW,
            HWND_TOPMOST, MSG, PostMessageW, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOSIZE,
            SWP_SHOWWINDOW, SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WM_APP,
            WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
            WS_EX_TRANSPARENT, WS_POPUP,
        },
    },
    core::{Result, w},
};

const SIZE_PX: i32 = 44;
/// Both arrive in the thread of the window: `WM_GO` with the place, `WM_HIDE` alone.
const WM_GO: u32 = WM_APP + 1;
const WM_HIDE: u32 = WM_APP + 2;

#[derive(Default)]
pub struct Laser(Mutex<State>);

#[derive(Default)]
struct State {
    /// Made when it is needed for the first time.
    window: Option<isize>,
    /// Where the dot is and the screen it may not leave.
    at: Option<((f32, f32), RECT)>,
}

impl Laser {
    pub fn go(&self, dx: f32, dy: f32) {
        let mut state = self.0.lock().unwrap();
        let Some(window) = state.window.or_else(start) else {
            return;
        };
        state.window = Some(window);
        let ((x, y), screen) = state.at.unwrap_or_else(|| {
            let screen = current_screen();
            let middle = (
                (screen.left + screen.right) as f32 / 2.0,
                (screen.top + screen.bottom) as f32 / 2.0,
            );
            (middle, screen)
        });
        let x = (x + dx).clamp(screen.left as f32, screen.right as f32 - 1.0);
        let y = (y + dy).clamp(screen.top as f32, screen.bottom as f32 - 1.0);
        state.at = Some(((x, y), screen));
        post(window, WM_GO, x as i32, y as i32);
    }

    pub fn hide(&self) {
        let mut state = self.0.lock().unwrap();
        // The next time it starts in the middle again.
        state.at = None;
        if let Some(window) = state.window {
            post(window, WM_HIDE, 0, 0);
        }
    }
}

fn post(window: isize, message: u32, x: i32, y: i32) {
    let window = HWND(window as *mut _);
    // SAFETY: only posts numbers. The window lives as long as the program.
    let _ = unsafe {
        PostMessageW(
            Some(window),
            message,
            WPARAM(x as usize),
            LPARAM(y as isize),
        )
    };
}

/// The one with the pointer.
fn current_screen() -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: both only fill in what they are given.
    unsafe {
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let _ = GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    if info.rcMonitor.right > info.rcMonitor.left {
        info.rcMonitor
    } else {
        RECT {
            right: 1920,
            bottom: 1080,
            ..Default::default()
        }
    }
}

fn start() -> Option<isize> {
    let (tell, made) = mpsc::channel();
    std::thread::spawn(move || {
        let window = make();
        let alive = window.is_ok();
        let _ = tell.send(window.map(|window| window.0 as isize));
        let mut message = MSG::default();
        // SAFETY: the usual loop of the thread that owns the window.
        while alive && unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
            // SAFETY: the message was just filled in.
            unsafe { DispatchMessageW(&message) };
        }
    });
    match made.recv() {
        Ok(Ok(window)) => Some(window),
        Ok(Err(err)) => {
            tracing::warn!("no pointer: {err}");
            None
        }
        Err(_) => None,
    }
}

fn make() -> Result<HWND> {
    // SAFETY: the class and its name live as long as the program, and everything that is made
    // for the picture is freed again; Windows keeps its own copy.
    unsafe {
        let program = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(handle),
            hInstance: program,
            lpszClassName: w!("AirtwineLaser"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.lpszClassName,
            w!("Airtwine"),
            WS_POPUP,
            0,
            0,
            SIZE_PX,
            SIZE_PX,
            None,
            None,
            Some(program),
            None,
        )?;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE_PX,
                biHeight: -SIZE_PX,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut pixels, None, 0)?;
        std::slice::from_raw_parts_mut(pixels.cast::<u32>(), (SIZE_PX * SIZE_PX) as usize)
            .copy_from_slice(&dot());
        let canvas = CreateCompatibleDC(None);
        let old = SelectObject(canvas, bitmap.into());
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        let size = SIZE {
            cx: SIZE_PX,
            cy: SIZE_PX,
        };
        let from = POINT::default();
        let shown = UpdateLayeredWindow(
            window,
            None,
            None,
            Some(&size),
            Some(canvas),
            Some(&from),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        SelectObject(canvas, old);
        let _ = DeleteDC(canvas);
        let _ = DeleteObject(bitmap.into());
        shown?;
        Ok(window)
    }
}

/// A bright middle with a glow, as colours that are already multiplied with their opacity.
fn dot() -> Vec<u32> {
    let middle = (SIZE_PX - 1) as f32 / 2.0;
    let pixel = |x: i32, y: i32| {
        let far = (x as f32 - middle).hypot(y as f32 - middle);
        let core = (7.5 - far).clamp(0.0, 1.0);
        let glow = (1.0 - far / middle).max(0.0).powi(2) * 0.75;
        let opacity = core.max(glow);
        let white = (3.5 - far).clamp(0.0, 1.0) * 0.8;
        let part = |colour: f32| ((colour + (1.0 - colour) * white) * opacity * 255.0) as u32;
        ((opacity * 255.0) as u32) << 24 | part(1.0) << 16 | part(0.1) << 8 | part(0.08)
    };
    (0..SIZE_PX)
        .flat_map(|y| (0..SIZE_PX).map(move |x| pixel(x, y)))
        .collect()
}

extern "system" fn handle(window: HWND, message: u32, x: WPARAM, y: LPARAM) -> LRESULT {
    match message {
        WM_GO => {
            let (x, y) = (x.0 as i32 - SIZE_PX / 2, y.0 as i32 - SIZE_PX / 2);
            let flags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            // SAFETY: the window belongs to this thread.
            let _ = unsafe { SetWindowPos(window, Some(HWND_TOPMOST), x, y, 0, 0, flags) };
        }
        WM_HIDE => {
            // SAFETY: as above.
            let _ = unsafe { ShowWindow(window, SW_HIDE) };
        }
        // SAFETY: hands on exactly what came in.
        _ => return unsafe { DefWindowProcW(window, message, x, y) },
    }
    LRESULT(0)
}
