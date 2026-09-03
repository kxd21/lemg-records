# LEMG Records

Post-show media ingest for LEMG. This product is **not** Groundplan.

Technicians plug in a recording SSD. LEMG Records detects the volume, attaches media to a **show** (create new or add to existing), scans read-only, lets the technician classify every recording, transcodes 1080p H.264 copies into local staging, verifies them, then delivers to a mounted NAS and Dropbox.

**Automate what we can prove. Ask the technician when we cannot.**

Transcode complete is not backup verified. The app will never say an SSD is safe to erase.

## Core model

Shows own structure. SSDs do not.

```
Show
├── Days → Rooms → Sessions → Recordings → Segments
└── Ingests (SSD 01, SSD 02, …)   ← provenance only
```

- **Live today:** Show → Day → Room → Session → Recording (segments are written at analyze; Track table exists but is unused)
- An SSD / ingest must never own a session
- A recording belongs to a session
- An ingest only records where the media arrived from

Multi-day conferences use **Create new show** once, then **Add media to existing show** for later SSDs (Day 2 mainstage, Breakout A, etc.).

### Ops-trust (verified in code)

| Capability | Status |
|---|---|
| Output health (CONTAINER→STRUCTURE→DECODE→INTEGRITY) | Live |
| Source health during analyze | Live (fatal decode aborts) |
| Interlace detect + yadif | Live |
| Audio `stereo` / `preserve` channel count | Live (config; default stereo) |
| Disk reserve (estimate + headroom + 100GB) | Live |
| Dropbox post-upload size + `content_hash` | Live |
| NAS hash-idempotent copy (no silent `_002`) | Live |
| Stable output stem on retry (no `_002`) | Live |
| SSD remount by Volume UUID | Live |
| Crash recovery (`recover_interrupted`) | Live |
| Sleep prevention (`caffeinate`) while jobs active | Live |
| Fingerprint duplicate warning | Live |
| Classification confidence + evidence on Review | Live |
| Room expected-role templates + Show Health missing slots | Live (room-level only) |
| Tracks / schedule import / waive+audit log / device_assignments | Not live |
| SAR/DAR/color preserve / staging cleanup / battery warn / concurrent workers | Not live |

Database: `~/Library/Application Support/com.lemg.records/lemg-records.db`
## Requirements

- macOS (Windows later)
- Rust (`rustup`)
- Node.js 20+
- FFmpeg and ffprobe (`brew install ffmpeg`)
- A Dropbox app key if you want cloud delivery (OAuth PKCE, no app secret in the repo)

## Install on this Mac / other Macs

Build a release `.app` and `.dmg`:

```bash
npm run build:mac
```

Outputs:

- `src-tauri/target/release/bundle/macos/LEMG Records.app`
- `src-tauri/target/release/bundle/dmg/LEMG Records_0.1.0_aarch64.dmg`
- Shareable copies under `Release/` (do not use a folder named `Dist` — macOS treats it the same as Vite’s `dist`)

**This Mac:** installed at `/Applications/LEMG Records.app`.

**Other Macs:** share `Release/LEMG Records_0.1.0_aarch64.dmg`. Open the DMG → drag to Applications → first launch with **right-click → Open** (unsigned build). Every Mac also needs FFmpeg:

```bash
brew install ffmpeg
```

Apple Silicon only for this DMG. Rebuild on Intel hardware for Intel Macs.

## Configure

Open **Settings** in the app:

- **NAS root** — mounted SMB path such as `/Volumes/Shows`, then **Test NAS** (checks mount + write + free space)
- **Dropbox app key** — create a Dropbox app with Scoped access, register redirect URI exactly:
  `http://127.0.0.1:53682/oauth`
  then **Connect Dropbox** (tokens stored in macOS Keychain)
- **Staging folder** — prefer a dedicated media volume
- Filename and folder templates

NAS and Dropbox are independent: Dropbox can wait offline while NAS is already delivered. Delivery continues from verified staging even if the source SSD is ejected.

## MVP workflow

1. Connect SSD (choose folders if the drive holds more than one show)
2. Create new show **or** add media to an existing show (start date + end date)
3. Scan + metadata + **source-health** sample + recorder hints
4. Technician assigns CAM 1–12 / GFX / ISO / PGM / Audio / custom
5. Space gate: estimate + headroom% + **100GB reserve**
6. 1080p transcode to `.partial` (VideoToolbox → libx264; yadif if interlaced)
7. Verify separately: CONTAINER → STRUCTURE → DECODE → INTEGRITY, then rename to `.mp4`
8. NAS copy with **full checksum** vs staging (same-hash resume; wrong-hash refuses)
9. Dropbox chunked upload + remote size/`content_hash` verify
10. Show health / missing-slot reconciliation across SSDs
11. Restart-safe job status; SSD remount by Volume UUID; sleep held while jobs run

## Source protection boundary

“Read-only” is not a promise. Every application write passes `SourceGuard::assert_not_write_target` after path canonicalization (symlinks resolved, case-insensitive volume identity).

If staging, FFmpeg output, thumbnails, proxies, manifests, logs, SQLite, `.partial` files, or NAS destinations resolve inside the source volume root, the backend refuses with:

> Absolutely not.

`/Volumes/Shows` vs `/Volumes/SHOWS` (and symlink aliases) are treated as the same volume when they resolve together.

## Delivery independence

| Destination | Status |
|---|---|
| NAS | Delivered / Waiting / Failed |
| Dropbox | Delivered / Waiting / Retrying |

Dropbox can wait offline while NAS is already green. When connectivity returns, Dropbox resumes from verified staging — no retranscode, no SSD required.
