//! The files of a job: a directory, or a `.tgz`/`.tar.gz`, `.tar` or
//! `.zip` archive read into memory. Paths inside archives are untrusted:
//! `..`, absolute paths, links and devices are refused, sizes are limited,
//! nothing is ever written to disk. Look-ups are case-insensitive and
//! accept files compressed one by one (`.Z`, `.gz`).

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::error::{OdbError, R};

/// Largest file inside a job, bytes (uncompressed).
pub const MAX_FILE: u64 = 1 << 30;
/// Largest total of all files of an archive, bytes.
pub const MAX_TOTAL: u64 = 4 << 30;
/// Most entries in an archive.
pub const MAX_ENTRIES: usize = 500_000;

#[derive(Debug, Clone)]
enum Entry {
    Mem(Arc<Vec<u8>>),
    Disk(PathBuf),
}

/// What a job was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Container {
    Directory,
    Tgz,
    Tar,
    Zip,
}

/// The files of a job, keyed by their lower-case path relative to the job
/// root (`/`-separated).
#[derive(Debug, Clone)]
pub struct Vfs {
    pub container: Container,
    /// Path inside the container of the job root ("" when at the top).
    pub root: String,
    files: BTreeMap<String, (String, Entry)>,
}

/// Normalises an archive path: `/` separators, no `.` parts; `None` for
/// paths that leave the root or are absolute.
pub fn clean_path(raw: &str) -> Option<String> {
    let s = raw.replace('\\', "/");
    if s.starts_with('/') || s.as_bytes().get(1) == Some(&b':') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for p in s.split('/') {
        match p {
            "" | "." => {}
            ".." => return None,
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

impl Vfs {
    /// Opens a job directory or archive.
    pub fn open(path: &Path) -> R<Vfs> {
        let meta = std::fs::symlink_metadata(path).map_err(|source| OdbError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let (container, raw) = if meta.is_dir() {
            (Container::Directory, read_dir(path)?)
        } else {
            let bytes = std::fs::read(path).map_err(|source| OdbError::Io {
                path: path.to_path_buf(),
                source,
            })?;
            Vfs::sniff(&bytes)?
        };
        Vfs::with_root(container, raw)
    }

    /// Reads an archive from bytes (tar, gzip-compressed tar or zip).
    pub fn from_bytes(bytes: &[u8]) -> R<Vfs> {
        let (c, raw) = Vfs::sniff(bytes)?;
        Vfs::with_root(c, raw)
    }

    fn sniff(bytes: &[u8]) -> R<(Container, Vec<(String, Entry)>)> {
        if bytes.starts_with(&[0x1f, 0x8b]) {
            let mut d = flate2::read::GzDecoder::new(bytes).take(MAX_TOTAL + 1);
            let mut tar = Vec::new();
            d.read_to_end(&mut tar)
                .map_err(|e| OdbError::Archive(format!("gzip: {e}")))?;
            if tar.len() as u64 > MAX_TOTAL {
                return Err(OdbError::Archive("archive expands beyond 4 GiB".into()));
            }
            Ok((Container::Tgz, read_tar(&tar)?))
        } else if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
            Ok((Container::Zip, read_zip(bytes)?))
        } else if bytes.len() >= 512
            && (&bytes[257..262] == b"ustar" || looks_like_tar_header(&bytes[..512]))
        {
            Ok((Container::Tar, read_tar(bytes)?))
        } else {
            Err(OdbError::NotAJob(
                "not a directory, .tgz, .tar or .zip".to_string(),
            ))
        }
    }

    /// Finds the job root (the shallowest folder with `matrix/matrix`) and
    /// keys the files relative to it.
    fn with_root(container: Container, raw: Vec<(String, Entry)>) -> R<Vfs> {
        let mut best: Option<String> = None;
        for (p, _) in &raw {
            let l = p.to_ascii_lowercase();
            let stem = strip_compression(&l);
            if stem == "matrix/matrix" || stem.ends_with("/matrix/matrix") {
                let root = &p[..p.len() - (l.len() - stem.len()) - "matrix/matrix".len()];
                let root = root.trim_end_matches('/').to_string();
                let key = |r: &str| {
                    (
                        if r.is_empty() {
                            0
                        } else {
                            r.matches('/').count() + 1
                        },
                        r.len(),
                    )
                };
                if best.as_ref().is_none_or(|b| key(&root) < key(b)) {
                    best = Some(root);
                }
            }
        }
        let Some(root) = best else {
            return Err(OdbError::NotAJob("no matrix/matrix file".into()));
        };
        let prefix = if root.is_empty() {
            String::new()
        } else {
            format!("{}/", root.to_ascii_lowercase())
        };
        let mut files = BTreeMap::new();
        for (p, e) in raw {
            let l = p.to_ascii_lowercase();
            let Some(rel) = l.strip_prefix(&prefix) else {
                continue;
            };
            let orig = p[p.len() - rel.len()..].to_string();
            if files.insert(rel.to_string(), (orig, e)).is_some() {
                return Err(OdbError::Archive(format!(
                    "two files differ only in case: {rel}"
                )));
            }
        }
        Ok(Vfs {
            container,
            root,
            files,
        })
    }

    /// Whether a file (or its compressed form) exists.
    pub fn exists(&self, rel: &str) -> bool {
        self.find(rel).is_some()
    }

    fn find(&self, rel: &str) -> Option<(&str, &Entry, bool)> {
        let l = rel.to_ascii_lowercase();
        for (suffix, compressed) in [("", false), (".z", true), (".gz", true)] {
            if let Some((orig, e)) = self.files.get(&format!("{l}{suffix}")) {
                return Some((orig, e, compressed));
            }
        }
        None
    }

    /// Reads a file, decompressing `.Z` and `.gz`; `None` if absent.
    pub fn read(&self, rel: &str) -> R<Option<Vec<u8>>> {
        let Some((orig, entry, _)) = self.find(rel) else {
            return Ok(None);
        };
        let raw: Vec<u8> = match entry {
            Entry::Mem(b) => b.as_ref().clone(),
            Entry::Disk(p) => {
                let m = std::fs::metadata(p).map_err(|source| OdbError::Io {
                    path: p.clone(),
                    source,
                })?;
                if m.len() > MAX_FILE {
                    return Err(OdbError::file(orig, "larger than 1 GiB"));
                }
                std::fs::read(p).map_err(|source| OdbError::Io {
                    path: p.clone(),
                    source,
                })?
            }
        };
        if crate::lzw::is_compressed(&raw) {
            return crate::lzw::decompress(&raw)
                .map(Some)
                .map_err(|e| OdbError::file(orig, e.to_string()));
        }
        if raw.starts_with(&[0x1f, 0x8b]) {
            let mut out = Vec::new();
            flate2::read::GzDecoder::new(raw.as_slice())
                .take(MAX_FILE + 1)
                .read_to_end(&mut out)
                .map_err(|e| OdbError::file(orig, format!("gzip: {e}")))?;
            if out.len() as u64 > MAX_FILE {
                return Err(OdbError::file(orig, "expands beyond 1 GiB"));
            }
            return Ok(Some(out));
        }
        Ok(Some(raw))
    }

    /// Reads a text file (ASCII, invalid bytes replaced).
    pub fn read_text(&self, rel: &str) -> R<Option<String>> {
        Ok(self
            .read(rel)?
            .map(|b| String::from_utf8_lossy(&b).into_owned()))
    }

    /// The original spelling of a path (for messages).
    pub fn display_name(&self, rel: &str) -> String {
        self.find(rel)
            .map_or_else(|| rel.to_string(), |(o, _, _)| o.to_string())
    }

    /// Names of the folders directly under `dir` (original spelling).
    pub fn subdirs(&self, dir: &str) -> Vec<String> {
        let prefix = format!("{}/", dir.to_ascii_lowercase().trim_end_matches('/'));
        let mut out: Vec<String> = Vec::new();
        for (k, (orig, _)) in &self.files {
            if let Some(rest) = k.strip_prefix(&prefix) {
                if let Some(i) = rest.find('/') {
                    let name = &orig[orig.len() - rest.len()..][..i];
                    if !out.iter().any(|x| x.eq_ignore_ascii_case(name)) {
                        out.push(name.to_string());
                    }
                }
            }
        }
        out
    }

    /// All file paths (lower case), for summaries.
    pub fn paths(&self) -> impl Iterator<Item = &String> {
        self.files.keys()
    }

    /// Fingerprint: blake3 over sorted relative paths, sizes and contents
    /// (directories), or of the archive bytes for archives (computed by the
    /// caller from the file).
    pub fn fingerprint_dir(path: &Path) -> R<[u8; 32]> {
        let raw = read_dir(path)?;
        let mut h = blake3::Hasher::new();
        for (p, e) in raw {
            h.update(p.as_bytes());
            h.update(&[0]);
            if let Entry::Disk(d) = e {
                let b = std::fs::read(&d).map_err(|source| OdbError::Io { path: d, source })?;
                h.update(&(b.len() as u64).to_le_bytes());
                h.update(&b);
            }
        }
        Ok(*h.finalize().as_bytes())
    }
}

fn strip_compression(l: &str) -> &str {
    l.strip_suffix(".z")
        .or_else(|| l.strip_suffix(".gz"))
        .unwrap_or(l)
}

fn read_dir(root: &Path) -> R<Vec<(String, Entry)>> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let rd = std::fs::read_dir(&dir).map_err(|source| OdbError::Io {
            path: dir.clone(),
            source,
        })?;
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            let ft = match e.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            // Links are not followed (a job folder never needs them).
            if ft.is_symlink() {
                continue;
            }
            let r = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if ft.is_dir() {
                stack.push((e.path(), r));
            } else if ft.is_file() {
                out.push((r, Entry::Disk(e.path())));
                if out.len() > MAX_ENTRIES {
                    return Err(OdbError::Archive("more than 500000 files".into()));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn looks_like_tar_header(h: &[u8]) -> bool {
    // Old tar: checksum field must match.
    let stored = parse_octal(&h[148..156]);
    let mut sum: u64 = 0;
    for (i, b) in h.iter().enumerate() {
        sum += if (148..156).contains(&i) {
            32
        } else {
            u64::from(*b)
        };
    }
    stored == Some(sum)
}

fn parse_octal(f: &[u8]) -> Option<u64> {
    let s: String = f
        .iter()
        .take_while(|b| **b != 0)
        .map(|b| *b as char)
        .collect();
    let t = s.trim();
    if t.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(t, 8).ok()
}

fn tar_size(f: &[u8]) -> Option<u64> {
    if f[0] & 0x80 != 0 {
        // GNU base-256.
        let mut v: u64 = 0;
        for b in &f[1..] {
            v = v.checked_mul(256)?.checked_add(u64::from(*b))?;
        }
        Some(v)
    } else {
        parse_octal(f)
    }
}

fn cstr(f: &[u8]) -> String {
    String::from_utf8_lossy(&f[..f.iter().position(|b| *b == 0).unwrap_or(f.len())]).into_owned()
}

/// Regular files of a tar archive (ustar, GNU long names, pax paths).
fn read_tar(data: &[u8]) -> R<Vec<(String, Entry)>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut long_name: Option<String> = None;
    let mut total: u64 = 0;
    while pos + 512 <= data.len() {
        let h = &data[pos..pos + 512];
        if h.iter().all(|b| *b == 0) {
            break;
        }
        let size = tar_size(&h[124..136])
            .ok_or_else(|| OdbError::Archive(format!("tar: bad size at byte {pos}")))?;
        let start = pos + 512;
        let end = start
            .checked_add(
                usize::try_from(size)
                    .map_err(|_| OdbError::Archive("tar: entry too large".into()))?,
            )
            .filter(|e| *e <= data.len())
            .ok_or_else(|| OdbError::Archive(format!("tar: entry at byte {pos} is truncated")))?;
        let kind = h[156];
        let mut name = cstr(&h[0..100]);
        if &h[257..262] == b"ustar" {
            let prefix = cstr(&h[345..500]);
            if !prefix.is_empty() {
                name = format!("{prefix}/{name}");
            }
        }
        if let Some(l) = long_name.take() {
            name = l;
        }
        match kind {
            b'L' => long_name = Some(cstr(&data[start..end])),
            b'x' => {
                // pax: take `path=`.
                let text = String::from_utf8_lossy(&data[start..end]);
                for rec in text.lines() {
                    if let Some(i) = rec.find(" path=") {
                        long_name = Some(rec[i + 6..].to_string());
                    }
                }
            }
            b'0' | 0 | b'7' => {
                if size > MAX_FILE {
                    return Err(OdbError::Archive(format!(
                        "tar: {name} is larger than 1 GiB"
                    )));
                }
                total += size;
                if total > MAX_TOTAL {
                    return Err(OdbError::Archive("tar: more than 4 GiB of files".into()));
                }
                if let Some(clean) = clean_path(&name) {
                    out.push((clean, Entry::Mem(Arc::new(data[start..end].to_vec()))));
                }
                if out.len() > MAX_ENTRIES {
                    return Err(OdbError::Archive("tar: more than 500000 files".into()));
                }
            }
            // Directories, links, devices, globals: ignored.
            _ => {}
        }
        pos = start + (size as usize).div_ceil(512) * 512;
    }
    Ok(out)
}

fn u16le(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]))
}

fn u32le(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(i)?,
        *b.get(i + 1)?,
        *b.get(i + 2)?,
        *b.get(i + 3)?,
    ]))
}

