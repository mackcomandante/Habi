# Contributing to Habi

Thanks for being here. Habi is a video editor that runs entirely on the
user's machine, and it gets better mostly through people using it hard and
reporting what broke.

## The most valuable thing you can do

Grab a build from the [Releases](https://github.com/mackcomandante/Habi/releases) page
and edit a real video with it. Real footage finds what no reading of the
source does. A good bug report (what you did, what happened, your
OS, the media you used) is worth more than most patches.

Longer-form discussion lives in
[the contribution discussion](https://github.com/mackcomandante/Habi/discussions/3)
and on [Discord](https://discord.gg/DVuPfpXfqP).

## Before you write code

Open an issue or drop into Discord first for anything beyond a small fix. Large
areas are already in progress or intentionally deferred, and it is
no fun to review a big PR that has to be turned down for reasons that were
invisible from outside.

## Setting up

You will need Rust (see `rust-version` in `src/Cargo.toml`), the FFmpeg
7+ development libraries (`brew install ffmpeg`; see `src/README.md` for
Windows and Linux), cmake and a C++ compiler. Then:

```sh
cd src && cargo run -p habi
```

That is the editor window. Everything - the engine, the host layer and the
Slint UI - is one Cargo workspace under `src/`.

## Layout

| Path | What lives there |
|---|---|
| `src/crates/` | The engine (core, media, render, effects, export, project), the host layer (`habi-host`, `habi-speech`), the API (`habi-api`, `habi-server`), the CLI, and `habi`, the Slint editor window |

[`src/README.md`](src/README.md) explains how the crates fit together and
where the sharp edges are. Read it before touching the engine.

## Checks

Run these before opening a PR:

```sh
cd src && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

If you added or changed text the interface shows, also run
`python3 scripts/locales.py` so the string inventory follows; CI checks it.
Translations live in one JSON file per language; see
[`TRANSLATING.md`](TRANSLATING.md).

If you added or changed a downloadable model, put it in
[`models/manifest.toml`](models/manifest.toml) as well as the engine table it
belongs to, and run `python3 scripts/models.py --check`; CI checks that too.
A maintainer then runs the *Mirror models* workflow, which fetches the model,
records its digest in both places and publishes it to the mirror the app
downloads from.

Write what happens through the `log` facade (`log::info!`, `log::warn!`,
`log::error!`) rather than to standard output or standard error. Every run
writes `<app data>/logs/habi-<when>.log`, and a packaged build has no
terminal for anything that goes anywhere else; `HABI_LOG=debug` turns the
level up. See `src/crates/habi-host/src/logs.rs`.

New source files need a licence header (see below). Match the style of the code
around you; the engine avoids cleverness on purpose.

## Licensing your contribution

Habi is published under **AGPL-3.0-or-later** ([`LICENSE`](LICENSE)), as
the editor it is based on is ([`NOTICE.md`](NOTICE.md)). Contributions are
accepted under the same licence.

### File headers

A new source file starts with:

```rust
// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub
```

When you change a file that already has copyright lines, keep them as they
are: the licence requires it. Add the line above beside them if it is not
there yet.

### Third-party code

If your patch brings in code you did not write, say so in the PR: what it
is, where it came from, and its licence, which has to be compatible with
the AGPL.

## Conduct

[`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) applies to the repo, the Discussions
and Discord.
