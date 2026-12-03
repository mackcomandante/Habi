#!/usr/bin/env bash
# Builds Habi from this checkout and installs it as /Applications/Habi.app.
# Run it again after pulling to update. Needs what docs/INSTALL.md lists:
# Xcode command line tools, Homebrew's ffmpeg and cmake, and rustup.
#
# shortcut: the app links to Homebrew's ffmpeg rather than carrying it, so it
# runs only on a Mac with `brew install ffmpeg`. CI's .dmg bundles it; use that
# route (dylibbundler) if Habi has to run on a Mac without Homebrew.
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
app="${HABI_APP:-/Applications/Habi.app}"
export PATH="$HOME/.cargo/bin:/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

missing=()
xcode-select -p >/dev/null 2>&1 || missing+=("Xcode command line tools: xcode-select --install")
command -v brew >/dev/null || missing+=("Homebrew: see \"Installing Homebrew\" in docs/INSTALL.md")
command -v cmake >/dev/null || missing+=("cmake: brew install cmake")
command -v ffmpeg >/dev/null || missing+=("ffmpeg: brew install ffmpeg")
command -v cargo >/dev/null || missing+=("Rust: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y")
if ((${#missing[@]})); then
    printf 'Missing:\n' >&2
    printf '  - %s\n' "${missing[@]}" >&2
    exit 1
fi

echo "Building Habi (the first build takes 10-20 minutes)..."
(cd "$repo/src" && cargo build --profile app -p habi)

version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/src/Cargo.toml" | head -1)"
stage="$(mktemp -d)/Habi.app"
mkdir -p "$stage/Contents/MacOS" "$stage/Contents/Resources"
cp "$repo/src/target/app/habi" "$stage/Contents/MacOS/habi"
cp "$repo/assets/habi/Habi.icns" "$stage/Contents/Resources/Habi.icns"
cat > "$stage/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Habi</string>
  <key>CFBundleDisplayName</key><string>Habi</string>
  <key>CFBundleIdentifier</key><string>app.habi.editor</string>
  <key>CFBundleVersion</key><string>${version}</string>
  <key>CFBundleShortVersionString</key><string>${version}</string>
  <key>CFBundleExecutable</key><string>habi</string>
  <key>CFBundleIconFile</key><string>Habi</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.video</string>
  <key>NSHumanReadableCopyright</key><string>AGPL-3.0-or-later. See THIRD_PARTY_NOTICES.md.</string>
  <key>NSMicrophoneUsageDescription</key><string>Habi records voiceovers from your microphone.</string>
</dict>
</plist>
PLIST
# Signed for this Mac only, so Gatekeeper opens it without a developer ID.
codesign --force --deep -s - "$stage"
"$stage/Contents/MacOS/habi" --smoke

# A running Habi keeps its old copy open; the new one is used from the next start.
rm -rf "$app"
mv "$stage" "$app"
echo "Installed Habi $version in $app"
