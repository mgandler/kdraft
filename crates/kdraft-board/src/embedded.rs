//! Files carried inside a `.kicad_pcb` (KiCad 9 and newer):
//! `(embedded_files (file (name "a.kicad_wks") (type worksheet) (data
//! |<base64>|) (checksum "...")))`.
//!
//! The payload is the file zstd-compressed and then base64 encoded, the
//! base64 written in 76-column lines between `|` markers. kdraft keeps
//! the encoded payload as it was read and decodes on demand, so a board
//! with a 20 MB embedded model opens as quickly as one without.
//!
//! The checksum KiCad writes is a 128-bit MurmurHash3 of the decompressed
//! bytes; kdraft stores it but does not check it.

use std::io::Read;
use std::sync::{Arc, Mutex};

use serde::Serialize;

/// Largest decompressed embedded file kdraft will produce, bytes.
/// (KiCad's own limit is 1 GB.)
pub const MAX_EMBEDDED_BYTES: usize = 256 * 1024 * 1024;

/// What an embedded file is for, as KiCad's `(type ...)` says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EmbeddedKind {
    Worksheet,
    Model,
    Font,
    Datasheet,
    /// `other`, or a type this version of kdraft does not know (the word
    /// as written).
    Other(String),
}

impl EmbeddedKind {
    pub fn from_word(s: &str) -> EmbeddedKind {
        match s {
            "worksheet" => EmbeddedKind::Worksheet,
            "model" => EmbeddedKind::Model,
            "font" => EmbeddedKind::Font,
            "datasheet" => EmbeddedKind::Datasheet,
            s => EmbeddedKind::Other(s.to_string()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            EmbeddedKind::Worksheet => "worksheet",
            EmbeddedKind::Model => "model",
            EmbeddedKind::Font => "font",
            EmbeddedKind::Datasheet => "datasheet",
            EmbeddedKind::Other(s) => s,
        }
    }
}

/// What decoding a payload gave: the bytes, or why not.
type Decoded = Result<Arc<Vec<u8>>, String>;

/// One embedded file: its name, what it is for, and the payload as the
/// board file carried it.
#[derive(Debug, Clone, Serialize)]
pub struct EmbeddedFile {
    pub name: String,
    pub kind: EmbeddedKind,
    /// The checksum as written (MurmurHash3-128, hex); not checked.
    pub checksum: Option<String>,
    /// Base64 of the zstd-compressed contents, without the `|` markers
    /// and line breaks.
    #[serde(skip)]
    payload: Arc<str>,
    /// Size of the payload as stored, bytes of base64.
    pub stored_bytes: usize,
    /// The decoded contents, once asked for.
    #[serde(skip)]
    decoded: Arc<Mutex<Option<Decoded>>>,
}

/// Two files are the same when they would decode to the same bytes; the
/// decode cache is not part of the value.
impl PartialEq for EmbeddedFile {
    fn eq(&self, o: &EmbeddedFile) -> bool {
        self.name == o.name
            && self.kind == o.kind
            && self.checksum == o.checksum
            && self.payload == o.payload
    }
}

impl EmbeddedFile {
    /// An embedded file from its parts (`payload`: base64 of the
    /// zstd-compressed contents).
    pub fn new(
        name: String,
        kind: EmbeddedKind,
        checksum: Option<String>,
        payload: String,
    ) -> EmbeddedFile {
        EmbeddedFile {
            name,
            kind,
            checksum,
            stored_bytes: payload.len(),
            payload: payload.into(),
            decoded: Arc::new(Mutex::new(None)),
        }
    }

    /// The decoded contents (base64 decoded, then zstd decompressed).
    /// Decoded once and kept; the error says what is wrong with the file.
    pub fn bytes(&self) -> Result<Arc<Vec<u8>>, String> {
        if let Ok(mut g) = self.decoded.lock() {
            if let Some(r) = g.as_ref() {
                return r.clone();
            }
            let r = decode(&self.payload).map(Arc::new);
            *g = Some(r.clone());
            return r;
        }
        decode(&self.payload).map(Arc::new)
    }

