# Transfigure

A file converter that runs in the browser. `README.md` has the crates and the commands.

- `crates/formats` is the only list of formats and routes. The page, the engines and the tests all read it.
- A converter never fails quietly. What it guessed, changed or left out is a `Note`; what it can't do is a `Fault`. Both get their words in `formats`.
- No comments that repeat the code. A rule is a test.
- Test first, against files made by other programs, and compare results with other programs.
- Files never leave the device: no server, no analytics, no outside requests. Don't loosen the content policy in `static/_headers`.
- A push to `main` goes live.

Before a commit: `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test --workspace`. For anything the page does: `cargo xtask build`, then `npm run` with `e2e:engines`, `e2e:pictures`, `e2e:sound`, `e2e:documents`, `e2e:pages`, `e2e:bench`, `e2e:poster`, `e2e:a11y`, `e2e:site` and `e2e:upgrade`.

Videos are off on the public site until they have been tried on an iPhone, Safari on a Mac and Chrome on Windows. The cargo feature `video` turns them on: `npm ci`, then `cargo video` builds `dist-video`, which is never deployed. Its check is `npm run e2e:video`, on a computer with ffmpeg. AAC is only ever copied, never made.
