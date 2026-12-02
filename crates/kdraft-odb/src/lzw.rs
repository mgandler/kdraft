//! UNIX `compress` (`.Z`) decoder: LZW with 9 to 16 bit codes.
//!
//! Format: magic `1F 9D`, a flag byte (low 5 bits: largest code width,
//! bit 7: block mode with code 256 resetting the table), then codes packed
//! least significant bit first. `compress` reads codes in groups of eight;
//! when the code width grows or the table is reset, the rest of the current
//! group of eight codes is skipped. The decoder reproduces that.

/// Largest output accepted, bytes (a guard against decompression bombs).
pub const MAX_OUTPUT: usize = 1 << 31;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LzwError {
    NotCompressed,
    BadHeader(u8),
    BadCode { code: u32, at: usize },
    TooLarge,
}

impl std::fmt::Display for LzwError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LzwError::NotCompressed => write!(f, "not a .Z file (no 1F 9D header)"),
            LzwError::BadHeader(b) => write!(f, ".Z header: unsupported code width {}", b & 0x1f),
            LzwError::BadCode { code, at } => write!(f, ".Z data: bad code {code} at byte {at}"),
            LzwError::TooLarge => write!(f, ".Z data expands beyond {MAX_OUTPUT} bytes"),
        }
    }
}

/// Whether `data` starts with the `.Z` magic.
pub fn is_compressed(data: &[u8]) -> bool {
    data.len() >= 2 && data[0] == 0x1f && data[1] == 0x9d
}

/// Decodes a `.Z` stream.
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, LzwError> {
    if !is_compressed(data) {
        return Err(LzwError::NotCompressed);
    }
    let flags = *data.get(2).ok_or(LzwError::BadHeader(0))?;
    let maxbits = u32::from(flags & 0x1f);
    if !(9..=16).contains(&maxbits) {
        return Err(LzwError::BadHeader(flags));
    }
    let block = flags & 0x80 != 0;
    let first_free: u32 = if block { 257 } else { 256 };
    let body = &data[3..];
    let total_bits = body.len() * 8;

    // Table: prefix code and last byte per entry; strings rebuilt by
    // walking prefixes.
    let mut prefix: Vec<u32> = vec![0; 1 << 16];
    let mut suffix: Vec<u8> = (0..(1u32 << 16)).map(|i| (i & 0xff) as u8).collect();
    let mut next = first_free;
    let mut n_bits: u32 = 9;
    let mut max_code: u32 = (1 << n_bits) - 1;
    let mut bitpos: usize = 0;
    // Start of the current group of 8 codes, in bits.
    let mut group_start: usize = 0;
    let mut out: Vec<u8> = Vec::with_capacity(body.len() * 3);
    let mut old: Option<u32> = None;
    let mut first_char: u8 = 0;
    let mut stack: Vec<u8> = Vec::with_capacity(1 << 16);

    loop {
        // Grow the width or skip to the next group as `compress` does.
        if next > max_code && n_bits < maxbits {
            bitpos = skip_group(bitpos, group_start, n_bits);
            n_bits += 1;
            max_code = if n_bits == maxbits {
                1 << maxbits
            } else {
                (1 << n_bits) - 1
            };
            group_start = bitpos;
        }
        if bitpos + n_bits as usize > total_bits {
            break;
        }
        let code = read_bits(body, bitpos, n_bits);
        bitpos += n_bits as usize;
        if (bitpos - group_start) == 8 * n_bits as usize {
            group_start = bitpos;
        }
        if block && code == 256 {
            // Reset: skip the rest of this group, back to 9 bits.
            bitpos = skip_group(bitpos, group_start, n_bits);
            n_bits = 9;
            max_code = (1 << n_bits) - 1;
            next = first_free - 1;
            group_start = bitpos;
            old = None;
            continue;
        }
        let Some(prev) = old else {
            if code > 255 {
                return Err(LzwError::BadCode {
                    code,
                    at: bitpos / 8,
                });
            }
            first_char = code as u8;
            out.push(first_char);
            old = Some(code);
            if next < first_free {
                next = first_free;
            }
            continue;
        };
        let mut c = code;
        stack.clear();
        if c >= next {
            if c > next {
                return Err(LzwError::BadCode {
                    code,
                    at: bitpos / 8,
                });
            }
            // KwKwK case.
            stack.push(first_char);
            c = prev;
        }
        while c >= 256 {
            stack.push(suffix[c as usize]);
            c = prefix[c as usize];
        }
        first_char = suffix[c as usize];
        stack.push(first_char);
        if out.len() + stack.len() > MAX_OUTPUT {
            return Err(LzwError::TooLarge);
        }
        out.extend(stack.iter().rev());
        if next < (1 << maxbits) {
            prefix[next as usize] = prev;
            suffix[next as usize] = first_char;
            next += 1;
        }
        old = Some(code);
    }
    Ok(out)
}

/// Bit position after the current group of eight `n_bits` codes.
fn skip_group(bitpos: usize, group_start: usize, n_bits: u32) -> usize {
    let used = bitpos - group_start;
    if used == 0 {
        return bitpos;
    }
    let group = 8 * n_bits as usize;
    group_start + used.div_ceil(group) * group
}

