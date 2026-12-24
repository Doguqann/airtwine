<div align="center">

<img src="docs/icon.png" width="96" alt="">

# Airtwine

**Your Android phone and your Windows PC, working as one.**

[Download](https://github.com/Doguqann/airtwine/releases/latest) · [What it does](#what-it-does) · [Privacy](#privacy) · [Türkçe](README.tr.md)

<img src="docs/pc.png" alt="The Airtwine window on a PC, with files, links and text sent between the two devices">

</div>

Send a file, answer a message, pick up a link where you left it. Airtwine connects the two devices directly, at home and away, without an account.

## What it does

<table>
<tr>
<td width="50%" valign="top">

### Send anything
Files, pictures, links, text and the clipboard, in both directions. A transfer that was cut off continues where it stopped.

### See your phone on the PC
Notifications with replies, text messages, photos and files. See who is calling, then answer or refuse. The sound of the call stays on the phone.

### Control the PC from the sofa
The phone becomes a touchpad, a keyboard, a presentation remote and a panel of buttons that you choose yourself.

</td>
<td width="50%" valign="top">

### Scan paper
The phone finds the page, straightens it and sends it as a PDF. The PC can turn printed pages into real text, without the internet.

### Share a box
Notes, links and files that are the same on all your devices.

### And the small things
Ring a lost phone, control music in both directions, hear the PC on the phone, compressed or not, get battery warnings, and focus on both devices with one button.

</td>
</tr>
</table>

<div align="center">
<img src="docs/phone-home.png" width="30%" alt="The home screen of the phone app">
&nbsp;
<img src="docs/phone-touchpad.png" width="30%" alt="The phone as a touchpad">
&nbsp;
<img src="docs/phone-buttons.png" width="30%" alt="The button panel on the phone">
</div>

## Get started

1. Download the two files from the [latest release](https://github.com/Doguqann/airtwine/releases/latest).

   | Device | File |
   |---|---|
   | Windows 10 or 11, 64-bit | `Airtwine-windows-x64.exe` |
   | Android 10 or newer | `Airtwine-android-arm64.apk` |
   | An old phone that refuses the first one | `Airtwine-android-arm32.apk` |

2. Install both. Windows and Android warn about programs they do not know yet, because Airtwine is not in a store.
3. Click **Add device** on the PC and scan the code with the phone.

Everything that needs a permission, such as notifications or messages, is off until you allow it in the settings of the phone app. The app speaks English and Turkish.

> [!NOTE]
> Airtwine is young. It has been used on a Galaxy A32 with Windows 11 and on an Android emulator, so other devices may still hold surprises. [Tell me](https://github.com/Doguqann/airtwine/issues) if you find one.

## Privacy

- **No account, no analytics, no ads.** There is nothing to sign up for.
- **End-to-end encrypted.** The devices pair with a QR code and only talk to each other.
- **Direct whenever possible.** On the same network, what you send does not leave it. If two networks do not let the devices reach each other, public relays run by [iroh](https://github.com/n0-computer/iroh) pass on the encrypted data, which they cannot read.
- **What does go out.** To find each other from anywhere, the devices publish their public key and the relay they use on iroh's lookup servers, also while they are at home. That is never your name, your files or your messages.
- **You decide what is shared.** The phone only sees the PC folders that you choose, read-only and behind its screen lock.

## Build it yourself

You need [Rust](https://rustup.rs), JDK 17 or newer, the Android SDK with its NDK, and the [Tauri command line tool](https://tauri.app). On Windows, run the scripts in Git Bash.

```bash
# tests
cargo test -p airtwine-core -p airtwine

# phone
rustup target add aarch64-linux-android
ffi/build.sh arm64-v8a
cd android && ./gradlew :app:assembleRelease

# PC
cd windows && cargo tauri build
```

| Folder | What is in it |
|---|---|
| `core` | Connection, pairing, protocol and transfers, in Rust |
| `ffi` | The bridge from the core to Kotlin, with UniFFI |
| `windows` | The PC program: Tauri, plain HTML and JavaScript |
| `android` | The phone app: Kotlin and Jetpack Compose |
| `design` | Colours, icons, and the scripts that put them into both programs |

## License

[GPL-3.0](LICENSE). The icons are from [Phosphor](https://phosphoricons.com) (MIT) and the typeface is [Figtree](https://github.com/erikdkennedy/figtree) (OFL). Compressed sound uses [Opus](https://opus-codec.org) (BSD).
