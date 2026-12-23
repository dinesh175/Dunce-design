# Contributing to Dunce Design

Thanks for helping. Dunce Design is an independent, local-first design editor built in Rust. The goals are faithful document rendering, Figma file compatibility and a fast editing experience with a small, readable codebase.

Develop Dunce Design's own visual hierarchy, panels, controls and icons. Familiar design-tool workflows and shortcuts are useful, but reproducing Figma's editor appearance is not an acceptance criterion. Document rendering fidelity and editor UI design have separate reference targets.

## Build and run

You need a recent stable Rust toolchain. On Linux install the windowing headers first:

```sh
sudo apt-get install -y pkg-config libxkbcommon-dev libwayland-dev libx11-dev \
  libxcursor-dev libxrandr-dev libxi-dev libgl1-mesa-dev libfontconfig1-dev
```

```sh
cargo run --release -p dunce-app               # editor with the demo document
cargo run --release -p dunce-app -- file.fig   # open a Figma file
```

Dev builds compile dependencies with `opt-level = 2` (see the root `Cargo.toml`), so `cargo run -p dunce-app` is usable too.

## Test and lint

CI runs these on Linux, Windows and macOS; run them before opening a PR:

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings   # must be warning-free
cargo fmt --all --check                                  # advisory for now, see below
```

Clippy is blocking. If a lint is genuinely wrong for a spot (for example `too_many_arguments` on a renderer internal), add a narrowly scoped `#[allow(...)]` with a one-line reason instead of restructuring.

Rustfmt settings live in `rustfmt.toml`. The tree was written before it, so `cargo fmt --check` still reports differences and the CI fmt job is non-blocking. Format only the files you are already changing, and avoid drive-by reformatting so diffs stay reviewable.

## Screenshots and pixel diffs

The app renders one frame headlessly, which is how UI changes are checked:

```sh
dunce --screenshot out.png --size 1600x1000 --select Card
dunce --tab prototype --present --screenshot present.png
```

Compare against a reference with the `dunce-diff` CLI (exit code 1 when the mismatch exceeds the threshold, 2 on errors):

```sh
dunce-diff compare reference.png out.png --out diff.png --tolerance 2 --threshold 0.001
dunce-diff suite path/to/manifest.json          # run many cases, writes an HTML report
```

Anti-aliased edge pixels are forgiven by default (`--no-aa` turns that off). Use `--ignore x,y,w,h` to mask regions such as a clock or cursor. For document fidelity, compare canvas-only output from permitted test documents at matching zoom, dimensions and font settings; record any expected rendering differences. For editor changes, use approved Dunce Design screenshots as the regression baseline. Historical captures of Figma's own UI under `reference/screens/` are local-only and git-ignored; do not commit them or use them as an editor acceptance target. Screenshots for the README go in `docs/images/`.

Use test documents and third-party assets whose licenses permit the intended use and distribution, and preserve required attribution. Independent implementation and visual differences do not establish legal clearance.

## Crate map

| Crate | Role |
|---|---|
| `dunce-doc` | Scene graph, paints, text, auto layout, components, variables, prototype model, undo/redo. Pure data, no UI. |
| `dunce-render` | Deterministic CPU renderer (tiny-skia), spatial index, tile cache. |
| `dunce-fig` | Figma REST JSON and `.fig` import, REST JSON export. |
| `dunce-pen` | Pencil `.pen` import. |
| `dunce-fonts` | Bundled Inter, Fontsource fetch and cache, font substitution. |
| `dunce-export` | PNG, JPG, SVG export and Dev mode CSS. |
| `dunce-app` | The egui desktop editor (binary `dunce`). |
| `dunce-diff` | Pixel-diff library and the `dunce-diff` CLI. |

Dependencies flow downward: `app` depends on everything, `doc` depends on nothing in the workspace. Keep UI code out of the lower crates, and make document edits go through undoable `Command`s.

## Commit style

- Short imperative subject, optionally prefixed with the area: `app: assets panel thumbnails`, `doc: variables with modes`, `render: cached shadows`.
- Explain the why in the body when it is not obvious. Keep commits logically separate (a lint pass, a feature and a docs change are three commits).
- Add or update tests with behaviour changes. Rendering changes should keep the output deterministic.

## Cutting a release

Releases are built by `.github/workflows/release.yml` when a `v*` tag is pushed. See [docs/releasing.md](docs/releasing.md) for the checklist.