fn read_bits(data: &[u8], bitpos: usize, n: u32) -> u32 {
    let mut v: u32 = 0;
    let byte = bitpos / 8;
    let shift = bitpos % 8;
    for i in 0..4 {
        if let Some(b) = data.get(byte + i) {
            v |= u32::from(*b) << (8 * i);
        }
    }
    (v >> shift) & ((1 << n) - 1)
}

/// A `compress`-compatible encoder (for tests and fixtures): block mode,
/// 16 bits, code groups as `compress` writes them.
pub fn compress(data: &[u8]) -> Vec<u8> {
    use std::collections::HashMap;
    let maxbits = 16u32;
    let mut out = vec![0x1f, 0x9d, 0x80 | maxbits as u8];
    let mut bits: Vec<(u32, u32)> = Vec::new(); // (code, width)
    let mut dict: HashMap<(u32, u8), u32> = HashMap::new();
    let mut next: u32 = 257;
    let mut n_bits = 9u32;
    let mut w: Option<u32> = None;
    // Groups: each width change forces padding to a whole group, which is
    // emitted at write time below by tracking group boundaries.
    let mut stream: Vec<u8> = Vec::new();
    let mut acc: u64 = 0;
    let mut nacc: u32 = 0;
    let mut in_group: u32 = 0;
    let emit = |code: u32,
                width: u32,
                stream: &mut Vec<u8>,
                acc: &mut u64,
                nacc: &mut u32,
                in_group: &mut u32| {
        *acc |= u64::from(code) << *nacc;
        *nacc += width;
        while *nacc >= 8 {
            stream.push((*acc & 0xff) as u8);
            *acc >>= 8;
            *nacc -= 8;
        }
        *in_group = (*in_group + 1) % 8;
    };
    let pad =
        |width: u32, stream: &mut Vec<u8>, acc: &mut u64, nacc: &mut u32, in_group: &mut u32| {
            // Fill the rest of the group with zero codes' bits.
            while *in_group != 0 {
                *nacc += width;
                while *nacc >= 8 {
                    stream.push((*acc & 0xff) as u8);
                    *acc >>= 8;
                    *nacc -= 8;
                }
                *in_group = (*in_group + 1) % 8;
            }
        };
    for &b in data {
        match w {
            None => w = Some(u32::from(b)),
            Some(cur) => {
                if let Some(&c) = dict.get(&(cur, b)) {
                    w = Some(c);
                } else {
                    emit(cur, n_bits, &mut stream, &mut acc, &mut nacc, &mut in_group);
                    if next < (1 << maxbits) {
                        dict.insert((cur, b), next);
                        next += 1;
                        if next > (1 << n_bits) && n_bits < maxbits {
                            pad(n_bits, &mut stream, &mut acc, &mut nacc, &mut in_group);
                            n_bits += 1;
                        }
                    }
                    w = Some(u32::from(b));
                }
            }
        }
    }
    if let Some(cur) = w {
        emit(cur, n_bits, &mut stream, &mut acc, &mut nacc, &mut in_group);
    }
    if nacc > 0 {
        stream.push((acc & 0xff) as u8);
    }
    let _ = &mut bits;
    out.extend(stream);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_small_and_large() {
        for text in [
            b"".to_vec(),
            b"a".to_vec(),
            b"TOBEORNOTTOBEORTOBEORNOT#".to_vec(),
            (0..200_000u32)
                .map(|i| b"UNITS=MM\nP 1.0 2.0 0 P 0 0\n"[(i % 27) as usize])
                .collect(),
            (0..300_000u32)
                .map(|i| ((i.wrapping_mul(2_654_435_761) >> 13) & 0xff) as u8)
                .collect(),
        ] {
            let z = compress(&text);
            assert_eq!(decompress(&z).unwrap(), text);
        }
    }

    /// A file produced by the system's `compress`-compatible tools, when
    /// present: `gzip -d` reads `.Z`, which checks the encoder above
    /// against an independent decoder.
    #[test]
    fn encoder_output_reads_with_gzip() {
        let Ok(dir) = tempfile::tempdir() else { return };
        let text: Vec<u8> = (0..120_000u32)
            .map(|i| b"OB 0.1 0.2 I\nOS 0.3 0.4\nOE\n"[(i % 27) as usize] ^ ((i / 997) as u8 & 1))
            .collect();
        let p = dir.path().join("x.Z");
        std::fs::write(&p, compress(&text)).unwrap();
        let Ok(out) = std::process::Command::new("gzip")
            .arg("-dc")
            .arg(&p)
            .output()
        else {
            eprintln!("gzip not found; skipped");
            return;
        };
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, text);
    }

    #[test]
    fn bad_input_never_panics() {
        assert_eq!(decompress(b"xx"), Err(LzwError::NotCompressed));
        assert!(decompress(&[0x1f, 0x9d, 0x05]).is_err());
        let z = compress(b"hello hello hello hello");
        for n in 0..z.len() {
            let _ = decompress(&z[..n]);
        }
        let mut bad = z.clone();
        for i in 3..bad.len() {
            bad[i] ^= 0x5a;
            let _ = decompress(&bad);
        }
    }
}
