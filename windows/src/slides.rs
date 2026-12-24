//! Where a PowerPoint presentation is, with the notes of the speaker.

use airtwine_core::Slides;
use anyhow::{Context, Result};
use windows::{
    Win32::System::{
        Com::{CLSIDFromProgID, DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPPARAMS, IDispatch},
        Ole::GetActiveObject,
        Variant::VARIANT,
    },
    core::{BSTR, GUID, HSTRING, Interface, PCWSTR, w},
};

/// A few pages, more than fits on any slide.
const MAX_NOTES: usize = 20_000;

/// Needs COM on this thread. Quick when PowerPoint does not run.
pub fn now() -> Slides {
    look().unwrap_or_default()
}

fn look() -> Result<Slides> {
    let mut found = None;
    // SAFETY: both fill in what they are given.
    unsafe {
        let class = CLSIDFromProgID(w!("PowerPoint.Application"))?;
        GetActiveObject(&class, None, &mut found)?;
    }
    let app: IDispatch = found.context("not running")?.cast()?;
    let shows = object(&app, "SlideShowWindows")?;
    if number(&shows, "Count")? == 0 {
        return Ok(Slides::default());
    }
    let show = object_at(&shows, "Item", 1)?;
    let view = object(&show, "View")?;
    let all = object(&object(&show, "Presentation")?, "Slides")?;
    let count = number(&all, "Count")?;
    // Behind the last one there is a black page that is no slide.
    let slide = object(&view, "Slide");
    let at = slide
        .as_ref()
        .map_or(Ok(count), |slide| number(slide, "SlideIndex"))?;
    Ok(Slides {
        on: true,
        number: at.max(0) as u32,
        count: count.max(0) as u32,
        notes: slide.and_then(|slide| notes(&slide)).unwrap_or_default(),
    })
}

fn notes(slide: &IDispatch) -> Result<String> {
    let page = object(slide, "NotesPage")?;
    let places = object(&object(&page, "Shapes")?, "Placeholders")?;
    // The first one is the picture of the slide.
    let text = object(
        &object(&object_at(&places, "Item", 2)?, "TextFrame")?,
        "TextRange",
    )?;
    let text = BSTR::try_from(&get(&text, "Text", &mut [])?)?.to_string();
    // PowerPoint ends paragraphs like an old Macintosh.
    let text = text.replace(['\r', '\u{b}'], "\n");
    Ok(text.trim().chars().take(MAX_NOTES).collect())
}

fn object(of: &IDispatch, name: &str) -> Result<IDispatch> {
    Ok(IDispatch::try_from(&get(of, name, &mut [])?)?)
}

fn object_at(of: &IDispatch, name: &str, at: i32) -> Result<IDispatch> {
    Ok(IDispatch::try_from(&get(of, name, &mut [at.into()])?)?)
}

fn number(of: &IDispatch, name: &str) -> Result<i32> {
    Ok(i32::try_from(&get(of, name, &mut [])?)?)
}

fn get(of: &IDispatch, name: &str, args: &mut [VARIANT]) -> Result<VARIANT> {
    let name = HSTRING::from(name);
    let mut id = 0;
    let mut value = VARIANT::default();
    let params = DISPPARAMS {
        rgvarg: args.as_mut_ptr(),
        cArgs: args.len() as u32,
        ..Default::default()
    };
    // SAFETY: every pointer lives until the calls are over.
    unsafe {
        of.GetIDsOfNames(&GUID::zeroed(), &PCWSTR(name.as_ptr()), 1, 0, &mut id)?;
        let how = DISPATCH_PROPERTYGET | DISPATCH_METHOD;
        of.Invoke(
            id,
            &GUID::zeroed(),
            0,
            how,
            &params,
            Some(&mut value),
            None,
            None,
        )?;
    }
    Ok(value)
}
