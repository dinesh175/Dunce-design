# Dunce Design in a browser

The browser version is the same Rust code as the desktop app, compiled to WebAssembly. Files made in one open in the other.

## Build it

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.129 --locked   # the version Cargo.lock names
scripts/build-web.sh
```

It makes two things:

- `dist/Dunce Design.html`: the whole editor in one file. Double-click it; no server or internet connection is needed.
- `dist/web`: the same editor as separate files, for a website. Any static host works. To try it locally: `python3 -m http.server -d dist/web 8080`, then open <http://localhost:8080>.

GitHub Actions builds both too: run the **Web app** workflow and download `Dunce-Design-web`.

## Where files are kept

Designs are saved in the browser's own storage, on that computer and for that web address only. Clearing the site's data deletes them, and nothing is sent to a server. To keep a copy or move a design to another computer, use File > Save as, which downloads a `.dunce` file.

The editor runs in one tab at a time, because two tabs would overwrite each other's files.

## What works only in the desktop app

- live sessions with other people, and teams
- AI images
- plugins
- the bridge for AI agents
- video layers
- fonts installed on the computer (the open-source fonts in the font list are downloaded when picked, from Fontsource)
- a second window, and update checks

Exporting an animation blocks the page until it finishes.

## How it is built

`crates/dunce-platform` stands in for the parts of the system a browser lacks: files, clocks, threads, dialogs and the clipboard. On the desktop it passes straight through to the usual libraries. In a browser it keeps files in memory and writes them to IndexedDB through `web/host.js`. Code in the other crates uses it instead of `std::fs`, `std::time` and `rfd`.
