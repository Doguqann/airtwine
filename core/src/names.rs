//! File names from the other device. They are never trusted.

/// Windows and Android both allow 255; the rest is room for " (12)" and multi-byte letters.
const MAX_BYTES: usize = 200;
const RESERVED: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "COM", "LPT"];

/// Turns whatever arrived into a plain name that is valid on Windows and Android.
pub fn safe(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last
        .chars()
        .filter(|c| !c.is_control() && !is_invisible(*c))
        .map(|c| if r#"<>:"|?*"#.contains(c) { '_' } else { c })
        .collect();
    // Windows drops these silently, which would turn "a.exe." into "a.exe".
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    if clean.is_empty() {
        return "dosya".to_owned();
    }
    let (stem, extension) = split(clean);
    let stem = if is_reserved(stem) {
        format!("_{stem}")
    } else {
        stem.to_owned()
    };
    let extension = cut(extension, 40);
    format!("{}{extension}", cut(&stem, MAX_BYTES - extension.len()))
}

/// "photo.jpg" becomes "photo (2).jpg".
pub fn numbered(name: &str, number: u32) -> String {
    let (stem, extension) = split(name);
    format!("{stem} ({number}){extension}")
}

/// The extension keeps its dot. A leading dot is part of the name.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    }
}

/// `CON`, `con.txt`, `COM1` and the like open a device on Windows instead of a file.
fn is_reserved(stem: &str) -> bool {
    let first = stem.split('.').next().unwrap_or_default().trim_end();
    let upper = first.to_ascii_uppercase();
    RESERVED[..4].contains(&upper.as_str())
        || RESERVED[4..].iter().any(|device| {
            upper.strip_prefix(device).is_some_and(|rest| {
                matches!(rest.chars().next(), Some('0'..='9' | '¹' | '²' | '³'))
                    && rest.chars().count() == 1
            })
        })
}

/// Direction marks can make "gpj.exe" look like "exe.jpg".
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

fn cut(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_leaves_the_folder() {
        for bad in [
            "../../a.txt",
            r"..\..\a.txt",
            "/etc/a.txt",
            r"C:\Windows\a.txt",
            "x/../a.txt",
        ] {
            assert_eq!(safe(bad), "a.txt", "{bad}");
        }
        for empty in ["", "..", ".", "/", "a/", " . . ", "\u{0}"] {
            assert_eq!(safe(empty), "dosya", "{empty:?}");
        }
        assert_eq!(safe("C:evil.txt"), "C_evil.txt");
    }

    #[test]
    fn avoids_names_windows_treats_specially() {
        assert_eq!(safe("con"), "_con");
        assert_eq!(safe("NUL.txt"), "_NUL.txt");
        assert_eq!(safe("com1.tar.gz"), "_com1.tar.gz");
        assert_eq!(safe("COM10.txt"), "COM10.txt");
        assert_eq!(safe("console.log"), "console.log");
        assert_eq!(safe("program.exe. ."), "program.exe");
        assert_eq!(safe("a.txt:gizli"), "a.txt_gizli");
    }

    #[test]
    fn shows_what_the_file_is() {
        assert_eq!(safe("foto\u{202e}gpj.exe"), "fotogpj.exe");
        assert_eq!(safe("Ağustos şenliği (1).jpg"), "Ağustos şenliği (1).jpg");
        assert_eq!(safe(".gitignore"), ".gitignore");
    }

    #[test]
    fn cuts_long_names_but_keeps_the_extension() {
        let got = safe(&format!("{}.jpeg", "ş".repeat(300)));
        assert!(got.len() <= MAX_BYTES && got.ends_with("ş.jpeg"), "{got}");
        assert!(safe(&format!("a.{}", "ğ".repeat(300))).len() <= MAX_BYTES);
    }

    #[test]
    fn numbers_go_before_the_extension() {
        assert_eq!(numbered("foto.jpg", 2), "foto (2).jpg");
        assert_eq!(numbered("OKU", 1), "OKU (1)");
        assert_eq!(numbered(".env", 1), ".env (1)");
    }
}
