//! Reads the words on a scanned page with what Windows has for that, and writes them down again as
//! real text. Nothing leaves the computer.

use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path, sync::Arc};

use airtwine_core::pdf_pictures;
use windows::{
    Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::{Buffer, DataReader, DataWriter, InMemoryRandomAccessStream},
};

use crate::{
    app::{Answer, App, Shared},
    items::Content,
    system,
    text::TEXT,
};

const FONT: &[u8] = include_bytes!("../font/figtree.ttf");
/// Fewer words than this on a page are labels in a drawing rather than something to read.
const FEW: usize = 12;
/// How much of what is on a page may be something else than words. A stamp or a line is fine, but
/// a drawing would be lost.
const OTHER: f32 = 0.35;

struct Word {
    text: String,
    x: f32,
    width: f32,
    /// Where its letters end below.
    top: f32,
    bottom: f32,
}

struct Page {
    width: f32,
    height: f32,
    lines: Vec<Vec<Word>>,
    /// The part of the ink that is not in a word.
    other: f32,
}

/// Makes a second file next to a scanned one, and opens it.
#[tauri::command]
pub async fn type_out(app: Shared<'_>, item: String) -> Answer {
    let app: Arc<App> = app.inner().clone();
    let content = app
        .items
        .lock()
        .unwrap()
        .get(&item)
        .map(|item| item.content.clone());
    let Some(Content::File {
        path: Some(path), ..
    }) = content
    else {
        return Err("file-gone");
    };
    let work = move || {
        let target = type_file(&path)?;
        system::open(target.as_ref());
        Ok("typed")
    };
    tauri::async_runtime::spawn_blocking(work)
        .await
        .unwrap_or(Err("failed"))
}

fn type_file(path: &Path) -> Result<std::path::PathBuf, &'static str> {
    let pictures = pdf_pictures(&fs::read(path).map_err(|_| "file-gone")?);
    if pictures.is_empty() {
        return Err("not-scanned");
    }
    let pages: Vec<Page> = pictures
        .iter()
        .map(|picture| read(picture))
        .collect::<windows::core::Result<_>>()
        .map_err(|err| {
            tracing::warn!("cannot read a page: {err}");
            "failed"
        })?;
    let words: usize = pages
        .iter()
        .flat_map(|page| &page.lines)
        .map(Vec::len)
        .sum();
    if words < FEW * pages.len() {
        return Err("few-words");
    }
    if pages.iter().any(|page| page.other > OTHER) {
        return Err("more-than-words");
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let target = (1..)
        .map(|count| match count {
            1 => path.with_file_name(format!("{name} ({}).pdf", TEXT.typed)),
            _ => path.with_file_name(format!("{name} ({} {count}).pdf", TEXT.typed)),
        })
        .find(|target| !target.exists())
        .ok_or("failed")?;
    let font = Font::new(FONT).ok_or("failed")?;
    fs::write(&target, write(&pages, &font)).map_err(|_| "failed")?;
    Ok(target)
}

fn read(jpeg: &[u8]) -> windows::core::Result<Page> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(jpeg)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let picture = BitmapDecoder::CreateAsync(&stream)?
        .join()?
        .GetSoftwareBitmapAsync()?
        .join()?;
    let found = OcrEngine::TryCreateFromUserProfileLanguages()?
        .RecognizeAsync(&picture)?
        .join()?;
    let mut lines = Vec::new();
    for line in found.Lines()? {
        let mut words = Vec::new();
        for word in line.Words()? {
            let place = word.BoundingRect()?;
            words.push(Word {
                text: word.Text()?.to_string(),
                x: place.X,
                width: place.Width,
                top: place.Y,
                bottom: place.Y + place.Height,
            });
        }
        if !words.is_empty() {
            lines.push(words);
        }
    }
    let other = other_ink(&picture, &lines)?;
    let (width, height) = (picture.PixelWidth()? as f32, picture.PixelHeight()? as f32);
    Ok(Page {
        width,
        height,
        lines,
        other,
    })
}

