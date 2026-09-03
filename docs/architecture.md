# LEMG Records architecture

Greenfield macOS-first Tauri 2 app. Separate from Groundplan.

## Layout

- `src/` React UI (Home, Detect, Show, Analyze, Review, Process/Deliver, Complete, Settings)
- `src-tauri/src/` Rust core
  - `guard` — source volume is read-only
  - `services` — drive monitor, scanner, ffprobe, naming, ffmpeg spawn
  - `recorders` — AJA / ATEM / HyperDeck / generic adapters (hints only)
  - `pipeline` — queue, transcode, verify, manifest
  - `delivery` — NAS copy, Dropbox PKCE + session upload
  - `db` — SQLite job database

## Pipeline

Source SSD (read) → analyze → technician review → staging transcode → verify → NAS ∥ Dropbox

SSD is required through transcode. After every output verifies, the tech may eject. Delivery never reads the SSD.

## Status language

Detected, Analyzing, Needs Review, Queued, Transcoding, Verifying, Waiting for NAS, Copying to NAS, Waiting for Dropbox, Uploading, Delivered, Failed, Paused.

A recording is delivered only when transcode, verify, NAS, and Dropbox all succeed.

## FFmpeg

Runtime lookup: Settings path, bundled `src-tauri/resources`, Homebrew, PATH. Pin a vendor binary for production builds.
