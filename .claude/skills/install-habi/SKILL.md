---
name: install-habi
description: Install or update Habi on a Mac - the tools it needs, the build, /Applications/Habi.app, the AI models and Auto edit. Use when the user asks to install, set up, reinstall or update Habi, get it working on a new or another Mac, or asks what Habi needs to run.
---

# Installing Habi

[docs/INSTALL.md](../../../docs/INSTALL.md) is the source of truth; follow
it in order. This adds what Claude must do differently from a person reading it.

## Before anything

1. Check what is already there, and install only what is missing:
   `xcode-select -p`, `brew --version`, `ffmpeg -version`, `cmake --version`,
   `cargo --version` (also try `~/.cargo/bin/cargo`), `gh auth status`,
   `claude --version`.
2. Tell the user in one message what you will install and roughly how long it
   takes (30-40 minutes on a new Mac, mostly the build). Then go ahead.

## Steps that need the user

- `xcode-select --install` opens a dialog the user must click through.
- The Homebrew installer asks for their password: give them the steps from
  "Installing Homebrew" in INSTALL.md to run in their own terminal, including
  the `brew shellenv` lines, and wait until `brew --version` works. Never type
  a password.
- `gh auth login` and signing in to `claude` and `heygen` are theirs.
- An API key for Settings > AI is theirs to paste into Habi. Never ask for it
  in chat.

## The build

Run `scripts/install-macos.sh` from the checkout in the background (the first
build takes 10-20 minutes) and wait for it to finish. It stops early and lists
anything missing. Success ends with `Installed Habi <version> in
/Applications/Habi.app`.

If it fails, read the last 40 lines of its output. The fixes for the usual
failures are at the end of INSTALL.md. Don't change the code to make a build
pass on a new machine; report the error instead.

## After the build

- AI models: the user downloads them in Habi under Settings > Models. Tell
  them where.
- Auto edit: ask which model they want (Claude on this Mac, the Claude API,
  or another model) and set up only that one. Offer HeyGen and FLUX as
  optional extras. Don't install them unasked; FLUX downloads several GB.
- If they use Claude Code, offer the `claude mcp add habi ...` line from
  INSTALL.md step 6.

## Finish

Run `/Applications/Habi.app/Contents/MacOS/habi --version` and report it.
Then tell the user what to try: open Habi, import a clip, and run a short
Auto edit. Say plainly which steps were done and which are left to them.
