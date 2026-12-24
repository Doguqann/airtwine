//! Turning pictures into other kinds of pictures, with what Windows brings along.

use anyhow::{Context, Result, ensure};
use windows::{
    Win32::{
        Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
            GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGR, GUID_WICPixelFormat32bppBGRA,
            IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
            WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
            WICDecodeMetadataCacheOnDemand,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, CoCreateInstance,
                StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream},
            },
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        },
        UI::Shell::SHCreateMemStream,
    },
    core::GUID,
};

use crate::system::with_com;

/// More than this would need too much memory.
const MAX_PIXELS: u64 = 60_000_000;

pub struct Pixels {
    pub width: u32,
    pub height: u32,
    /// Blue, green, red and nothing. The first row is at the top.
    pub bytes: Vec<u8>,
}

pub fn size(picture: &[u8]) -> Result<(u32, u32)> {
    with_com(|| size_of(&open(&factory()?, picture)?))
}

pub fn pixels(picture: &[u8]) -> Result<Pixels> {
    with_com(|| {
        let factory = factory()?;
        let source = open(&factory, picture)?;
        let (width, height) = size_of(&source)?;
        ensure!(
            u64::from(width) * u64::from(height) <= MAX_PIXELS,
            "the picture is too large"
        );
        let source = convert(&factory, &source, &GUID_WICPixelFormat32bppBGR)?;
        let mut bytes = vec![0; width as usize * height as usize * 4];
        // SAFETY: the buffer has room for every row.
        unsafe { source.CopyPixels(std::ptr::null(), width * 4, &mut bytes) }?;
        Ok(Pixels {
            width,
            height,
            bytes,
        })
    })
}

pub fn to_png(picture: &[u8]) -> Result<Vec<u8>> {
    with_com(|| {
        let factory = factory()?;
        let source = open(&factory, picture)?;
        encode(
            &factory,
            &source,
            &GUID_ContainerFormatPng,
            &GUID_WICPixelFormat32bppBGRA,
        )
    })
}

/// A JPEG that fits into a square. Never larger than it was.
pub fn small(picture: &[u8], most: u32) -> Result<Vec<u8>> {
    with_com(|| {
        let factory = factory()?;
        let source = open(&factory, picture)?;
        let (width, height) = size_of(&source)?;
        let scale = (f64::from(most) / f64::from(width.max(height).max(1))).min(1.0);
        let side = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);
        // SAFETY: plain calls on objects that are alive.
        let scaled = unsafe {
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(
                &source,
                side(width),
                side(height),
                WICBitmapInterpolationModeFant,
            )?;
            scaler
        };
        encode(
            &factory,
            &scaled.into(),
            &GUID_ContainerFormatJpeg,
            &GUID_WICPixelFormat24bppBGR,
        )
    })
}

fn factory() -> Result<IWICImagingFactory> {
    // SAFETY: COM is ready on this thread, see `with_com`.
    Ok(unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }?)
}

fn open(factory: &IWICImagingFactory, picture: &[u8]) -> Result<IWICBitmapSource> {
    // SAFETY: the stream makes its own copy of the bytes.
    unsafe {
        let stream = SHCreateMemStream(Some(picture)).context("no memory")?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        Ok(decoder.GetFrame(0)?.into())
    }
}

fn size_of(source: &IWICBitmapSource) -> Result<(u32, u32)> {
    let (mut width, mut height) = (0, 0);
    // SAFETY: Windows fills the two numbers.
    unsafe { source.GetSize(&mut width, &mut height) }?;
    Ok((width, height))
}

fn convert(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    format: &GUID,
) -> Result<IWICBitmapSource> {
    // SAFETY: plain calls on objects that are alive.
    unsafe {
        let converter = factory.CreateFormatConverter()?;
        converter.Initialize(
            source,
            format,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        Ok(converter.into())
    }
}

fn encode(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    container: &GUID,
    format: &GUID,
) -> Result<Vec<u8>> {
    let source = convert(factory, source, format)?;
    let (width, height) = size_of(&source)?;
    // SAFETY: plain calls on objects that are alive. The memory belongs to the stream.
    unsafe {
        let stream = CreateStreamOnHGlobal(Default::default(), true)?;
        let encoder = factory.CreateEncoder(container, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.context("no frame")?;
        frame.Initialize(None)?;
        frame.SetSize(width, height)?;
        let mut wanted = *format;
        frame.SetPixelFormat(&mut wanted)?;
        frame.WriteSource(&source, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut length = 0;
        stream.Seek(
            0,
            windows::Win32::System::Com::STREAM_SEEK_END,
            Some(&mut length),
        )?;
        let memory = GetHGlobalFromStream(&stream)?;
        let start = GlobalLock(memory).cast::<u8>();
        ensure!(!start.is_null(), "no memory");
        let length = (length as usize).min(GlobalSize(memory));
        let bytes = std::slice::from_raw_parts(start, length).to_vec();
        let _ = GlobalUnlock(memory);
        Ok(bytes)
    }
}
