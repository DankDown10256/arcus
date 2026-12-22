# Arcus

A web browser for Linux with its tabs in a sidebar, sorted into spaces. If you used Arc, you know the idea.

Arcus is a Rust port of [Cra](https://github.com/crabrowser/cra), which does this on the Mac. The interface is
drawn with [GPUI](https://www.gpui.rs) and the pages are rendered by Chromium. Windows should come later.

It is an early version. Expect bugs, and don't make it your main browser yet.

## What it does

- Spaces, each with its own theme, and separate cookies if you give them different profiles
- Favorites, pinned tabs, folders, and Today tabs that get archived when you stop using them
- A command bar for addresses, searches, open tabs, history and commands
- A sidebar that stays, hides, or comes out when the mouse reaches the left edge
- Find in page, zoom, downloads, site permissions, developer tools

## Build it

You need Rust 1.95 or later.

```sh
git clone https://github.com/dankdown10256/arcus
cd arcus
CEF_PATH=~/.local/share/cef cargo run -p arcus
```

The first build downloads Chromium, which is several hundred megabytes. `CEF_PATH` is where it is kept, so
`cargo clean` doesn't make you download it again.

To try things without touching your own tabs, use another data folder:

```sh
ARCUS_DATA_DIR=/tmp/arcus CEF_PATH=~/.local/share/cef cargo run -p arcus
```

## Shortcuts

| Keys | |
|---|---|
| Ctrl+T | New tab |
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

The rest are in [actions.rs](crates/arcus-core/src/actions.rs).

## What's missing

- Chrome extensions, ad blocking, and Widevine, so no Netflix or Spotify
- Split view, importing from other browsers, sync, a settings window
- Knowing which tabs play sound: Clear can close the one with your music
- Copying images out of a page. Text works
- HTTP sign-in dialogs and `prompt()`

Chromium paints each page into memory and Arcus copies it to the screen, so large videos cost more than in a
regular browser.

## Your data

Everything is in `~/.local/share/arcus`, Chromium's profiles included. Its log is in `~/.cache/arcus`.

The sidebar, archive, history and settings files use Cra's format. To bring your sidebar over from a Mac, quit
Arcus and copy `sidebar.json` there.

## The code

`crates/arcus-core` holds the sidebar model, the file formats and the rules. It knows nothing about windows or
Chromium, and most of the tests are there:

```sh
cargo test -p arcus-core
```

`crates/arcus` is the app. Start with `browser.rs` for the window and the commands, and `chromium.rs` for the
engine.

## Credits

The design, the sidebar model and most of the rules come from [Cra](https://github.com/crabrowser/cra) by Victor
Kildahl and its contributors. Arcus is a separate project, so please report its bugs
[here](https://github.com/dankdown10256/arcus/issues) and not to them.

Arc is a trademark of The Browser Company. Arcus isn't affiliated with them.

## License

[MIT](LICENSE), like Cra.
