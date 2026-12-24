# LEMG Records

Drop a show, check how it was sorted, and it goes to LEMG's Dropbox in the right folder. Then copy one link for the client.

**Prove it or ask.** The app reads the drive and never changes it, never replaces a file in Dropbox, and never says a drive is safe to erase.

## Using it

1. Open **LEMG Records**. The first time on each Mac, press **Connect Dropbox**, sign in with your LEMG account and press **Allow**.
2. Drop a show folder, a whole drive or loose recordings on the window.
3. Look over the result. The app asks about anything it can't tell, like which camera an unlabeled file is.
4. Press **Upload to Dropbox**. You can close the app, lose the internet or unplug the drive. It carries on from where it stopped.
5. Press **Get client link**, then **Copy**.

```
LEMG - Event Records/2026/Q4(OCT - DEC)/20261119-20_Client_Show/
├── Day 1 - Thu Nov 19/
│   ├── 01 Opening Remarks.mp4            ← program
│   ├── 02 Investor Panel.mp4
│   └── Camera Angles/
│       └── 01 Opening Remarks/
│           ├── 01 Opening Remarks - CAM 1.mp4
│           └── 01 Opening Remarks - Slides.mp4
└── Day 2 - Fri Nov 20/ …
```

- A one-day show skips the day folder.
- An existing quarter folder is used however it's spelled.
- Recordings that are damaged, black, exact copies, very short or left rolling over several sessions stay on the drive, with the reason. You can still include most of them.
- If a coworker already started the same show, the app asks whether to add to it.
- The client link lets anyone who has it watch and download, and lets nobody change anything.

## Installing it on a Mac

Works on macOS 12 and later, Apple silicon and Intel.

1. Open the `.dmg` and drag **LEMG Records** to **Applications**.
2. Open it. macOS says it can't check the app, because it isn't registered with Apple. Press **Done**.
3. Open **System Settings → Privacy & Security**, scroll down, and press **Open Anyway** next to LEMG Records. Confirm with your password. This happens once for each new version.
4. If macOS asks to let the app read a removable drive, press **Allow**.

Joining Apple's Developer Program and notarizing the build removes steps 2 and 3.

The `.dmg` is made by the **Mac app** workflow on GitHub: open its latest run and download **LEMG Records for Mac**. Somebody sets up Dropbox once first: see [docs/dropbox-setup.md](docs/dropbox-setup.md).

FFmpeg is optional. With `brew install ffmpeg` the app can also spot black cameras and make 1080p copies of recordings that clients may not be able to open.

## Trying it without LEMG's Dropbox

```bash
cd crates/show-drop
cargo test                      # sorting and uploading, against a stand-in Dropbox
cargo run --example stand_in    # the same stand-in, to use with the app by hand
```

---

# NAS tools

The older flow, behind **NAS tools** in the app: transcodes an SSD to 1080p, then delivers to a mounted NAS and to a Dropbox folder template.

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
- A Dropbox app key if you want cloud delivery (OAuth PKCE, no app secret anywhere)

## Configure

Open **Settings** in the app:

- **NAS root** — mounted SMB path such as `/Volumes/Shows`, then **Test NAS** (checks mount + write + free space)
- **Dropbox app key** — see [docs/dropbox-setup.md](docs/dropbox-setup.md). Sign-ins are kept in the macOS Keychain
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
