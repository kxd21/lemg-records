//! Reads length, picture size, codec and recording time straight out of an
//! MP4/MOV file, so a coworker's Mac needs nothing else installed. Also spots
//! the two common kinds of broken recording: cut short, and never finished.
use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Probe {
    /// `true` when the file's own index was read and agrees with its size.
    pub readable: bool,
    /// Plain-words reason the file cannot be played. `None` = nothing found.
    pub problem: Option<String>,
    pub duration_ms: Option<i64>,
    pub created: Option<DateTime<Utc>>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Four-character codec tag, e.g. `avc1`, `hvc1`, `apcn`.
    pub video_codec: Option<String>,
    pub has_audio: bool,
}

struct Atom {
    kind: [u8; 4],
    body: u64,
    end: u64,
}

fn atom_at(f: &mut File, at: u64, limit: u64) -> std::io::Result<Option<Atom>> {
    if at + 8 > limit {
        return Ok(None);
    }
    f.seek(SeekFrom::Start(at))?;
    let mut head = [0u8; 8];
    f.read_exact(&mut head)?;
    let mut size = u32::from_be_bytes(head[..4].try_into().unwrap()) as u64;
    let kind: [u8; 4] = head[4..].try_into().unwrap();
    let mut body = at + 8;
    if size == 1 {
        let mut big = [0u8; 8];
        f.read_exact(&mut big)?;
        size = u64::from_be_bytes(big);
        body += 8;
    } else if size == 0 {
        size = limit - at;
    }
    if size < body - at {
        return Ok(None);
    }
    Ok(Some(Atom { kind, body, end: at.saturating_add(size) }))
}

fn children(f: &mut File, from: u64, to: u64) -> std::io::Result<Vec<Atom>> {
    let mut out = Vec::new();
    let mut at = from;
    while let Some(a) = atom_at(f, at, to)? {
        at = a.end;
        out.push(a);
        if out.len() > 10_000 {
            break;
        }
    }
    Ok(out)
}

fn read_at(f: &mut File, at: u64, len: usize) -> std::io::Result<Vec<u8>> {
    let mut b = vec![0u8; len];
    f.seek(SeekFrom::Start(at))?;
    f.read_exact(&mut b)?;
    Ok(b)
}

fn be32(b: &[u8], at: usize) -> u64 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap()) as u64
}

fn be64(b: &[u8], at: usize) -> u64 {
    u64::from_be_bytes(b[at..at + 8].try_into().unwrap())
}

pub fn is_quicktime(path: &Path) -> bool {
    matches!(ext(path).as_str(), "mp4" | "mov" | "m4v" | "m4a")
}

pub fn ext(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

pub fn probe(path: &Path) -> std::io::Result<Probe> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let mut p = Probe::default();
    if size == 0 {
        p.problem = Some("The file is empty (0 bytes)".into());
        return Ok(p);
    }
    if !is_quicktime(path) {
        // Other formats are passed through; ffprobe fills these in when present.
        let mut b = [0u8; 1];
        f.read_exact(&mut b)?;
        return Ok(p);
    }
    match quicktime(&mut f, size, &mut p) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
            p.problem.get_or_insert("The file is cut short, so it won't play to the end".into());
        }
        Err(e) => return Err(e),
    }
    p.readable = p.problem.is_none();
    Ok(p)
}

fn quicktime(f: &mut File, size: u64, p: &mut Probe) -> std::io::Result<()> {
    let top = children(f, 0, size)?;
    let known = top.first().map(|a| matches!(&a.kind, b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip" | b"pnot"));
    if known != Some(true) {
        p.problem = Some("This isn't a readable video file, whatever its name says".into());
        return Ok(());
    }
    let cut = top.iter().any(|a| a.end > size);
    let Some(moov) = top.iter().find(|a| &a.kind == b"moov") else {
        p.problem = Some(if cut {
            "The file is cut short, and the part that lets it play is missing".into()
        } else {
            "The recorder never finished this file, so it won't play".into()
        });
        return Ok(());
    };
    if cut {
        p.problem = Some("The file is cut short, so it won't play to the end".into());
    }
    let (from, to) = (moov.body, moov.end.min(size));
    for a in children(f, from, to)? {
        match &a.kind {
            b"mvhd" => {
                let b = read_at(f, a.body, 32.min((a.end - a.body) as usize))?;
                let (created, scale, dur) = if b[0] == 1 && b.len() >= 32 {
                    (be64(&b, 4), be32(&b, 20), be64(&b, 24))
                } else {
                    (be32(&b, 4), be32(&b, 12), be32(&b, 16))
                };
                if scale > 0 {
                    p.duration_ms = Some((dur as u128 * 1000 / scale as u128) as i64);
                }
                // Seconds since 1904-01-01 UTC.
                let unix = created as i64 - 2_082_844_800;
                if created > 0 {
                    p.created = Utc.timestamp_opt(unix, 0).single();
                }
            }
            b"trak" => track(f, &a, p)?,
            _ => {}
        }
    }
    if p.duration_ms.unwrap_or(0) == 0 && p.problem.is_none() {
        let fragmented = top.iter().any(|a| &a.kind == b"moof");
        if !fragmented {
            p.problem = Some("The file has no recording in it (0 seconds long)".into());
        }
    }
    Ok(())
}

fn find(f: &mut File, a: &Atom, path: &[&[u8; 4]]) -> std::io::Result<Option<Atom>> {
    let mut here = Atom { kind: a.kind, body: a.body, end: a.end };
    for want in path {
        match children(f, here.body, here.end)?.into_iter().find(|c| &c.kind == *want) {
            Some(c) => here = c,
            None => return Ok(None),
        }
    }
    Ok(Some(here))
}

fn track(f: &mut File, trak: &Atom, p: &mut Probe) -> std::io::Result<()> {
    let Some(hdlr) = find(f, trak, &[b"mdia", b"hdlr"])? else { return Ok(()) };
    let h = read_at(f, hdlr.body, 12)?;
    match &h[8..12] {
        b"soun" => p.has_audio = true,
        b"vide" if p.video_codec.is_none() => {
            if let Some(stsd) = find(f, trak, &[b"mdia", b"minf", b"stbl", b"stsd"])? {
                let b = read_at(f, stsd.body, 48)?;
                p.video_codec = Some(String::from_utf8_lossy(&b[12..16]).trim().to_string());
                p.width = Some(u16::from_be_bytes([b[40], b[41]]) as u32);
                p.height = Some(u16::from_be_bytes([b[42], b[43]]) as u32);
            }
        }
        _ => {}
    }
    Ok(())
}
