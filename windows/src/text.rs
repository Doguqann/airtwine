//! The few words that Windows itself shows. Everything on the pages is in `ui/strings.js`.

use std::{
    ops::Deref,
    sync::atomic::{AtomicBool, Ordering},
};

use windows::Win32::Globalization::GetUserDefaultUILanguage;

use crate::store::Language;

pub struct Text {
    pub open: &'static str,
    pub quit: &'static str,
    pub file_arrived: &'static str,
    pub copied: &'static str,
    pub reply: &'static str,
    pub send: &'static str,
    pub not_replied: &'static str,
    pub picture_copied: &'static str,
    pub mute_talk_hour: &'static str,
    pub mute_talk: &'static str,
    /// With the name of the app in it.
    pub mute_app_hour: &'static str,
    pub mute_app: &'static str,
    pub battery: fn(&str, u32) -> String,
    pub battery_low: &'static str,
    pub battery_high: &'static str,
    pub battery_full: &'static str,
    pub battery_hot: &'static str,
    pub explorer: &'static str,
    pub focus_over: &'static str,
    pub focus_over_hint: &'static str,
    pub accept: &'static str,
    pub refuse: &'static str,
    pub calls: &'static str,
    pub unknown: &'static str,
    pub control_wanted: fn(&str) -> String,
    pub control_hint: &'static str,
    pub too_many: &'static str,
    pub typed: &'static str,
    pub first_page: &'static str,
    pub first_tiles: [&'static str; 9],
}

const TURKISH: u16 = 0x1f;

/// Follows the choice of the person, or else the language of Windows.
pub struct Current;
pub static TEXT: Current = Current;
static IN_TURKISH: AtomicBool = AtomicBool::new(false);

impl Deref for Current {
    type Target = Text;

    fn deref(&self) -> &Text {
        if is_turkish() { &TR } else { &EN }
    }
}

pub fn is_turkish() -> bool {
    IN_TURKISH.load(Ordering::Relaxed)
}

pub fn speak(language: Language) {
    let turkish = match language {
        Language::Turkish => true,
        Language::English => false,
        Language::System => {
            // SAFETY: takes nothing and cannot fail.
            let language = unsafe { GetUserDefaultUILanguage() };
            // The low ten bits are the language, the rest the country.
            language & 0x3ff == TURKISH
        }
    };
    IN_TURKISH.store(turkish, Ordering::Relaxed);
}

static TR: Text = Text {
    open: "Airtwine'ı aç",
    quit: "Çık",
    file_arrived: "Dosya geldi",
    copied: "Panoya kopyalandı",
    reply: "Yanıt yaz",
    send: "Gönder",
    not_replied: "Yanıt gitmedi",
    picture_copied: "Resim panoda",
    mute_talk_hour: "Bu konuşmayı 1 saat sustur",
    mute_talk: "Bu konuşmayı hep sustur",
    mute_app_hour: "{} bildirimlerini 1 saat sustur",
    mute_app: "{} bildirimlerini hep sustur",
    battery: |name, percent| format!("{name}, pil %{percent}"),
    battery_low: "Şarja takma zamanı.",
    battery_high: "Şarjdan çıkarırsan pil daha uzun ömürlü olur.",
    battery_full: "Pil doldu.",
    battery_hot: "Telefon çok ısındı. Biraz dinlensin, güneşteyse gölgeye al.",
    explorer: "Telefona gönder",
    focus_over: "Odak süresi bitti",
    focus_over_hint: "Bildirimler yeniden açık.",
    accept: "Aç",
    refuse: "Reddet",
    calls: "Telefonun çalıyor",
    unknown: "Bilinmeyen numara",
    control_wanted: |name| format!("{name} bu bilgisayarı yönetmek istiyor"),
    control_hint: "İzin vermek için dokun.",
    too_many: "Aynı anda çok fazla komut çalışıyor.",
    typed: "yazı",
    first_page: "Genel",
    first_tiles: [
        "Önceki",
        "Oynat, duraklat",
        "Sonraki",
        "Sesi kıs",
        "Sesi kapat",
        "Sesi aç",
        "Masaüstü",
        "Pencereler",
        "Mikrofon",
    ],
};

static EN: Text = Text {
    open: "Open Airtwine",
    quit: "Quit",
    file_arrived: "File received",
    copied: "Copied to the clipboard",
    reply: "Write a reply",
    send: "Send",
    not_replied: "Your reply was not sent",
    picture_copied: "Picture in the clipboard",
    mute_talk_hour: "Mute this conversation for 1 hour",
    mute_talk: "Always mute this conversation",
    mute_app_hour: "Mute {} for 1 hour",
    mute_app: "Always mute {}",
    battery: |name, percent| format!("{name}, battery {percent}%"),
    battery_low: "Time to charge.",
    battery_high: "Unplug it now and the battery will last more years.",
    battery_full: "Fully charged.",
    battery_hot: "The phone is very hot. Let it rest, and keep it out of the sun.",
    explorer: "Send to phone",
    focus_over: "Focus time is over",
    focus_over_hint: "Notifications are back.",
    accept: "Answer",
    refuse: "Decline",
    calls: "Your phone is ringing",
    unknown: "Unknown number",
    control_wanted: |name| format!("{name} wants to control this computer"),
    control_hint: "Click to allow it.",
    too_many: "Too many commands are running.",
    typed: "text",
    first_page: "General",
    first_tiles: [
        "Previous",
        "Play or pause",
        "Next",
        "Quieter",
        "Mute",
        "Louder",
        "Desktop",
        "Windows",
        "Microphone",
    ],
};