fn other_ink(picture: &SoftwareBitmap, lines: &[Vec<Word>]) -> windows::core::Result<f32> {
    let grey = SoftwareBitmap::ConvertWithAlpha(
        picture,
        BitmapPixelFormat::Gray8,
        BitmapAlphaMode::Ignore,
    )?;
    let (width, height) = (grey.PixelWidth()? as usize, grey.PixelHeight()? as usize);
    let buffer = Buffer::Create((width * height) as u32)?;
    grey.CopyToBuffer(&buffer)?;
    let mut pixels = vec![0; buffer.Length()? as usize];
    DataReader::FromBuffer(&buffer)?.ReadBytes(&mut pixels)?;
    let count = |pixels: &[u8]| pixels.iter().filter(|light| **light < 128).count();
    let all = count(&pixels);
    for word in lines.iter().flatten() {
        let (from, to) = (
            (word.x - 2.0).max(0.0) as usize,
            (word.x + word.width + 2.0) as usize,
        );
        for y in (word.top - 2.0).max(0.0) as usize..((word.bottom + 2.0) as usize).min(height) {
            if from < to.min(width) {
                pixels[y * width + from..y * width + to.min(width)].fill(255);
            }
        }
    }
    let other = count(&pixels) as f32 / all.max(1) as f32;
    tracing::debug!("{:.0}% of a page is no text", other * 100.0);
    #[cfg(test)]
    println!("other {other:.2}");
    Ok(other)
}

/// What a PDF needs to know about a TrueType font.
struct Font<'a> {
    file: &'a [u8],
    units: f32,
    ascent: i16,
    descent: i16,
    widths: usize,
    long_widths: u16,
    map: usize,
}

impl<'a> Font<'a> {
    fn new(file: &'a [u8]) -> Option<Self> {
        let table = |name: &[u8; 4]| {
            (0..usize::from(u16_at(file, 4)?))
                .map(|at| 12 + at * 16)
                .find_map(|at| {
                    (file.get(at..at + 4)? == name)
                        .then(|| u32_at(file, at + 8))
                        .flatten()
                })
        };
        let (head, hhea, cmap) = (table(b"head")?, table(b"hhea")?, table(b"cmap")?);
        let map = (0..usize::from(u16_at(file, cmap + 2)?)).find_map(|at| {
            let map = cmap + u32_at(file, cmap + 4 + at * 8 + 4)?;
            (u16_at(file, map)? == 4).then_some(map)
        })?;
        Some(Self {
            file,
            units: f32::from(u16_at(file, head + 18)?),
            ascent: u16_at(file, hhea + 4)? as i16,
            descent: u16_at(file, hhea + 6)? as i16,
            widths: table(b"hmtx")?,
            long_widths: u16_at(file, hhea + 34)?,
            map,
        })
    }

    fn glyph(&self, letter: char) -> Option<u16> {
        let code = u16::try_from(u32::from(letter)).ok()?;
        let at = |place| u16_at(self.file, place);
        let twice = usize::from(at(self.map + 6)?);
        let ends = self.map + 14;
        let segment = (0..twice / 2)
            .map(|segment| segment * 2)
            .find(|part| at(ends + part).is_some_and(|end| end >= code))?;
        let starts = ends + twice + 2;
        let start = at(starts + segment)?;
        if start > code {
            return None;
        }
        let delta = at(starts + twice + segment)?;
        let offset_at = starts + 2 * twice + segment;
        let glyph = match usize::from(at(offset_at)?) {
            0 => code.wrapping_add(delta),
            offset => match at(offset_at + offset + 2 * usize::from(code - start))? {
                0 => 0,
                glyph => glyph.wrapping_add(delta),
            },
        };
        (glyph != 0).then_some(glyph)
    }