/// Files of a zip archive (stored and deflated entries; no zip64, no
/// encryption).
fn read_zip(data: &[u8]) -> R<Vec<(String, Entry)>> {
    let bad = |m: &str| OdbError::Archive(format!("zip: {m}"));
    // End of central directory: search the last 64 KiB + 22 bytes.
    let from = data.len().saturating_sub(65_557);
    let eocd = (from..data.len().saturating_sub(21))
        .rev()
        .find(|&i| data[i..].starts_with(b"PK\x05\x06"))
        .ok_or_else(|| bad("no end of central directory"))?;
    let n = u16le(data, eocd + 10).ok_or_else(|| bad("truncated"))? as usize;
    let mut cd = u32le(data, eocd + 16).ok_or_else(|| bad("truncated"))? as usize;
    if n == 0xffff || cd == 0xffff_ffff {
        return Err(bad("zip64 archives are not supported"));
    }
    let mut out = Vec::new();
    let mut total: u64 = 0;
    for _ in 0..n {
        if !data.get(cd..).is_some_and(|d| d.starts_with(b"PK\x01\x02")) {
            return Err(bad("bad central directory"));
        }
        let flags = u16le(data, cd + 8).ok_or_else(|| bad("truncated"))?;
        let method = u16le(data, cd + 10).ok_or_else(|| bad("truncated"))?;
        let csize = u32le(data, cd + 20).ok_or_else(|| bad("truncated"))? as usize;
        let usize_ = u32le(data, cd + 24).ok_or_else(|| bad("truncated"))? as u64;
        let nlen = u16le(data, cd + 28).ok_or_else(|| bad("truncated"))? as usize;
        let xlen = u16le(data, cd + 30).ok_or_else(|| bad("truncated"))? as usize;
        let clen = u16le(data, cd + 32).ok_or_else(|| bad("truncated"))? as usize;
        let attr = u32le(data, cd + 38).ok_or_else(|| bad("truncated"))?;
        let local = u32le(data, cd + 42).ok_or_else(|| bad("truncated"))? as usize;
        let name = data
            .get(cd + 46..cd + 46 + nlen)
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .ok_or_else(|| bad("truncated name"))?;
        cd += 46 + nlen + xlen + clen;
        if name.ends_with('/') || name.ends_with('\\') {
            continue;
        }
        // Unix symlinks (mode 0o120000 in the high attribute bits).
        if (attr >> 16) & 0o170000 == 0o120000 {
            continue;
        }
        if flags & 1 != 0 {
            return Err(bad(&format!("{name} is encrypted")));
        }
        if usize_ > MAX_FILE {
            return Err(bad(&format!("{name} is larger than 1 GiB")));
        }
        total += usize_;
        if total > MAX_TOTAL {
            return Err(bad("more than 4 GiB of files"));
        }
        if !data
            .get(local..)
            .is_some_and(|d| d.starts_with(b"PK\x03\x04"))
        {
            return Err(bad(&format!("{name}: bad local header")));
        }
        let lnlen = u16le(data, local + 26).ok_or_else(|| bad("truncated"))? as usize;
        let lxlen = u16le(data, local + 28).ok_or_else(|| bad("truncated"))? as usize;
        let start = local + 30 + lnlen + lxlen;
        let raw = data
            .get(start..start + csize)
            .ok_or_else(|| bad(&format!("{name} is truncated")))?;
        let bytes = match method {
            0 => raw.to_vec(),
            8 => {
                let mut o = Vec::with_capacity(usize_ as usize);
                flate2::read::DeflateDecoder::new(raw)
                    .take(MAX_FILE + 1)
                    .read_to_end(&mut o)
                    .map_err(|e| bad(&format!("{name}: {e}")))?;
                o
            }
            m => {
                return Err(bad(&format!(
                    "{name}: compression method {m} not supported"
                )))
            }
        };
        if let Some(clean) = clean_path(&name) {
            out.push((clean, Entry::Mem(Arc::new(bytes))));
        }
        if out.len() > MAX_ENTRIES {
            return Err(bad("more than 500000 files"));
        }
    }
    Ok(out)
}

