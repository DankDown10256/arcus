<img src="data/arcus.svg" width="96" height="96" alt="Arcus logo: a narrow arch beside a wide one">

# Arcus

A web browser for Linux and Windows with its tabs in a sidebar, sorted into spaces. If you used Arc, you know the
idea.

Arcus is a Rust port of [Cra](https://github.com/crabrowser/cra), which does this on the Mac. The interface is
drawn with [GPUI](https://www.gpui.rs) and the pages are rendered by Chromium.

It is a young browser, and it has been used more on Linux than on Windows. If something breaks, please
[open an issue](https://github.com/dankdown10256/arcus/issues).

There is also a first version [for Android](#on-android), with less in it.

## What it does

- Spaces, each with its own theme, and separate cookies if you give them different profiles
- Favorites, pinned tabs, folders, and Today tabs that get archived when you stop using them
- A command bar for addresses, searches, open tabs, history and commands. It completes the addresses you use and finds
  your past searches, from the history on your computer only
- A sidebar that stays, hides, or comes out when the mouse reaches the left edge
- Private windows, each with its own cookies. Their tabs, history and cookies stay in memory and go when you close them
- Tabs go in eco after two minutes in the background: they stop using the processor and give memory back. They come
  back as you left them, without loading again. Those that play sound, use your microphone or camera, download, were
  given files, or may send you notifications stay awake
- An icon on the tabs that play sound, to mute them in one click. Clear leaves them open
- Find in page, zoom, developer tools
- Site permissions, asked once for each site. `arcus::settings/privacy` lists your answers and takes them back
- Copy or save an image with a right click
- A list of your downloads, to follow, pause, cancel or open them
- Your history by day, with a search
- Bookmarks imported from Chrome, Chromium, Brave, Edge and Vivaldi, or from the HTML file any browser can export
- GNOME Keyring support on Linux, to keep the key that encrypts your cookies
- Settings in a tab of their own: light or dark, search engine, language, and each space's name, emoji and colors.
  Type `arcus::settings` in the command bar
- Your default browser if you want it, from the settings. Arcus never asks
- Updates from a card in the corner, when there is a new release
- English and French

## Install

### Ready-made

They are on the [releases page](https://github.com/dankdown10256/arcus/releases).

On Android 11 or later, open `arcus-android-arm64.apk` on your phone and allow apps from this source when Android asks.

On Windows, open `Arcus-Setup.exe`. It isn't signed, so Windows shows a warning: choose "More info", then "Run
anyway".

On Linux, the archive needs a recent system: each release says which glibc. To install it for your user:

```sh
mkdir -p ~/.local/lib ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/scalable/apps
rm -rf ~/.local/lib/arcus
tar -xf arcus-linux-x86_64.tar.xz -C ~/.local/lib
ln -sf ~/.local/lib/arcus/arcus ~/.local/bin/arcus
cp ~/.local/lib/arcus/arcus.svg ~/.local/share/icons/hicolor/scalable/apps/
sed "s|^Exec=arcus|Exec=$HOME/.local/lib/arcus/arcus|" ~/.local/lib/arcus/arcus.desktop > ~/.local/share/applications/arcus.desktop
```

### Updates

Each time it starts, Arcus asks GitHub for the last release. If there is a newer one, a card offers it: "Update"
downloads it, checks it, and replaces the old version when Arcus restarts. Your tabs and settings are elsewhere, so
they stay. An Arcus that can't replace itself, such as one in a folder you can't write to, opens the releases page.

To update by hand, quit Arcus and install the new version over the old one, the same way as the first time.

To try the card, have Arcus take itself for an older version: `ARCUS_VERSION=1.0.0 arcus`. "Update" then really
installs the last release.

### From source

This builds Arcus on your machine. You need Linux or Windows, and Rust 1.95 or later.

```sh
git clone https://github.com/dankdown10256/arcus
cd arcus
cargo xtask install
```

The first time, it downloads Chromium, which is over a hundred megabytes, and keeps it in `~/.local/share/cef-codecs`.
It is [Devolutions' build of CEF](https://github.com/Devolutions/cef-distro), because the official ones can't play
H.264 video or AAC sound. Those formats are covered by patents in some countries.

Arcus goes in `~/.local/lib/arcus`, with an entry in your applications menu and an `arcus` command in
`~/.local/bin`. It doesn't need root.

To update, quit Arcus, then:

```sh
git pull
cargo xtask install
```

To remove it, run `cargo xtask uninstall`. Your tabs and settings stay in `~/.local/share/arcus`, and the Chromium
download in `~/.local/share/cef-codecs`. Delete those folders yourself if you don't want them anymore.

### On Windows

To build from source, the commands are the same. You also need the Visual Studio Build Tools with "Desktop
development with C++", CMake and Ninja, and Rust's `x86_64-pc-windows-msvc` toolchain. Run them from the "x64 Native
Tools Command Prompt", so that the build finds the compiler.

| | |
|---|---|
| Arcus | `%LOCALAPPDATA%\Programs\Arcus`, with a shortcut in the Start menu |
| Chromium download | `%LOCALAPPDATA%\cef-codecs` |
| Your tabs and settings | `%APPDATA%\arcus` |
| Log | `%LOCALAPPDATA%\arcus` |

### Make the Windows installer from Linux

```sh
cargo xtask windows installer
```

This makes `target/Arcus-Setup.exe`, a single file that installs Arcus on 64-bit Windows 10 or 11 without
administrator rights. It is removed from Windows' settings like any other app.

You need clang, lld, LLVM, CMake, Ninja, Wine, curl and unzip, plus Rust's Windows target and cargo-xwin. On Arch:

```sh
sudo pacman -S --needed clang lld llvm cmake ninja wine curl unzip
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin
```

The first time, it also downloads Chromium for Windows, Microsoft's Windows SDK and
[NSIS](https://nsis.sourceforge.io), which makes the installer. Those tools and the compiled shaders are kept in
`~/.cache/arcus-win`, and the SDK's libraries in `~/.cache/cargo-xwin`.

Arcus itself doesn't run in Wine, so try the installer on a real Windows.

### Make the Android app from Linux

```sh
cargo xtask android apk
```

This makes `target/arcus-android-arm64.apk`. You need Rust's Android target, a JDK (17 or later) and Android's tools.
They are looked for in `~/.local/share/arcus-android`, in `jdk` and `sdk`, unless `JAVA_HOME` and `ANDROID_HOME` say
otherwise. With [Android's command line tools](https://developer.android.com/studio#command-line-tools-only):

```sh
rustup target add aarch64-linux-android
sdkmanager --sdk_root="$HOME/.local/share/arcus-android/sdk" "platforms;android-36" "build-tools;36.1.0" "ndk;30.0.16248370"
```

The first time, it makes the key that signs the app, `~/.local/share/arcus-android/signing-key.p12`. Keep a copy of it
and don't share it: Android only installs an update signed with the same key.

### Publish a release

Change the version in `Cargo.toml`, commit and push, then:

```sh
bash build_release.sh
```

It builds the Android app, the Linux archive and the Windows installer, asks before publishing, and puts them in a
GitHub release with [gh](https://cli.github.com). Add `--draft` to check it on GitHub first. To make only the Linux archive, run
`cargo xtask linux archive`.

## Run it without installing

```sh
cargo xtask chromium
CEF_PATH=~/.local/share/cef-codecs cargo run -p arcus
```

The first command downloads Chromium if it isn't there yet. `CEF_PATH` is where it is kept, so `cargo clean` doesn't
make you download it again. Without it, you get CEF's official build, where many videos don't play.

On Windows, `cargo run` starts Arcus without Chromium's sandbox, so only open sites you trust with it. An installed
Arcus has the sandbox.

To try things without touching your own tabs, use another data folder:

```sh
ARCUS_DATA_DIR=/tmp/arcus CEF_PATH=~/.local/share/cef-codecs cargo run -p arcus
```

## On Android

The spaces, favorites, pinned and Today tabs work as on the computer. The pages are shown by Android's WebView, which
is Chromium and is updated by the Play Store.

- Tap the pill at the bottom to search or type an address. It goes away as you scroll down
- Swipe it up for the sidebar, or sideways for the next tab
- In the sidebar, swipe sideways for the next space. Hold a tab or a space for its menu
- The three dots in the sidebar lead to the settings, which are in a tab. `arcus::settings` opens them too
- They open private tabs as well. Arcus keeps no history or tabs from these, and erases their cookies when you close
  them. If Android ends the app first, the next start does it

It doesn't have extensions, passwords, profiles or sync, and sites can't use the camera, the microphone or your
location. Its tabs aren't those of your computer. It doesn't tell you about new versions: install them over the old one.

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

The rest are in `arcus::settings/shortcuts`.

## Extensions

Add them from the [Chrome Web Store](https://chromewebstore.google.com), then restart Arcus: Chromium only loads them
as it starts. The puzzle piece at the top of the sidebar lists them, and `arcus::settings/extensions` shows what each
one can do and removes it. They run in all of your spaces.

## Passwords

Arcus offers to keep a password after you sign in, and proposes the ones it has when you click a login field. It never
fills one in by itself. To bring yours along, export them to a CSV file in your other browser or password manager and
choose the file in `arcus::settings/passwords`.

They are encrypted in `passwords.json`, in the data folder. The key is in the system's keyring: GNOME Keyring, KWallet
or another with the Secret Service on Linux, the Credential Manager on Windows. Without a keyring, Arcus keeps none.

## What's missing

- Extensions' own menus and windows, and their updates: remove one and add it again to get its latest version
- A built-in ad blocker. uBlock Origin Lite works
- Protected video and music on Windows, maybe: some services only accept browsers signed for Widevine, and Arcus isn't.
  On Linux, Spotify works. Chromium downloads Widevine by itself, and a new install may need one restart before it plays
- Making up strong passwords, and exporting the ones Arcus has
- Split view, importing history from other browsers, sync, changing the shortcuts
- The browser's own "Sign in with Google" dialog (FedCM). It is off, and sites use their popup

Chromium paints each page into memory and Arcus copies it to the screen, so large videos cost more than in a
regular browser.

## Memory and processor

One real session on Linux: 17 tabs, all of them loaded at startup, and two extensions.

| | All tabs awake | In eco | |
|---|---|---|---|
| Memory, everything | 2.90 GB | 2.63 GB | 9% less |
| Pages and extensions | 2.30 GB | 2.09 GB | 9% less |
| Window and Chromium's main process | 295 MB | 272 MB | 8% less |
| Drawing process | 123 MB | 124 MB | |
| Processor, everything | 12.5% of a core | 5.6% of a core | 55% less |
| Processor, the 16 page processes that went to sleep | 2.4% of a core | 0.1% of a core | |

Measured in December 2026 on a Ryzen 7 170 with 20 GB of memory. Memory is what Linux calls PSS, which counts shared
memory once. The numbers are medians: "awake" of the second minute after startup, "in eco" of the sixth to the eighth.
Part of the difference is pages that had finished loading. Three page processes still used the processor at times.

## Your data

Everything is in `~/.local/share/arcus`, Chromium's profiles included. Its log is in `~/.cache/arcus`. For Windows,
see [the table above](#on-windows).

The sidebar, archive, history and settings files use Cra's format. To bring your sidebar over from a Mac, quit
Arcus and copy `sidebar.json` there.

### GNOME Keyring

Chromium encrypts cookies with a key, and chooses where to keep that key by looking at your desktop. To always use
GNOME Keyring, turn it on in `arcus::settings/privacy` and restart Arcus. If the keyring is locked, it asks for its
password when Arcus starts. Turn it off to go back to Chromium's choice.

For a single run, use `arcus --password-store=gnome-libsecret`. If the keyring can't be reached or stays locked,
sites may ask you to sign in again.

## The code

`crates/arcus-core` holds the sidebar model, the file formats and the rules. It knows nothing about windows or
Chromium, and most of the tests are there:

```sh
cargo test -p arcus-core
```

`crates/arcus` is the app. Start with `browser.rs` for the window and the commands, and `chromium.rs` for the
engine. `crates/arcus-android` is the app for Android, where Rust makes the interface out of Android's own views.
`xtask` installs Arcus, and makes the Windows installer and the Android app.

On Windows, Chromium's sandbox only works for a program made by CEF. So the installed `arcus.exe` is CEF's
`bootstrap.exe`, and Arcus is the `arcus.dll` it loads.

## Credits

The design, the sidebar model and most of the rules come from [Cra](https://github.com/crabrowser/cra) by Victor
Kildahl and its contributors. Arcus is a separate project, so please report its bugs
[here](https://github.com/dankdown10256/arcus/issues) and not to them. The principal LLM used for some features is [Claude Opus 5.6](https://www.anthropic.com/claude-opus-5-6-and-sonnet-5-6)

Arc is a trademark of The Browser Company. Arcus isn't affiliated with them.

## License

[MIT](LICENSE), like Cra.
