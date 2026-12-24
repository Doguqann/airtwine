//! Reading and writing the clipboard of Windows.

use std::{thread, time::Duration};

use anyhow::{Result, ensure};
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL},
        System::{
            DataExchange::{
                CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable,
                OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
            },
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{CF_DIB, CF_UNICODETEXT},
        },
    },
    core::{PCWSTR, w},
};

use crate::pictures;

/// Marks what came from another device, so that it is not sent back.
const ARRIVED: PCWSTR = w!("Airtwine Arrived");
const PNG: PCWSTR = w!("PNG");

pub enum Copied {
    Text(String),
    /// A PNG.
    Picture(Vec<u8>),
    /// A password manager marked it as not to be passed on.
    Private,
    /// It came from another device a moment ago.
    Arrived,
    Nothing,
}

struct Open;

impl Open {
    fn new() -> Result<Self> {
        // Another program may hold it for a moment.
        for _ in 0..20 {
            // SAFETY: closed again when the returned value is dropped.
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Self);
            }
            thread::sleep(Duration::from_millis(25));
        }
        anyhow::bail!("another program holds the clipboard")
    }

    fn bytes(&self, format: u32) -> Option<Vec<u8>> {
        // SAFETY: the clipboard is open, so the memory stays valid until it is closed.
        unsafe {
            let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
            let start = GlobalLock(memory).cast::<u8>();
            if start.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(start, GlobalSize(memory)).to_vec();
            let _ = GlobalUnlock(memory);
            Some(bytes)
        }
    }

    fn set(&self, format: u32, bytes: &[u8]) -> Result<()> {
        // SAFETY: the block has room for every byte. Windows owns it after `SetClipboardData`.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
            let start = GlobalLock(memory).cast::<u8>();
            ensure!(!start.is_null(), "no memory for the clipboard");
            start.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            let _ = GlobalUnlock(memory);
            if let Err(err) = SetClipboardData(format, Some(HANDLE(memory.0))) {
                let _ = GlobalFree(Some(memory));
                return Err(err.into());
            }
        }
        Ok(())
    }

    fn start_over(&self, arrived: bool) -> Result<()> {
        // SAFETY: the clipboard is open.
        unsafe { EmptyClipboard() }?;
        if arrived {
            self.set(named(ARRIVED), &[1])?;
        }
        Ok(())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this value exists only while the clipboard is open.
        let _ = unsafe { CloseClipboard() };
    }
}

fn named(name: PCWSTR) -> u32 {
    // SAFETY: registering a known name only returns its number.
    unsafe { RegisterClipboardFormatW(name) }
}

fn has(format: u32) -> bool {
    // SAFETY: only asks.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

pub fn read() -> Result<Copied> {
    let clipboard = Open::new()?;
    if is_private(&clipboard) {
        return Ok(Copied::Private);
    }
    if has(named(ARRIVED)) {
        return Ok(Copied::Arrived);
    }
    // Tables bring a picture of themselves along. The text is what people want then.
    if let Some(bytes) = clipboard.bytes(CF_UNICODETEXT.0.into()) {
        let letters = bytes.as_chunks::<2>().0.iter();
        let letters = letters.map(|b| u16::from_le_bytes(*b));
        let letters: Vec<u16> = letters.take_while(|letter| *letter != 0).collect();
        let text = String::from_utf16_lossy(&letters).replace("\r\n", "\n");
        return Ok(if text.is_empty() {
            Copied::Nothing
        } else {
            Copied::Text(text)
        });
    }
    let png = clipboard.bytes(named(PNG));
    let dib = match png {
        Some(png) if png.starts_with(b"\x89PNG") => return Ok(Copied::Picture(png)),
        _ => clipboard.bytes(CF_DIB.0.into()),
    };
    // Other programs may have it while it is being converted.
    drop(clipboard);
    match dib.as_deref().and_then(as_bmp) {
        Some(bmp) => Ok(Copied::Picture(pictures::to_png(&bmp)?)),
        None => Ok(Copied::Nothing),
    }
}

/// Puts the missing file header in front of a picture from the clipboard.
fn as_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let number = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let header = number(0)?;
    let depth = u32::from(u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?));
    let masks = match (header, number(16)?) {
        (40, 3) => 12,
        (40, 6) => 16,
        _ => 0,
    };
    let colors = match (number(32)?, depth) {
        (0, 1..=8) => 1 << depth,
        (used, _) => used.min(256),
    };
    let start = 14 + header.checked_add(masks + colors * 4)?;
    let mut bmp = Vec::with_capacity(dib.len() + 14);
    bmp.extend(b"BM");
    bmp.extend((dib.len() as u32 + 14).to_le_bytes());
    bmp.extend([0; 4]);
    bmp.extend(start.to_le_bytes());
    bmp.extend(dib);
    Some(bmp)
}

