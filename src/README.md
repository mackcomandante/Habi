# Habi Engine

The video engine behind Habi. Rust, no GC, no hidden control flow.

## Layout

| Crate | What it is | Dependencies |
|---|---|---|
| `habi-core` | Time, arena, frames, timeline model. The vocabulary every other crate speaks. | **none** (std only) |
| `habi-media` | Getting pixels and samples in and out of files. Links FFmpeg (libav*), and is the only crate that knows it exists. | `habi-core`, ffmpeg-the-third |
| `habi-project` | The edit itself: document model, operations as commands, undo, habi.json IO. | serde, serde_json |
| `habi-render` | Turning a timeline plus a timestamp into one finished frame. | `habi-core`, wgpu (optional) |
| `habi-effects` | Effect packages: manifests, WGSL shaders for pictures and FFmpeg chain templates for sound, the catalogue. Each built-in effect is a folder under `packages/`. | `habi-project`, serde, toml |
| `habi-export` | Timeline to file: flatten, the frame-by-frame render loop, the paused monitor's true frame. | `habi-core`, `habi-media`, `habi-render`, `habi-project`, `habi-effects` |
| `habi-api` | The Habi API: JSON requests in, responses and events out. Projects, edits, media, the catalogue, templates, exports as jobs, frames. | `habi-host`, `habi-export`, `habi-effects`, `habi-project` |
| `habi-server` | The API on a socket: JSON-RPC lines over TCP or a Unix socket, and gRPC behind the `grpc` feature. One dispatcher, many callers. | `habi-api`; tonic and tokio with `grpc` |
| `habi-cli` | A binary to drive the above: `probe`, `render`, `api` (the API over stdin and stdout) and `serve` (the API on a socket). | `habi-server`, `habi-api`, the engine crates |
| `habi-host` | What the window needs that is not the edit: sessions, project folders, previews, playback, templates, job slots. | `habi-media`, `habi-project`, `habi-export`, cpal |
| `habi-speech` | Transcription (whisper.cpp, in-process) and text to speech (Kokoro via sherpa-onnx). | `habi-host`, `habi-media`, whisper-rs, sherpa-onnx |
| `habi` | The editor window: every pane, dialog and primitive, in Slint. The app a user launches. | slint, `habi-host`, `habi-speech` |
| `habi-android` | The Android activity: the entry point that hosts the window on a phone. | `habi`, slint |

The dependency arrows point one way:

```
habi -> habi-speech -> habi-host -> {export, project, media} -> core
                                       -> render -> core
                                          export -> effects -> project
habi-cli -> habi-server -> habi-api -> habi-host
```

If you ever find yourself wanting `core` to depend on `media`, something has
been put in the wrong crate.

`habi` is the app. It opens project folders through `habi-host`, reads
the engine's project to draw the bin and the lanes, and writes every edit as
a `habi-project` command.

## Build and run

```sh
cargo build
cargo test
cargo run -p habi-cli -- probe some-video.mp4
cargo run -p habi-cli -- render some-video.mp4 out.mp4 --frames 120
cargo run -p habi-cli -- api '{"method":"catalogue.list","kind":"filter"}'
cargo run -p habi-cli -- api < edits.jsonl   # one JSON-RPC call per line; see below
cargo run -p habi-cli -- serve               # the same API on 127.0.0.1:7420
cargo run -p habi-cli --features grpc -- serve --grpc 127.0.0.1:7421
cargo run -p habi                    # the editor window, debug
cargo run --profile quick -p habi    # optimised, rebuilds in seconds: for trying changes
cargo build --profile app -p habi    # the shipping binary: fat LTO, panic=abort, stripped
```

Nothing is spawned at run time: FFmpeg is linked, whisper.cpp and sherpa-onnx
are compiled in. A build needs the FFmpeg 7+ development libraries (headers
and import libraries) - `brew install ffmpeg` on macOS, a BtbN `shared` build
unpacked and pointed at with `FFMPEG_DIR` on Windows and on Linux
distributions whose packaged FFmpeg is older than 7 - plus cmake and a C++
toolchain for whisper.cpp. The window draws with Slint's Skia renderer on
every platform, from prebuilt Skia binaries fetched at build time.
On Linux, Skia needs the fontconfig and freetype headers at build time (see
`.github/workflows/build-app.yml` for the package list).

On Nix, the flake at the repository root builds the window with every native
dependency pinned: `nix build` (then `./result/bin/habi`), `nix run`, or
`nix develop` for a shell with the toolchain and libraries in it. Linux
x86_64 and aarch64.

### Phones

The whole engine and the window build for Android (arm64) and iOS
(arm64). Two native libraries come from source for a phone, because no
prebuilt covers them: FFmpeg, which `scripts/ffmpeg-mobile.sh` cross-builds
as static archives with the platform's hardware codecs turned on -
MediaCodec on Android, VideoToolbox on iOS - and whisper.cpp, which its
crate builds with cmake for the target. sherpa-onnx ships as the shared
library k2-fsa publishes, fetched by `scripts/sherpa-mobile.sh`; on Android
the app carries it in `jniLibs`, on iOS as an embedded framework. Both
scripts leave their output under `vendor/`, outside `target/`, and
`scripts/mobile-env.sh` turns that into the build environment:

```sh
# Android: the NDK under the SDK, a JDK, and cargo-ndk or cargo-apk.
scripts/ffmpeg-mobile.sh aarch64-linux-android
scripts/sherpa-mobile.sh aarch64-linux-android
eval "$(scripts/mobile-env.sh aarch64-linux-android)"
cargo ndk -t arm64-v8a --platform 26 build -p habi-android   # the activity's .so
cargo apk build --release -p habi-android                     # the APK, signed with
                                                                # CARGO_APK_RELEASE_KEYSTORE

# iOS: Xcode.
scripts/ffmpeg-mobile.sh aarch64-apple-ios
scripts/sherpa-mobile.sh aarch64-apple-ios
eval "$(scripts/mobile-env.sh aarch64-apple-ios)"
cargo build --release -p habi --target aarch64-apple-ios
scripts/ios-app.sh aarch64-apple-ios release                    # Habi.app
```

`.github/workflows/mobile.yml` runs exactly this on every pull request
and on a release tag, and keeps the FFmpeg builds cached. The window is one library: `habi` on the
desktop and on iOS runs it from `main.rs`, `habi-android` from the
activity's `android_main`, and `crates/habi/src/platform.rs` is where
the three differ - how the backend is chosen, how files are picked, and
whether there is a title strip to drag.

## Driving Habi without the window

The full reference - every method, every edit command, every type, and a
page per transport - lives on the website at
[habi.standalones.org/docs](https://github.com/mackcomandante/Habi/docs). What follows
is the short version.

Everything the window does to a project, a script can do through the Habi
API: `habi-api` is the one dispatcher, and the transports only carry it.
On a line - stdin, TCP, a Unix socket - a call is JSON-RPC 2.0, one object
per line, and the response comes back with the call's id:

```jsonl
{"jsonrpc":"2.0","id":1,"method":"project.open","params":{"path":"/edits/Reel"}}
{"jsonrpc":"2.0","id":1,"result":{"project":{...},"canUndo":false,...}}
{"jsonrpc":"2.0","id":2,"method":"edit.apply","params":{"path":"/edits/Reel","command":{"op":"addTextClip","start":1.5}}}
{"jsonrpc":"2.0","id":2,"result":{...}}
{"jsonrpc":"2.0","id":3,"method":"export.run","params":{"path":"/edits/Reel","output":"/edits/reel.mp4"}}
{"jsonrpc":"2.0","id":3,"result":{"job":"j1","path":"/edits/Reel","output":"/edits/reel.mp4"}}
{"jsonrpc":"2.0","method":"export.progress","params":{"job":"j1","path":"/edits/Reel","frame":30,"total":900,"stage":"video"}}
{"jsonrpc":"2.0","method":"export.done","params":{"job":"j1","path":"/edits/Reel","output":"/edits/reel.mp4","width":1920,"height":1080}}
```

An `edit.apply` carries a `habi-project` command as it is, so every edit
the window can make is one a caller can make, with the same refusals. An
error is `{"code": -32001, "message": "...", "data": {"code": "notOpen"}}`:
the number is JSON-RPC's, the name in `data` is the API's - `parse`,
`invalid`, `notOpen`, `notFound`, `refused`, `busy`, `cancelled`, `failed`,
`unauthorized`. Exports are jobs: the response names one at once and its
events follow, to every connected caller, each naming its job and project.

`habi-cli serve` puts the same lines on a socket. It binds loopback unless
told otherwise, and every connection, loopback included, presents a token
as its first line, `{"jsonrpc":"2.0","id":0,"method":"auth","params":{"token":"..."}}`:
the one given with `--token` (or `HABI_API_TOKEN`), or else one minted
at start and printed under the addresses, so only whoever started the
server can hand it out. There is no encryption; a bind off loopback belongs
behind something that has it. With the `grpc` feature the same API is
served over HTTP/2 from `crates/habi-server/proto/habi.proto`, a thin
envelope carrying the same JSON, with the token as `authorization: Bearer
...` metadata. `version` is the call to make first: its reply's
`capabilities` names what the build serves (`events`, `json-rpc`,
`unix-socket`, `grpc`, `gpu`) before anything is asked of it.

## Reading this codebase cold

1. The layout table and dependency arrows above - the map of the whole system.
2. `crates/*/src/lib.rs` - every crate opens with a `//!` block saying what it is for.
3. `cargo doc --open` - the generated API map of the whole engine.

## Conventions

- **Time is exact.** All timestamps are `habi_core::time::Rational` seconds, never `f64`.
  Frame-accurate editing and floating point do not mix.
- **Graphs use handles, not pointers.** `habi_core::arena` explains why.
- **Shallow generics.** Concrete types until three call sites demand otherwise.
- **Threads, not async.** The render path is CPU-bound; `async` buys nothing here.