    /// In thousandths of the size of the letters.
    fn width(&self, glyph: u16) -> f32 {
        let place = self.widths + 4 * usize::from(glyph.min(self.long_widths.saturating_sub(1)));
        f32::from(u16_at(self.file, place).unwrap_or(0)) * 1000.0 / self.units
    }

    fn glyphs(&self, text: &str) -> Vec<(u16, char)> {
        text.chars()
            .filter_map(|letter| Some((self.glyph(letter).or_else(|| self.glyph('?'))?, letter)))
            .collect()
    }

    fn length(&self, text: &str) -> f32 {
        self.glyphs(text)
            .iter()
            .map(|(glyph, _)| self.width(*glyph))
            .sum::<f32>()
            / 1000.0
    }
}

fn u16_at(file: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(file.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(file: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(file.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// Letters that reach below the line they stand on.
fn hangs(text: &str) -> bool {
    text.contains(|letter| "gjpqyğçşQ,;()[]{}|/_".contains(letter))
}

fn middle(mut values: Vec<f32>) -> Option<f32> {
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied()
}

fn write(pages: &[Page], font: &Font) -> Vec<u8> {
    let mut pdf = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut places = BTreeMap::new();
    let mut object = |number: usize, head: &str, stream: Option<&[u8]>| {
        places.insert(number, pdf.len());
        pdf.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        if let Some(stream) = stream {
            pdf.extend_from_slice(
                format!("<< {head} /Length {} >>\nstream\n", stream.len()).as_bytes(),
            );
            pdf.extend_from_slice(stream);
            pdf.extend_from_slice(b"\nendstream");
        } else {
            pdf.extend_from_slice(format!("<< {head} >>").as_bytes());
        }
        pdf.extend_from_slice(b"\nendobj\n");
    };
    let mut used = BTreeMap::new();
    let mut kids = String::new();
    for (index, page) in pages.iter().enumerate() {
        let scale = (595.0 / page.width.min(page.height)).min(842.0 / page.width.max(page.height));
        let mut drawing = String::from("BT\n");
        // The size that makes a line as long as it is on the paper.
        let sizes: Vec<f32> = page
            .lines
            .iter()
            .map(|line| {
                let long: f32 = line.iter().map(|word| word.width).sum();
                long / line
                    .iter()
                    .map(|word| font.length(&word.text))
                    .sum::<f32>()
                    .max(0.1)
            })
            .collect();
        let usual = middle(sizes.clone()).unwrap_or(1.0);
        for (line, size) in page.lines.iter().zip(sizes) {
            // Lines of the same text must not differ by a hair.
            let size = if (size / usual - 1.0).abs() < 0.15 {
                usual
            } else {
                size
            };
            let standing = line
                .iter()
                .filter(|word| !hangs(&word.text))
                .map(|word| word.bottom);
            let below = middle(standing.collect())
                .or_else(|| middle(line.iter().map(|word| word.bottom - 0.2 * size).collect()))
                .unwrap_or(0.0);
            for word in line {
                let mut text = word.text.clone();
                text.push(' ');
                let glyphs = font.glyphs(&text);
                let hex = glyphs
                    .iter()
                    .fold(String::new(), |mut hex, (glyph, letter)| {
                        used.insert(*glyph, *letter);
                        let _ = write!(hex, "{glyph:04X}");
                        hex
                    });
                // A word that is a little too long is drawn narrower instead of over the next one.
                let part = (word.width / (font.length(&word.text) * size).max(1.0)).clamp(0.6, 1.0);
                let _ = writeln!(
                    drawing,
                    "/F {:.2} Tf {:.0} Tz 1 0 0 1 {:.2} {:.2} Tm <{hex}> Tj",
                    size * scale,
                    part * 100.0,
                    word.x * scale,
                    (page.height - below) * scale
                );
            }
        }
        drawing.push_str("ET");
        let number = 8 + index * 2;
        let _ = write!(kids, "{number} 0 R ");
        let head = format!(
            "/Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F 3 0 R >> >> /Contents {} 0 R",
            page.width * scale,
            page.height * scale,
            number + 1
        );
        object(number, &head, None);
        object(number + 1, "", Some(drawing.as_bytes()));
    }
    object(1, "/Type /Catalog /Pages 2 0 R", None);
    object(
        2,
        &format!("/Type /Pages /Count {} /Kids [{kids}]", pages.len()),
        None,
    );
    let name = "/BaseFont /Figtree";
    object(
        3,
        &format!(
            "/Type /Font /Subtype /Type0 {name} /Encoding /Identity-H /DescendantFonts [4 0 R] /ToUnicode 7 0 R"
        ),
        None,
    );
    let widths = used.keys().fold(String::new(), |mut widths, glyph| {
        let _ = write!(widths, "{glyph} [{:.0}] ", font.width(*glyph));
        widths
    });
    object(
        4,
        &format!(
            "/Type /Font /Subtype /CIDFontType2 {name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /CIDToGIDMap /Identity /FontDescriptor 5 0 R /W [{widths}]"
        ),
        None,
    );
    let part = 1000.0 / font.units;
    let (ascent, descent) = (
        f32::from(font.ascent) * part,
        f32::from(font.descent) * part,
    );
    object(
        5,
        &format!(
            "/Type /FontDescriptor /FontName /Figtree /Flags 32 /FontBBox [-200 {descent:.0} 1200 {ascent:.0}] /ItalicAngle 0 /Ascent {ascent:.0} /Descent {descent:.0} /CapHeight 700 /StemV 80 /FontFile2 6 0 R"
        ),
        None,
    );
    object(6, &format!("/Length1 {}", font.file.len()), Some(font.file));
    // So that the text can be searched and copied.
    let mut names = String::from(
        "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /U def /CMapType 2 def\n1 begincodespacerange <0000> <FFFF> endcodespacerange\n",
    );
    for (glyph, letter) in &used {
        let _ = writeln!(
            names,
            "1 beginbfchar <{glyph:04X}> <{:04X}> endbfchar",
            u32::from(*letter).min(0xFFFF)
        );
    }
    names.push_str("endcmap end end");
    object(7, "", Some(names.as_bytes()));

    let table = pdf.len();
    let mut end = format!("xref\n0 {}\n0000000000 65535 f \n", places.len() + 1);
    for place in places.values() {
        let _ = writeln!(end, "{place:010} 00000 n ");
    }
    let _ = write!(
        end,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n",
        places.len() + 1
    );
    pdf.extend_from_slice(end.as_bytes());
    pdf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_all_turkish_letters() {
        let font = Font::new(FONT).unwrap();
        for letter in
            "abcçdefgğhıijklmnoöprsştuüvyzABCÇDEFGĞHIİJKLMNOÖPRSŞTUÜVYZ0123456789.,:;()%€".chars()
        {
            let glyph = font.glyph(letter).unwrap_or_else(|| panic!("no {letter}"));
            assert!(font.width(glyph) > 100.0, "{letter}");
        }
        assert!(font.length("mmm") > font.length("iii"));
        assert_eq!(font.glyph('\u{4e00}'), None);
    }

    #[test]
    fn says_no_to_other_files() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.pdf");
        assert_eq!(type_file(&path), Err("file-gone"));
        fs::write(&path, b"%PDF-1.4 nothing here").unwrap();
        assert_eq!(type_file(&path), Err("not-scanned"));
    }

    /// `AIRTWINE_SCAN=file cargo test -p airtwine reads_a_scan -- --ignored`
    #[test]
    #[ignore = "needs a scanned file"]
    fn reads_a_scan() {
        println!(
            "{:?}",
            type_file(Path::new(&std::env::var("AIRTWINE_SCAN").unwrap()))
        );
    }
}
