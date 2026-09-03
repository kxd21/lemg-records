#!/bin/bash
# publish-update.sh — Build a signed release and generate the update manifest JSON.
#
# USAGE:
#   1. Bump the version in tauri.conf.json and package.json
#   2. Run: ./scripts/publish-update.sh
#   3. Upload the 3 files from dist/update/ to your hosting:
#      - LEMG Records.app.tar.gz     (the update bundle)
#      - LEMG Records.app.tar.gz.sig (the signature)
#      - update.json                  (the manifest — serve this at your endpoint)
#
# HOSTING OPTIONS:
#   - GitHub Releases: upload .tar.gz + .sig as release assets, use latest.json in repo
#   - Vercel/Netlify: static site with update.json
#   - S3/R2 bucket: upload all 3 files
#   - Any static file server

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

# Read version from tauri.conf.json
VERSION=$(grep '"version"' src-tauri/tauri.conf.json | head -1 | sed 's/.*: *"\(.*\)".*/\1/')
echo "Building LEMG Records v${VERSION}..."

# Ensure signing key exists
if [ ! -f ~/.tauri/lemg-records.key ]; then
  echo "ERROR: Signing key not found at ~/.tauri/lemg-records.key"
  echo "Generate one with: npx @tauri-apps/cli signer generate -w ~/.tauri/lemg-records.key --password ''"
  exit 1
fi

# Build with signing
export TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/lemg-records.key)"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
npx tauri build

# Collect artifacts
BUNDLE_DIR="src-tauri/target/release/bundle/macos"
DIST_DIR="dist/update"
mkdir -p "$DIST_DIR"

cp "$BUNDLE_DIR/LEMG Records.app.tar.gz" "$DIST_DIR/"
cp "$BUNDLE_DIR/LEMG Records.app.tar.gz.sig" "$DIST_DIR/"

# Read signature
SIG=$(cat "$BUNDLE_DIR/LEMG Records.app.tar.gz.sig")

# Generate update manifest
PUB_DATE=$(date -u +"%Y-%m-%dT%H:%M:%SZ")

cat > "$DIST_DIR/update.json" <<EOF
{
  "version": "${VERSION}",
  "notes": "LEMG Records v${VERSION}",
  "pub_date": "${PUB_DATE}",
  "platforms": {
    "darwin-aarch64": {
      "signature": "${SIG}",
      "url": "https://CHANGE-THIS-TO-YOUR-HOST/LEMG Records.app.tar.gz"
    },
    "darwin-x86_64": {
      "signature": "${SIG}",
      "url": "https://CHANGE-THIS-TO-YOUR-HOST/LEMG Records.app.tar.gz"
    }
  }
}
EOF

echo ""
echo "=== Update artifacts ready ==="
echo "  ${DIST_DIR}/LEMG Records.app.tar.gz"
echo "  ${DIST_DIR}/LEMG Records.app.tar.gz.sig"
echo "  ${DIST_DIR}/update.json"
echo ""
echo "Next steps:"
echo "  1. Edit dist/update/update.json — replace CHANGE-THIS-TO-YOUR-HOST with your actual URL"
echo "  2. Upload all 3 files to your hosting"
echo "  3. Make sure your endpoint returns update.json when the app checks"
echo ""
echo "Endpoint configured in tauri.conf.json:"
grep '"endpoints"' -A1 src-tauri/tauri.conf.json | tail -1 | xargs echo "  "