/// The marks that the clipboard history of Windows respects too.
fn is_private(clipboard: &Open) -> bool {
    if has(named(w!("ExcludeClipboardContentFromMonitorProcessing")))
        || has(named(w!("Clipboard Viewer Ignore")))
    {
        return true;
    }
    [
        w!("CanIncludeInClipboardHistory"),
        w!("CanUploadToCloudClipboard"),
    ]
    .into_iter()
    .any(|name| {
        let value = clipboard.bytes(named(name));
        value.is_some_and(|value| value.starts_with(&[0; 4]))
    })
}

/// `arrived`: it came from another device and must not be sent back.
pub fn write_text(text: &str, arrived: bool) -> Result<()> {
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let clipboard = Open::new()?;
    clipboard.start_over(arrived)?;
    clipboard.set(CF_UNICODETEXT.0.into(), &bytes)
}

pub fn write_picture(picture: &[u8], arrived: bool) -> Result<()> {
    let pixels = pictures::pixels(picture)?;
    let png = if picture.starts_with(b"\x89PNG") {
        picture.to_vec()
    } else {
        pictures::to_png(picture)?
    };
    let (width, height) = (pixels.width as usize, pixels.height as usize);
    let mut dib = Vec::with_capacity(40 + pixels.bytes.len());
    for number in [40, pixels.width, pixels.height, 1 | 32 << 16, 0] {
        dib.extend(number.to_le_bytes());
    }
    dib.extend(((width * height * 4) as u32).to_le_bytes());
    dib.extend([0; 16]);
    // The last row comes first in this format.
    for row in pixels.bytes.chunks_exact(width * 4).rev() {
        dib.extend(row);
    }
    let clipboard = Open::new()?;
    clipboard.start_over(arrived)?;
    clipboard.set(named(PNG), &png)?;
    clipboard.set(CF_DIB.0.into(), &dib)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two by two: red, green, blue, white. Never touches the real clipboard.
    #[test]
    fn a_picture_survives_the_way_through() {
        let mut dib = Vec::new();
        for number in [40u32, 2, 2, 1 | 32 << 16, 0, 16, 0, 0, 0, 0] {
            dib.extend(number.to_le_bytes());
        }
        let (red, green) = ([0, 0, 255, 0], [0, 255, 0, 0]);
        let (blue, white) = ([255, 0, 0, 0], [255, 255, 255, 0]);
        dib.extend([blue, white, red, green].concat());
        let png = pictures::to_png(&as_bmp(&dib).unwrap()).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        let back = pictures::pixels(&png).unwrap();
        assert_eq!((back.width, back.height), (2, 2));
        let colors: Vec<_> = back.bytes.chunks(4).map(|c| &c[..3]).collect();
        assert_eq!(colors, [&red[..3], &green[..3], &blue[..3], &white[..3]]);
        let small = pictures::small(&png, 1).unwrap();
        assert!(small.starts_with(&[0xff, 0xd8]));
        assert_eq!(pictures::size(&small).unwrap(), (1, 1));
        assert!(pictures::to_png(b"not a picture").is_err());
    }

    #[test]
    fn half_a_picture_is_none() {
        assert!(as_bmp(&[40, 0, 0, 0, 1]).is_none());
    }
}