/// Builders of archives for tests (tar and zip writers, store/deflate).
#[cfg(test)]
pub(crate) mod build {
    use std::io::Write;

    pub fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, data) in files {
            let mut h = [0u8; 512];
            h[..name.len().min(100)].copy_from_slice(&name.as_bytes()[..name.len().min(100)]);
            let mode = b"0000644\0";
            h[100..108].copy_from_slice(mode);
            h[108..116].copy_from_slice(b"0000000\0");
            h[116..124].copy_from_slice(b"0000000\0");
            let size = format!("{:011o}\0", data.len());
            h[124..136].copy_from_slice(size.as_bytes());
            h[136..148].copy_from_slice(b"00000000000\0");
            h[156] = b'0';
            h[257..263].copy_from_slice(b"ustar\0");
            h[263..265].copy_from_slice(b"00");
            for b in &mut h[148..156] {
                *b = b' ';
            }
            let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
            let cs = format!("{sum:06o}\0 ");
            h[148..156].copy_from_slice(cs.as_bytes());
            out.extend_from_slice(&h);
            out.extend_from_slice(data);
            out.resize(out.len().div_ceil(512) * 512, 0);
        }
        out.resize(out.len() + 1024, 0);
        out
    }

    pub fn tgz(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(&tar(files)).unwrap();
        e.finish().unwrap()
    }

    pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in files {
            let mut e =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(data).unwrap();
            let comp = e.finish().unwrap();
            let crc = 0u32;
            let off = out.len() as u32;
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&8u16.to_le_bytes());
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&comp);
            central.extend_from_slice(b"PK\x01\x02");
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&8u16.to_le_bytes());
            central.extend_from_slice(&[0; 4]);
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 12]);
            central.extend_from_slice(&off.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_paths_refuse_escapes() {
        assert_eq!(clean_path("a/./b\\c").as_deref(), Some("a/b/c"));
        assert_eq!(clean_path("../x"), None);
        assert_eq!(clean_path("a/../../x"), None);
        assert_eq!(clean_path("/etc/passwd"), None);
        assert_eq!(clean_path("C:\\Windows"), None);
        assert_eq!(clean_path(""), None);
    }

    #[test]
    fn archives_with_and_without_a_job_folder() {
        let files: &[(&str, &[u8])] = &[
            ("job/matrix/matrix", b"STEP {\nCOL=1\nNAME=PCB\n}\n"),
            ("job/misc/info", b"UNITS=MM\n"),
            ("job/steps/PCB/layers/Top/Features", b"UNITS=MM\n"),
        ];
        for bytes in [build::tgz(files), build::tar(files), build::zip(files)] {
            let v = Vfs::from_bytes(&bytes).unwrap();
            assert_eq!(v.root, "job");
            assert!(v.exists("matrix/matrix"));
            // Case-insensitive, original spelling kept.
            assert!(v.exists("steps/pcb/layers/top/features"));
            assert_eq!(v.subdirs("steps"), vec!["PCB"]);
            assert_eq!(v.subdirs("steps/pcb/layers"), vec!["Top"]);
        }
        let top: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(n, d)| (n.strip_prefix("job/").unwrap(), *d))
            .collect();
        let v = Vfs::from_bytes(&build::zip(&top)).unwrap();
        assert_eq!(v.root, "");
        assert!(v.exists("misc/info"));
    }

    #[test]
    fn hostile_entries_are_dropped_or_refused() {
        let files: &[(&str, &[u8])] = &[("../evil", b"x"), ("/abs", b"x"), ("matrix/matrix", b"x")];
        let v = Vfs::from_bytes(&build::tar(files)).unwrap();
        assert_eq!(v.paths().count(), 1);
        let dup: &[(&str, &[u8])] = &[("matrix/matrix", b"x"), ("MATRIX/Matrix", b"y")];
        assert!(Vfs::from_bytes(&build::zip(dup)).is_err());
        assert!(Vfs::from_bytes(b"hello").is_err());
        assert!(Vfs::from_bytes(&build::zip(&[("a/b", b"x")])).is_err());
    }

    #[test]
    fn compressed_members_are_read() {
        let z = crate::lzw::compress(b"UNITS=MM\nX=1\n");
        let files: &[(&str, &[u8])] = &[("matrix/matrix", b"x"), ("misc/info.Z", &z)];
        let v = Vfs::from_bytes(&build::tgz(files)).unwrap();
        assert_eq!(
            v.read_text("misc/info").unwrap().unwrap(),
            "UNITS=MM\nX=1\n"
        );
        assert_eq!(v.display_name("misc/info"), "misc/info.Z");
    }

    #[test]
    fn directory_jobs() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("Matrix")).unwrap();
        std::fs::write(d.path().join("Matrix/MATRIX"), b"x").unwrap();
        std::fs::create_dir_all(d.path().join("misc")).unwrap();
        std::fs::write(d.path().join("misc/info"), b"UNITS=INCH").unwrap();
        let v = Vfs::open(d.path()).unwrap();
        assert_eq!(v.container, Container::Directory);
        assert_eq!(v.read_text("MISC/INFO").unwrap().unwrap(), "UNITS=INCH");
        let a = Vfs::fingerprint_dir(d.path()).unwrap();
        std::fs::write(d.path().join("misc/info"), b"UNITS=MM").unwrap();
        assert_ne!(a, Vfs::fingerprint_dir(d.path()).unwrap());
    }
}