    /// The decompressed size the payload's zstd header states, without
    /// decoding the data (`None` when the header does not say or cannot
    /// be read).
    pub fn stated_size(&self) -> Option<u64> {
        let z = base64_decode(&self.payload).ok()?;
        let mut dec = ruzstd::decoding::FrameDecoder::new();
        dec.init(z.as_slice()).ok()?;
        // 0 means the header does not state a size.
        Some(dec.content_size()).filter(|s| *s > 0)
    }

    /// The contents as UTF-8 text (for worksheets).
    pub fn text(&self) -> Result<String, String> {
        let b = self.bytes()?;
        String::from_utf8(b.as_ref().clone()).map_err(|e| format!("not UTF-8 text ({e})"))
    }

    /// The payload as stored (tests).
    #[cfg(test)]
    pub(crate) fn payload_for_test(&self) -> &str {
        &self.payload
    }

    /// How KiCad refers to this file: `kicad-embed://<name>`.
    pub fn link(&self) -> String {
        format!("{EMBED_PREFIX}{}", self.name)
    }
}

/// The scheme KiCad uses to point at an embedded file.
pub const EMBED_PREFIX: &str = "kicad-embed://";

/// The name in `kicad-embed://<name>`, or `None` for anything else.
pub fn embed_link_name(s: &str) -> Option<&str> {
    s.strip_prefix(EMBED_PREFIX)
}

fn decode(payload: &str) -> Result<Vec<u8>, String> {
    decode_limited(payload, MAX_EMBEDDED_BYTES)
}

/// Base64 decode, then zstd decompress, refusing data that grows past
/// `limit` bytes.
pub(crate) fn decode_limited(payload: &str, limit: usize) -> Result<Vec<u8>, String> {
    let z = base64_decode(payload)?;
    let mut dec = ruzstd::decoding::StreamingDecoder::new(z.as_slice())
        .map_err(|e| format!("not zstd data ({e})"))?;
    let mut out = Vec::new();
    // One byte more than the limit: a longer file is refused rather than
    // silently cut short.
    let read = dec
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("zstd data is damaged ({e})"))?;
    if read > limit {
        return Err(format!("larger than the {limit} bytes kdraft reads"));
    }
    Ok(out)
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with optional padding; whitespace and `|` markers are
/// skipped (KiCad writes the payload in lines between bars).
pub fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut table = [255u8; 256];
    for (i, c) in B64.iter().enumerate() {
        table[*c as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'=' => break,
            b if b.is_ascii_whitespace() || b == b'|' => continue,
            b => {
                let v = table[b as usize];
                if v == 255 {
                    return Err(format!("not base64 data (byte {i} is {:?})", b as char));
                }
                acc = (acc << 6) | u32::from(v);
                bits += 6;
                if bits >= 8 {
                    bits -= 8;
                    out.push((acc >> bits) as u8);
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_skips_markers_and_line_breaks() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("|aGVs\nbG8=|").unwrap(), b"hello");
        assert_eq!(base64_decode("").unwrap(), Vec::<u8>::new());
        assert!(base64_decode("aGV*bG8=").unwrap_err().contains("base64"));
    }

    #[test]
    fn a_damaged_payload_is_an_error_not_a_panic() {
        let f = EmbeddedFile::new(
            "x.kicad_wks".into(),
            EmbeddedKind::Worksheet,
            None,
            "aGVsbG8=".into(),
        );
        assert!(f.bytes().unwrap_err().contains("not zstd"));
        // The answer is kept: asking twice gives the same error.
        assert_eq!(f.bytes().unwrap_err(), f.bytes().unwrap_err());
        assert_eq!(f.stated_size(), None);
        assert_eq!(f.link(), "kicad-embed://x.kicad_wks");
        assert_eq!(embed_link_name("kicad-embed://a b.wks"), Some("a b.wks"));
        assert_eq!(embed_link_name("a.kicad_wks"), None);
    }

    #[test]
    fn kinds_round_trip() {
        for w in ["worksheet", "model", "font", "datasheet", "other", "fancy"] {
            assert_eq!(EmbeddedKind::from_word(w).as_str(), w);
        }
    }
}
