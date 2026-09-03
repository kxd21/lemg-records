#!/bin/bash
# publish-update.sh — Build a signed release and publish to GitHub Releases.
#
# USAGE:
#   1. Bump the version in tauri.conf.json AND package.json
#   2. Commit your changes
#   3. Run: ./scripts/publish-update.sh
#
# This will:
#   - Build the app with update signing
#   - Create a GitHub Release with the version tag
#   - Upload the .app.tar.gz, .sig, .dmg, and latest.json
#   - All running copies of LEMG Records will auto-detect the update

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

# Read version from tauri.conf.json
VERSION=$(grep '"version"' src-tauri/tauri.conf.json | head -1 | sed 's/.*: *"\(.*\)".*/\1/')
TAG="v${VERSION}"

echo "═══════════════════════════════════════════"
echo "  LEMG Records — Publish Update v${VERSION}"
echo "═══════════════════════════════════════════"

# Ensure signing key exists
if [ ! -f ~/.tauri/lemg-records.key ]; then
  echo "ERROR: Signing key not found at ~/.tauri/lemg-records.key"
  echo "Generate one with: npx @tauri-apps/cli signer generate -w ~/.tauri/lemg-records.key --password ''"
  exit 1
fi

# Ensure gh is logged in
if ! gh auth status &>/dev/null; then
  echo "ERROR: Not logged into GitHub CLI. Run: gh auth login"
  exit 1
fi

# Build with signing
echo ""
echo "▸ Building..."
export TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/lemg-records.key)"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
# Unmount leftover DMG volumes from a previous failed bundle
for m in /Volumes/LEMG*; do
  [ -d "$m" ] && hdiutil detach "$m" -force >/dev/null 2>&1 || true
done

if ! npx tauri build; then
  echo "WARN: tauri build failed (often DMG). Continuing if .app exists…"
fi

BUNDLE_DIR="src-tauri/target/release/bundle"
APP="$BUNDLE_DIR/macos/LEMG Records.app"
TAR_GZ="$BUNDLE_DIR/macos/LEMG Records.app.tar.gz"
SIG_FILE="$BUNDLE_DIR/macos/LEMG Records.app.tar.gz.sig"
DMG="$BUNDLE_DIR/dmg/LEMG Records_${VERSION}_aarch64.dmg"

if [ ! -d "$APP" ]; then
  echo "ERROR: $APP not found. Build failed."
  exit 1
fi

# Always rebuild updater archive from the current .app (never reuse a stale tar/sig).
# COPYFILE_DISABLE + xattr strip prevents macOS AppleDouble `._*` files that break Tauri unpack.
echo "▸ Creating updater archive…"
rm -f "$TAR_GZ" "$SIG_FILE"
xattr -cr "$APP" 2>/dev/null || true
(
  cd "$BUNDLE_DIR/macos"
  export COPYFILE_DISABLE=1
  if tar --help 2>&1 | grep -q no-mac-metadata; then
    tar --no-mac-metadata --no-xattrs -czf "LEMG Records.app.tar.gz" "LEMG Records.app"
  else
    tar -czf "LEMG Records.app.tar.gz" "LEMG Records.app"
  fi
)
# Fail fast if AppleDouble junk snuck in
if tar -tzf "$TAR_GZ" | grep -qE '(^|/)\._'; then
  echo "ERROR: updater archive contains AppleDouble files (._*). Aborting."
  tar -tzf "$TAR_GZ" | grep -E '(^|/)\._' | head -20
  exit 1
fi

echo "▸ Signing updater archive…"
npx tauri signer sign "$TAR_GZ" -p ""

if [ ! -f "$DMG" ]; then
  echo "▸ Creating DMG fallback…"
  mkdir -p "$BUNDLE_DIR/dmg"
  FALLBACK_DMG="$BUNDLE_DIR/dmg/LEMG.Records_${VERSION}_aarch64.dmg"
  hdiutil create -volname "LEMG Records" -srcfolder "$APP" -ov -format UDZO "$FALLBACK_DMG"
  DMG="$FALLBACK_DMG"
fi

if [ ! -f "$TAR_GZ" ] || [ ! -f "$SIG_FILE" ]; then
  echo "ERROR: Update artifacts not found. Build may have failed."
  exit 1
fi

# Read signature
SIG=$(cat "$SIG_FILE")
PUB_DATE=$(date -u +"%Y-%m-%dT%H:%M:%SZ")

# Generate latest.json (what the app checks) — write to a stable filename
# so `gh release` does not upload a random mktemp name.
LATEST_JSON="$ROOT/latest.json"
cat > "$LATEST_JSON" <<EOF
{
  "version": "${VERSION}",
  "notes": "LEMG Records v${VERSION} — Dropbox connect clarified; OAuth no longer requests invalid scopes.",
  "pub_date": "${PUB_DATE}",
  "platforms": {
    "darwin-aarch64": {
      "signature": "${SIG}",
      "url": "https://github.com/kxd21/lemg-records/releases/download/${TAG}/LEMG.Records.app.tar.gz"
    },
    "darwin-x86_64": {
      "signature": "${SIG}",
      "url": "https://github.com/kxd21/lemg-records/releases/download/${TAG}/LEMG.Records.app.tar.gz"
    }
  }
}
EOF

# Tag and push
echo ""
echo "▸ Tagging ${TAG}..."
git tag -f "$TAG"
git push origin main --tags --force

# Create GitHub Release and upload assets
echo ""
echo "▸ Creating GitHub Release ${TAG}..."
# Rename spaced filenames for clean GitHub download URLs
UPLOAD_TAR="$BUNDLE_DIR/macos/LEMG.Records.app.tar.gz"
UPLOAD_SIG="$BUNDLE_DIR/macos/LEMG.Records.app.tar.gz.sig"
UPLOAD_DMG="$BUNDLE_DIR/dmg/LEMG.Records_${VERSION}_aarch64.dmg"
cp "$TAR_GZ" "$UPLOAD_TAR"
cp "$SIG_FILE" "$UPLOAD_SIG"
if [ "$DMG" != "$UPLOAD_DMG" ]; then
  cp "$DMG" "$UPLOAD_DMG"
fi

if gh release view "$TAG" &>/dev/null; then
  gh release upload "$TAG" "$UPLOAD_TAR" "$UPLOAD_SIG" "$UPLOAD_DMG" "$LATEST_JSON" --clobber
else
  gh release create "$TAG" \
    --title "LEMG Records ${TAG}" \
    --notes "Dropbox: clearer connect steps; fixed OAuth when app permissions were incomplete. Paste App key + App secret, then click Connect Dropbox and Allow in the browser." \
    --latest \
    "$UPLOAD_TAR" \
    "$UPLOAD_SIG" \
    "$UPLOAD_DMG" \
    "$LATEST_JSON"
fi

rm -f "$LATEST_JSON"

echo ""
echo "═══════════════════════════════════════════"
echo "  ✓ Published LEMG Records ${TAG}"
echo ""
echo "  GitHub Release:"
echo "    https://github.com/kxd21/lemg-records/releases/tag/${TAG}"
echo ""
echo "  All running copies will auto-detect this"
echo "  update within a few seconds of opening."
echo "═══════════════════════════════════════════"
