# Dunce Design

A local-first interface design editor, written in Rust. Frames, auto layout, grids, components and variants, variables, prototyping, motion, boards, decks, live collaboration, teams hosted on your own computer, and Figma file import, in a native desktop app for Windows, macOS and Linux and in the browser.

Dunce Design is **based on [desigma](https://github.com/deepfounder-ai/desigma)** by DeepFounder and its contributors, used under MIT OR Apache-2.0. It has its own name and icon, builds on the interface desigma designed, and is not affiliated with DeepFounder or Figma, Inc.

![Grid layout in Dunce Design](docs/images/dunce-design/grid.png)

## Run it

You need [Rust](https://rustup.rs); the right version installs itself on the first build.

```sh
cargo run --release -p dunce-app               # the editor
cargo run --release -p dunce-app -- file.fig   # open a Figma file
```

On Linux, install the windowing headers first:

```sh
sudo apt-get install -y pkg-config libxkbcommon-dev libwayland-dev libx11-dev \
  libxcursor-dev libxrandr-dev libxi-dev libgl1-mesa-dev libfontconfig1-dev
```

### In a browser

`scripts/build-web.sh` builds the browser version from the same code, as one HTML file you can double-click and as a folder for a website. See [docs/web.md](docs/web.md) for the setup, where files are kept and what only the desktop app can do.

## Added in Dunce Design

- **Grid auto layout.** The fourth Flow button lays children out in equal columns, row by row, with separate column and row gaps, alignment inside cells and drag to reorder. It is read from and written to Figma REST JSON, and becomes CSS grid, Tailwind, SwiftUI and Jetpack Compose code.
- **Accessibility checker** (View menu). Lists text below the WCAG 2.2 contrast limits, text under 12 px and tap targets under 24 px, on the page or in the selection. Plain text colours can be corrected in one click.
- **Bulk rename.** Select several layers and press Ctrl+R: number them, keep parts of the name, or find and replace, with a live preview.
- **More commands in the menus and Ctrl+K**: paste over, paste to replace, copy and paste appearance, tidy up, distribute by axis, swap fill and stroke, outlines, pixel preview, collapse layers (Alt+L).

Files end in `.dunce`; `.desigma` files from the original project open too.

Everything inherited from desigma is described in [docs/upstream-readme.md](docs/upstream-readme.md).

## Known gaps

- Grid layout has equal columns only: no column or row spans and no per-column sizes. Grids in `.fig` files are not read yet (REST JSON is).
- The accessibility checker works from the document's colours, so text over an image is listed for a manual check.
- No text on a path, no spell check, and only Dunce Design's own small plugin format (Figma plugins do not run).
- Release builds are not signed, so macOS and Windows ask for confirmation the first time.

## Test

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option, as in the original project; its copyright notices are kept. The desigma name and logo belong to DeepFounder ([TRADEMARKS.md](TRADEMARKS.md)). Bundled Inter is under the SIL Open Font License and the Lucide icons under ISC.
