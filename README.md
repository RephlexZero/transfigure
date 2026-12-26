# ⚗️ Transfigure

> Private-first file conversion. Everything runs in your browser. Your files never leave your machine.

[![Deploy](https://img.shields.io/github/actions/workflow/status/RephlexZero/transfigure/deploy.yml?label=deploy)](https://github.com/RephlexZero/transfigure/actions)
[![License](https://img.shields.io/github/license/RephlexZero/transfigure)](LICENSE)

---

## What it is

Transfigure is a file converter that runs entirely inside the browser as a compiled [WebAssembly](https://webassembly.org/) binary. Drag a file on, get a converted file back — zero bytes ever leave your device.

This is a structural privacy guarantee, not a policy one. There is no server receiving your files. You can verify it yourself in browser DevTools: no upload network requests are made during conversion.

**Works offline.** After the first visit a service worker keeps the app itself on the device, so it opens and converts with no connection. Files are never stored.

---

## Supported conversions

| Category        | Input                                              | Output                                         |
|-----------------|----------------------------------------------------|------------------------------------------------|
| Images          | HEIC/HEIF, JPG, PNG, WebP, GIF, BMP, TIFF, ICO, SVG, QOI, TGA, DDS (BC1–BC7), HDR, EXR | JPG, PNG, WebP, AVIF, PDF, GIF, BMP, TIFF, ICO, QOI, TGA |
| Audio           | MP3, M4A (AAC/ALAC), AAC, WAV, FLAC, OGG, Opus, AIFF, CAF | MP3, WAV, FLAC                                 |
| Documents       | DOCX, ODT, RTF, EPUB, PDF, Markdown, HTML, TXT     | PDF, DOCX, HTML, Markdown, TXT                 |
| PDF pages       | PDF                                                | PDF (joined, split, reordered, turned, compressed), JPG, PNG, WebP |
| Spreadsheets    | XLSX, XLS, ODS, CSV, TSV, JSON records             | XLSX, CSV, JSON, TSV                           |
| Structured data | JSON, YAML, TOML, XML                              | JSON, YAML, TOML, XML                          |
| Encoding        | Any file / Base64                                  | Base64 / original bytes                        |

Documents go through one shared model (headings, emphasis, links, lists, quotes, code, tables, pictures, footnotes, merged cells, fonts, colours and the direction of the text), so every document input converts to every document output. Pictures travel as the files they are: inside a DOCX, an HTML file or a PDF, or in a small Markdown file.

PDFs are laid out here, with the fonts in `packs/`: Liberation and Carlito, whose letters are as wide as those of Arial, Times New Roman, Courier New and Calibri, IBM Plex, slightly changed, for Arabic and Noto for every other script. The page fetches a font from its own address when a document first needs it. The PDFs have bookmarks, working links and the structure that screen readers need.

A PDF turned into a document is rebuilt from where its words sit on the page: headings, lists, columns and tables are worked out, and pictures are left out. A PDF turned into another PDF keeps its pages as they are, with bookmarks, links and form answers. Locked PDFs open with their password.

Photos are turned the right way up and their colours converted to sRGB. JPG, PNG, WebP and AVIF results keep the date, camera and exposure; the location, owner, serial numbers and thumbnail are dropped. Lossless audio keeps its bit depth. The quality slider sets JPG and AVIF quality, WebP quality for photos (other pictures become lossless WebP) and MP3 bitrate.

A workbook with several sheets becomes one CSV per sheet, and a TIFF with several pages one picture per page. When something can’t be carried over, the result says what was lost; when the result would be damaged, the conversion is refused with the reason.

Batch conversion is supported — drop multiple files or whole folders at once and convert them all in a single click. Files convert in parallel in background workers and a run can be cancelled. Pictures can be scaled down to a longest side or kept under a size, and a line slides between the original and the result. “Looks the same” and the like come from comparing the two pictures, not from the quality asked for. Converted files can be downloaded individually or packaged as a ZIP, tar.gz, tar.xz or 7z archive (duplicate names get numbered).

---

## Tech stack

| Layer      | Technology                                                   |
|------------|--------------------------------------------------------------|
| UI         | [Leptos](https://leptos.dev/) (Rust → WASM, CSR)            |
| Styling    | Plain CSS, self-hosted Bricolage Grotesque + JetBrains Mono  |
| Build      | `cargo xtask build`, with `wasm-bindgen` as a library        |
| Conversion | Pure Rust compiled to WebAssembly via `wasm-bindgen`         |
| Images     | [`image`](https://github.com/image-rs/image), [`heic`](https://github.com/imazen/heic) (HEIC), [`resvg`](https://github.com/linebender/resvg) (SVG), [`bcdec_rs`](https://crates.io/crates/bcdec_rs) (DDS), [`zenwebp`](https://github.com/imazen/zenwebp) (lossy WebP), [`moxcms`](https://crates.io/crates/moxcms) (colour profiles) |
| Audio      | [`symphonia`](https://github.com/pdeljanov/Symphonia) (decode), [`rusty_mp3`](https://crates.io/crates/rusty_mp3) (MP3), and built-in WAV and FLAC writers |
| Documents  | [`comrak`](https://github.com/kivikakk/comrak), [`html5ever`](https://github.com/servo/html5ever), [`lopdf`](https://github.com/J-F-Liu/lopdf), [`krilla`](https://github.com/LaurenzV/krilla) and [`harfrust`](https://github.com/harfbuzz/harfrust) (PDF), and a built-in DOCX writer |
| Data       | [`calamine`](https://github.com/tafia/calamine), [`rust_xlsxwriter`](https://github.com/jmcnamara/rust_xlsxwriter), [`serde_yaml_ng`](https://github.com/acatton/serde-yaml-ng), [`toml`](https://github.com/toml-rs/toml), [`quick-xml`](https://github.com/tafia/quick-xml) |
| Hosting    | [Cloudflare Pages](https://pages.cloudflare.com/)            |
| CI/CD      | GitHub Actions                                               |

### Workspace layout

```
transfigure/
├── crates/
│   ├── formats/        # Every format, what becomes what and through which engine, notes and faults in words
│   ├── converter/      # Readers and writers; each engine is one Cargo feature
│   ├── pages/          # PDFs joined, split, reordered, turned and made smaller
│   ├── paper/          # Pages of a PDF as pictures, and its words as a document
│   ├── engine/         # The WebAssembly face of converter, pages and paper, built once per engine
│   ├── app/            # The converter on the page: Leptos in src/, scripts and workers in js/, styles/, files served as they are in static/
│   ├── site/           # Every page as HTML: the start, one for each popular conversion, licences; and the sample files
│   ├── check/          # Runs conversions natively, along the same routes as the page, for tests
│   ├── xtask/          # Builds the site, and checks the live one
│   └── og-gen/         # Draws the picture shown in link previews
├── packs/              # Fonts for PDFs, fetched when a document needs them
├── vendor/             # Patched copies of dependencies, each with its CHANGES.txt
└── e2e/                # Browser tests against the built site
```

The converter is split into engines (pictures, HEIC, WebP, AVIF, SVG, sound, documents, PDF writing, PDF pages, PDF reading and drawing, data, archives). The page fetches one when a file first needs it, and the rest while it is idle, so that everything works offline afterwards.

---

## Development

You need [Rust](https://rustup.rs/), which picks up the pinned compiler from `rust-toolchain.toml`, and [Node.js](https://nodejs.org/) for the browser tests and a local server.

```sh
npm ci
cargo xtask build             # the whole site, into dist/
node e2e/serve.mjs            # http://localhost:8080, with the headers of the real site
cargo xtask build --only image,webp   # rebuild two engines and the page, reuse the rest
```

Built engines are kept in `~/.cache/transfigure-engines` and reused while nothing they are made from has changed.

### Test in a browser

`npm run e2e:engines` tries what can go wrong with the engines: a lost download, a crash, stopping, no workers, no connection. `e2e:pictures`, `e2e:sound` and `e2e:documents` cover what the browser itself does for each: drawing SVGs, decoding surround and HE-AAC, and fetching fonts. `e2e:bench` uses the page as a visitor does, by mouse and by keyboard, and holds the layout to its measurements. `e2e:poster` checks that the original and the result shown are the real ones, `e2e:a11y` runs axe over every state, and `e2e:site` covers the pages: without JavaScript, offline, their links, their sizes and the count of requests. The example sizes on the conversion pages are measured: after a change to a converter, `npm run e2e:site -- dist measured --write` writes the new ones down.

`CHROME` names the browser to run, and is needed wherever Google Chrome stable isn't installed:

```sh
CHROME=/usr/bin/google-chrome-beta npm run e2e:engines
```

Returning visitors run the old service worker first. After a release build, this visits an old copy of the site, swaps in the new one, and checks that it starts and converts online, after reloads and offline:

```sh
CHROME=/usr/bin/google-chrome-beta npm run e2e:upgrade -- path/to/old-dist
```

### Deploy

A push to `main` runs every check, then puts up the build that was checked. Before that, `cargo xtask carry https://transfigure.ing` adds the files of the live build, for tabs still open on it; afterwards `cargo xtask live https://transfigure.ing` compares each page with what was built and reports any script, cookie or header added on the way.

### Test the converter

The converter crate has no WASM dependencies and is tested natively. `tests/matrix.rs` runs every conversion the UI offers against fixtures produced by other tools and checks each output decodes correctly:

```sh
cargo test -p converter
# Keep every output for inspection with external tools:
TRANSFIGURE_DUMP=/tmp/out cargo test -p converter --test matrix
# Try a single conversion:
cargo run -p converter --example convert -- photo.heic heic jpg photo.jpg
```

Fixtures are regenerated with [uv](https://docs.astral.sh/uv/) (Python tooling is linted with `ruff` and type-checked with `ty`):

```sh
uv run crates/converter/tests/fixtures/generate.py
```

---

## How conversion works

1. The page looks at the first and last bytes of each file to see what it is, whatever its name says.
2. `formats` finds the route from there to the chosen format: one engine, or several in a row.
3. A background worker reads the file, runs it through the engines and hands back the result with notes about anything lost or left out.
4. The browser saves the result. No network request carries any part of a file.

---

## Contributing

1. Fork the repository and create a feature branch.
2. Turn on the checks before each commit: `git config core.hooksPath .githooks`.
3. Open a pull request — the CI workflow will run format/lint/test checks automatically.

---

## License

Licensed under GNU Affero General Public License v3.0 only (AGPL-3.0-only). See [LICENSE](LICENSE). The licences of everything it is built with are on the `/licences` page of each build.
