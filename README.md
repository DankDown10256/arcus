<img src="data/arcus.svg" width="96" height="96" alt="Arcus logo: a narrow arch beside a wide one">

# Arcus

A web browser for Linux and Windows with its tabs in a sidebar, sorted into spaces. If you used Arc, you know the
idea. There is also a first version [for Android](#android).

Arcus is a Rust port of [Cra](https://github.com/crabrowser/cra), which does this on the Mac. The interface is
drawn with [GPUI](https://www.gpui.rs) and the pages are rendered by Chromium.

It is a young browser, and it has been used more on Linux than on Windows. If something breaks, please
[open an issue](https://github.com/dankdown10256/arcus/issues).

- [Features](#features)
- [Install](#install)
- [Shortcuts](#shortcuts)
- [Android](#android)
- [Good to know](#good-to-know)
- [What's missing](#whats-missing)
- [Development](#development)

## Features

**Tabs and spaces**

- Spaces, each with its own theme. Give them different profiles to keep their cookies apart
- Favorites, pinned tabs and folders. The other tabs are in Today, and get archived when you stop using them
- A sidebar that stays, hides, or comes out when the mouse reaches the left edge
- Private windows, which forget their tabs, history and cookies when you close them
- Background tabs go to sleep after two minutes, to save memory and processor time. They wake up as you left them
- An icon on the tabs that play sound, to mute them in one click

**Browsing**

- A command bar for addresses, searches, open tabs, history and commands. Its suggestions come from your computer only
- Extensions from the Chrome Web Store
- Saved passwords, encrypted, with import from a CSV file
- Downloads, history, find in page, zoom and developer tools
- Site permissions, asked once for each site

**Settings**

- Light or dark, search engine, language (English or French), and each space's name, emoji and colors
- Bookmarks imported from Chrome, Chromium, Brave, Edge and Vivaldi, or from an HTML file
- A button to make Arcus your default browser
- Updates from inside Arcus

## Install

Download Arcus from the [releases page](https://github.com/dankdown10256/arcus/releases). You can also
[build it yourself](#build-and-install).

### Windows

You need Windows 10 or 11, 64-bit. Open `Arcus-Setup.exe`. It isn't signed, so Windows shows a warning: choose
"More info", then "Run anyway".

### Linux

You need an x86_64 computer and a recent system: each release says which version of glibc. To install the archive for
your user:

```sh
mkdir -p ~/.local/lib ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/scalable/apps
rm -rf ~/.local/lib/arcus
tar -xf arcus-linux-x86_64.tar.xz -C ~/.local/lib
ln -sf ~/.local/lib/arcus/arcus ~/.local/bin/arcus
cp ~/.local/lib/arcus/arcus.svg ~/.local/share/icons/hicolor/scalable/apps/
sed "s|^Exec=arcus|Exec=$HOME/.local/lib/arcus/arcus|" ~/.local/lib/arcus/arcus.desktop > ~/.local/share/applications/arcus.desktop
```

### Android phone

You need Android 11 or later, on arm64. Open `arcus-android-arm64.apk` on your phone, and allow apps from this source
when Android asks.

### Updates

On a computer, Arcus asks GitHub for the latest release each time it starts, and shows a card when there is a new one.
"Update" downloads it, checks it and installs it when Arcus restarts. If Arcus can't replace itself, because its folder
is read-only for example, the card opens the releases page.

To update by hand, quit Arcus and install the new version the same way as the first time. On Android, this is the only
way. Your tabs and settings are kept.

## Shortcuts

| Keys | |
|---|---|
| Ctrl+T | New tab |
| Ctrl+Shift+N | New private window |
| Ctrl+L | Edit the address |
| Ctrl+W | Close the tab |
| Ctrl+Shift+T | Reopen the last closed tab |
| Ctrl+Tab | Last used tab |
| Ctrl+1 to 9 | Go to a tab |
| Alt+1 to 9 | Go to a space |
| Ctrl+D | Pin or unpin |
| Ctrl+Shift+K | Clear Today |
| Ctrl+S | Show or hide the sidebar |
| Ctrl+Shift+S | Show the sidebar only on hover |
| Ctrl+H | History |
| Ctrl+J | Downloads |
| Ctrl+, | Settings |

The rest are in `arcus::settings/shortcuts`. Type addresses like this one in the command bar.

## Android

Spaces, favorites, pinned tabs and Today work as on the computer. The pages are shown by Android's WebView, which is
Chromium and is updated by the Play Store.

- Tap the pill at the bottom to search or type an address
- Swipe the pill up for the sidebar, or sideways for the next tab
- In the sidebar, swipe sideways for the next space. Hold a tab or a space for its menu
- The three dots in the sidebar open private tabs and the settings

Private tabs leave no history on the phone. While they are open, their cookies are stored on it, apart from the others.
Arcus erases them when you close the private tabs or, if the app was stopped before that, the next time it starts.

The Android version doesn't have extensions, passwords, profiles or an update card. Sites can't use the camera, the
microphone or your location. Tabs aren't synced with your computer.

## Good to know

### Extensions

Add them from the [Chrome Web Store](https://chromewebstore.google.com), then restart Arcus: Chromium only loads them
as it starts. The puzzle piece at the top of the sidebar lists them. `arcus::settings/extensions` shows what each one
can do, and removes it. They run in all of your spaces.

### Passwords

Arcus offers to save a password after you sign in, and suggests the saved ones when you click a login field. It never
fills one in by itself. To import yours, export them to a CSV file from your other browser or password manager, and
choose the file in `arcus::settings/passwords`.

They are encrypted, and the key is in the system's keyring: GNOME Keyring, KWallet or another with the Secret Service
on Linux, the Credential Manager on Windows. Without a keyring, Arcus doesn't save passwords.

### Sleeping tabs

A tab stays awake if it plays sound, uses your microphone or camera, is downloading, was given files, or may send you
notifications.

In a real session on Linux with 17 tabs and two extensions, sleep reduced memory from 2.90 to 2.63 GB (9% less), and
processor use from 12.5% to 5.6% of a core (55% less). This was measured in December 2026 on a Ryzen 7 170 with 20 GB of
memory. Part of the difference is pages that had finished loading.

### Your data

| | Linux | Windows |
|---|---|---|
| Tabs, settings, passwords and Chromium's profiles | `~/.local/share/arcus` | `%APPDATA%\arcus` |
| Log | `~/.cache/arcus` | `%LOCALAPPDATA%\arcus` |

The sidebar, archive, history and settings files use Cra's format. To bring your sidebar over from a Mac, quit Arcus
and copy `sidebar.json` to the data folder.

### GNOME Keyring

On Linux, Chromium encrypts your cookies with a key, and chooses where to keep it by looking at your desktop. To always
use GNOME Keyring, turn it on in `arcus::settings/privacy` and restart Arcus. If the keyring is locked, it asks for its
password when Arcus starts.

For a single run, use `arcus --password-store=gnome-libsecret`. If the keyring can't be reached or stays locked, sites
may ask you to sign in again.

## What's missing

- The menus and windows of extensions, and their automatic updates. To update one, remove it and add it again
- An ad blocker of its own. uBlock Origin Lite works
- A password generator, and a way to export saved passwords
- Split view, sync, custom shortcuts, and importing history from other browsers
- The browser's own "Sign in with Google" dialog (FedCM). Sites use their popup instead
- Some protected video and music may not play on Windows, because Arcus isn't signed for Widevine. On Linux, Spotify
  works, but a new install may need one restart first

Large videos also cost more than in other browsers, because Arcus copies each page from memory to the screen.

## Development

### Build and install

You need Linux or Windows, and Rust 1.95 or later.

```sh
git clone https://github.com/dankdown10256/arcus
cd arcus
cargo xtask install
```

On Windows, you also need the Visual Studio Build Tools with "Desktop development with C++", CMake, Ninja, and Rust's
`x86_64-pc-windows-msvc` toolchain. Run the commands from the "x64 Native Tools Command Prompt", so that the build finds
the compiler.

The first build downloads Chromium, which is over a hundred megabytes. It is
[Devolutions' build of CEF](https://github.com/Devolutions/cef-distro), because the official ones can't play H.264 video
or AAC sound. Those formats are covered by patents in some countries.

| | Linux | Windows |
|---|---|---|
| Arcus | `~/.local/lib/arcus` | `%LOCALAPPDATA%\Programs\Arcus` |
| Chromium download | `~/.local/share/cef-codecs` | `%LOCALAPPDATA%\cef-codecs` |

The install adds Arcus to your applications menu and doesn't need root. On Linux, it also adds an `arcus` command in
`~/.local/bin`.

To update, quit Arcus, then run `git pull` and `cargo xtask install`. To remove it, run `cargo xtask uninstall`. This
keeps your data and the Chromium download: delete their folders yourself if you don't want them anymore.

### Run without installing

```sh
cargo xtask chromium
CEF_PATH=~/.local/share/cef-codecs cargo run -p arcus
```

The first command downloads Chromium if it isn't there yet. Without `CEF_PATH`, you get CEF's official build, where many
videos don't play.

On Windows, `cargo run` starts Arcus without Chromium's sandbox, so only open sites you trust with it. An installed
Arcus has the sandbox.

Two variables help to try things:

- `ARCUS_DATA_DIR=/tmp/arcus` uses another data folder, so your own tabs aren't touched
- `ARCUS_VERSION=1.0.0` makes Arcus believe it is an older version, to see the update card. "Update" then really
  installs the latest release

### The code

| | |
|---|---|
| `crates/arcus-core` | The sidebar model, the file formats and the rules, without windows or Chromium. Most of the tests are here |
| `crates/arcus` | The app for Linux and Windows. Start with `browser.rs` for the window and the commands, and `chromium.rs` for the engine |
| `crates/arcus-android` | The app for Android. Rust makes the interface out of Android's own views |
| `xtask` | Installs Arcus, and makes the Linux archive, the Windows installer and the Android app |

To run the tests:

```sh
cargo test -p arcus-core
```

On Windows, Chromium's sandbox only works for a program made by CEF. So the installed `arcus.exe` is CEF's
`bootstrap.exe`, and Arcus is the `arcus.dll` it loads.

### Make the Linux archive

```sh
cargo xtask linux archive
```

### Make the Windows installer from Linux

You need clang, lld, LLVM, CMake, Ninja, Wine, curl and unzip, plus Rust's Windows target and cargo-xwin. On Arch:

```sh
sudo pacman -S --needed clang lld llvm cmake ninja wine curl unzip
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin
```

Then:

```sh
cargo xtask windows installer
```

This makes `target/Arcus-Setup.exe`, which installs Arcus without administrator rights. Arcus itself doesn't run in
Wine, so try the installer on a real Windows.

The first time, it also downloads Chromium for Windows, Microsoft's Windows SDK and
[NSIS](https://nsis.sourceforge.io), which makes the installer. They are kept in `~/.cache/arcus-win` and
`~/.cache/cargo-xwin`.

### Make the Android app from Linux

You need Rust's Android target, a JDK (17 or later) and Android's tools. The build looks for them in `jdk` and `sdk`, in
`~/.local/share/arcus-android`, unless `JAVA_HOME` and `ANDROID_HOME` say otherwise. With
[Android's command line tools](https://developer.android.com/studio#command-line-tools-only):

```sh
rustup target add aarch64-linux-android
sdkmanager --sdk_root="$HOME/.local/share/arcus-android/sdk" "platforms;android-36" "build-tools;36.1.0" "ndk;30.0.16248370"
```

Then:

```sh
cargo xtask android apk
```

This makes `target/arcus-android-arm64.apk`. The first time, it also makes the key that signs the app,
`~/.local/share/arcus-android/signing-key.p12`. Keep a copy of it and don't share it: Android only installs an update
signed with the same key.

### Publish a release

Change the version in `Cargo.toml`, commit and push, then:

```sh
bash build_release.sh
```

It builds the Android app, the Linux archive and the Windows installer, asks before publishing, and puts them in a
GitHub release with [gh](https://cli.github.com). Add `--draft` to check it on GitHub first.

## Credits

The design, the sidebar model and most of the rules come from [Cra](https://github.com/crabrowser/cra) by Victor
Kildahl and its contributors. Arcus is a separate project, so please report its bugs
[here](https://github.com/dankdown10256/arcus/issues) and not to them. The principal LLM used for some features is [Claude Opus 5.6](https://www.anthropic.com/claude-opus-5-6-and-sonnet-5-6)

Arc is a trademark of The Browser Company. Arcus isn't affiliated with them.

## License

[MIT](LICENSE), like Cra.
