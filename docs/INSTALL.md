# Installing Habi on a Mac

Habi is built from this repository on the Mac that runs it. This page takes a
new Mac from nothing to a working `/Applications/Habi.app`, with the AI models
and Auto edit set up. Claude Code can do all of it: open Claude Code in the
checkout and say "install Habi" (the `install-habi` skill in
`.claude/skills/` follows this page).

Plan for 30-40 minutes, most of it the first build. You need about 15 GB free
(the build takes about 10 GB, the AI models up to 5 GB).

## 1. Tools

| What | Why | How |
| --- | --- | --- |
| Xcode command line tools | C/C++ compiler, `git`, `codesign` | `xcode-select --install` |
| Homebrew | installs the rest | see [Installing Homebrew](#installing-homebrew) below |
| FFmpeg 7 or newer | reads and writes video; Habi links to it | `brew install ffmpeg` |
| cmake | builds whisper (captions) | `brew install cmake` |
| Rust | builds Habi | `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \| sh -s -- -y` |
| GitHub CLI | the repository is private | `brew install gh`, then `gh auth login` |

### Installing Homebrew

Skip this if `brew --version` already prints a version.

1. Install the Xcode command line tools first (`xcode-select --install`, then
   click **Install** in the dialog and wait for it to finish).
2. In Terminal, run the installer from [brew.sh](https://brew.sh):

   ```sh
   /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"
   ```

   It asks for your Mac password (typing shows nothing; that is normal) and
   to press Return. It takes a few minutes.
3. Make the `brew` command available in every new terminal. On an Apple
   silicon Mac (M1 or later):

   ```sh
   echo 'eval "$(/opt/homebrew/bin/brew shellenv)"' >> ~/.zprofile
   eval "$(/opt/homebrew/bin/brew shellenv)"
   ```

   On an Intel Mac Homebrew lives in `/usr/local` and this step is not needed.
   The installer also prints these lines under "Next steps"; running those
   works too.
4. Check it: `brew --version` prints a version.

Rust installs the exact compiler Habi needs (1.93.1, pinned in
`src/rust-toolchain.toml`) by itself on the first build.

## 2. Get the code

```sh
gh repo clone mackcomandante/Habi ~/Habi
```

## 3. Build and install

```sh
~/Habi/scripts/install-macos.sh
```

It checks the tools above, builds the app, puts it together as
`/Applications/Habi.app`, signs it for this Mac and runs a start-up check.
The first build takes 10-20 minutes; later ones are faster. Run the same
command after `git pull` to update.

The app uses Homebrew's FFmpeg, so leave `ffmpeg` installed.

## 4. AI models

Captions (whisper), voices (Kokoro) and background cutout use models Habi
downloads once and then uses offline. Open Habi, go to **Settings > Models**
and press **Download** next to each one you want. They come from the public
[habi-models](https://github.com/mackcomandante/habi-models/releases/tag/models-v1)
release and are checked against `models/manifest.toml`.

## 5. Auto edit

Auto edit hands your footage to an AI model, which edits a new project. Pick
the model in **Settings > AI**. Any one of these is enough:

- **Claude on this Mac** (the default): uses your Claude subscription.
  Install Claude Code (`curl -fsSL https://claude.ai/install.sh | bash`) and
  sign in once by running `claude`.
- **Claude API**: paste an Anthropic API key, or set `ANTHROPIC_API_KEY`.
  Paid per run.
- **Other model**: any server that speaks the OpenAI chat API (OpenAI,
  OpenRouter, Ollama, LM Studio, a local gateway). Enter its base URL (ending
  in `/v1`), key and model name.

Two extras, each used only when present:

- **Music from HeyGen:** install the `heygen` CLI
  ([developers.heygen.com/cli](https://developers.heygen.com/cli)) and run
  `heygen auth login --oauth`.
- **Generated images (FLUX, on this Mac):** needs an Apple silicon Mac.

  ```sh
  python3 -m venv ~/.venvs/mflux && ~/.venvs/mflux/bin/pip install mflux
  ```

  The first image downloads the model (a few GB). Another folder can be set
  in Settings > AI.

## 6. Let Claude edit with Habi (optional)

```sh
claude mcp add habi -- /Applications/Habi.app/Contents/MacOS/habi --mcp
```

See [MCP.md](MCP.md) for what that gives Claude.

## Check it

```sh
/Applications/Habi.app/Contents/MacOS/habi --version
```

Then open Habi, import a clip, and on the **Auto edit** tab run a short edit.

## If something fails

- **`cargo: command not found`**: open a new terminal after installing Rust,
  or run `source ~/.cargo/env`.
- **Errors about `libav…` or FFmpeg while building**: `brew install ffmpeg`,
  then run the script again.
- **"Habi is damaged" or won't open**: run the install script again; it signs
  the app for this Mac.
- **Habi opens and closes at once**: run
  `/Applications/Habi.app/Contents/MacOS/habi` in a terminal to see the error.
  A missing `libav…` library means Homebrew's FFmpeg was removed or upgraded
  to a new major version; run the install script again.
