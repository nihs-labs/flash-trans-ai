//! Reads the few GGUF header fields the device choice needs (SPEC-044 §6.1).
//!
//! Only the first bytes of the file are read, never the whole model, and the
//! tensor data is never mapped.

use std::io::Read;
use std::path::Path;

/// How much of the file is looked at. The architecture keys sit before the
/// tokenizer arrays in files written by llama.cpp.
const HEADER_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GgufMeta {
    /// `<arch>.block_count`.
    pub block_count: Option<u32>,
    /// `<arch>.attention.head_count_kv` (first entry when it is per layer).
    pub head_count_kv: Option<u32>,
    /// `<arch>.attention.key_length`, or `embedding_length / head_count`.
    pub head_dim: Option<u32>,
}

struct Cur<'a> {
    b: &'a [u8],
    at: usize,
}

impl Cur<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.b.get(self.at..end)?;
        self.at = end;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn u64(&mut self) -> Option<u64> {
        let s = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(s);
        Some(u64::from_le_bytes(a))
    }
    fn string(&mut self) -> Option<String> {
        let n = usize::try_from(self.u64()?).ok()?;
        self.take(n)
            .map(|s| String::from_utf8_lossy(&s[..s.len().min(256)]).into_owned())
    }
}

/// Size of a fixed-size value type, `None` for string / array.
fn fixed_size(t: u32) -> Option<usize> {
    match t {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

/// An integer value of type `t` (u8..i64): `None` = cut off or not a type we
/// know, `Some(None)` = a float or bool.
fn int_value(c: &mut Cur<'_>, t: u32) -> Option<Option<u64>> {
    let n = fixed_size(t)?;
    let s = c.take(n)?;
    if t == 6 || t == 12 || t == 7 {
        return Some(None);
    }
    let mut a = [0u8; 8];
    a[..n].copy_from_slice(s);
    Some(Some(u64::from_le_bytes(a)))
}

/// Arrays inside arrays deeper than this are not skipped (the header is cut
/// off there): a hostile file cannot make the parser recurse without end.
const MAX_DEPTH: u8 = 3;

fn skip_value(c: &mut Cur<'_>, t: u32, depth: u8) -> Option<()> {
    match t {
        8 => c.string().map(|_| ()),
        9 => {
            if depth >= MAX_DEPTH {
                return None;
            }
            let et = c.u32()?;
            let n = usize::try_from(c.u64()?).ok()?;
            if let Some(sz) = fixed_size(et) {
                c.take(sz.checked_mul(n)?).map(|_| ())
            } else {
                for _ in 0..n {
                    skip_value(c, et, depth + 1)?;
                }
                Some(())
            }
        }
        t => fixed_size(t).and_then(|n| c.take(n)).map(|_| ()),
    }
}

/// Parses the metadata in `bytes` (a GGUF file prefix). Malformed or cut-off
/// data gives whatever was found before the problem, never a panic.
pub fn parse_meta(bytes: &[u8]) -> GgufMeta {
    let mut c = Cur { b: bytes, at: 0 };
    let mut meta = GgufMeta::default();
    if c.take(4) != Some(b"GGUF") {
        return meta;
    }
    let Some(version) = c.u32() else { return meta };
    if !(2..=3).contains(&version) {
        return meta;
    }
    let (Some(_tensors), Some(kvs)) = (c.u64(), c.u64()) else {
        return meta;
    };
    let mut arch = String::new();
    let (mut embd, mut heads, mut key_len) = (None, None, None);
    for _ in 0..kvs.min(4096) {
        let (Some(key), Some(t)) = (c.string(), c.u32()) else {
            break;
        };
        if key == "general.architecture" && t == 8 {
            let Some(s) = c.string() else { break };
            arch = s;
            continue;
        }
        let suffix = key
            .strip_prefix(arch.as_str())
            .and_then(|r| r.strip_prefix('.'))
            .filter(|_| !arch.is_empty());
        let wanted = matches!(
            suffix,
            Some(
                "block_count"
                    | "embedding_length"
                    | "attention.head_count"
                    | "attention.head_count_kv"
                    | "attention.key_length"
            )
        );
        if !wanted {
            if skip_value(&mut c, t, 0).is_none() {
                break;
            }
            continue;
        }
        let value = if t == 9 {
            // Per-layer array: the first entry stands for all.
            let (Some(et), Some(n)) = (c.u32(), c.u64()) else {
                break;
            };
            let mut first = None;
            let mut cut = false;
            for i in 0..n.min(1 << 16) {
                match int_value(&mut c, et) {
                    Some(v) if i == 0 => first = v,
                    Some(_) => {}
                    None => {
                        cut = true;
                        break;
                    }
                }
            }
            if cut {
                break;
            }
            first
        } else {
            match int_value(&mut c, t) {
                Some(v) => v,
                None => break,
            }
        };
        let v = value.and_then(|v| u32::try_from(v).ok());
        match suffix {
            Some("block_count") => meta.block_count = v,
            Some("embedding_length") => embd = v,
            Some("attention.head_count") => heads = v,
            Some("attention.head_count_kv") => meta.head_count_kv = v,
            Some("attention.key_length") => key_len = v,
            _ => {}
        }
    }
    meta.head_dim = key_len.or(match (embd, heads) {
        (Some(e), Some(h)) if h > 0 => Some(e / h),
        _ => None,
    });
    meta
}

/// Reads the header of `path`. `None` when the file cannot be read at all.
pub fn read_meta(path: &Path) -> Option<GgufMeta> {
    let f = std::fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(64 * 1024);
    f.take(HEADER_BYTES).read_to_end(&mut buf).ok()?;
    Some(parse_meta(&buf))
}

#[cfg(test)]
pub(crate) mod testutil {
    //! Builds small GGUF headers for tests.
    pub enum V {
        U32(u32),
        Str(&'static str),
        ArrU32(Vec<u32>),
    }

    fn put_str(out: &mut Vec<u8>, v: &str) {
        out.extend((v.len() as u64).to_le_bytes());
        out.extend(v.as_bytes());
    }

    pub fn header(arch: &str, kvs: &[(&str, V)]) -> Vec<u8> {
        let mut o = b"GGUF".to_vec();
        o.extend(3u32.to_le_bytes());
        o.extend(0u64.to_le_bytes());
        o.extend(((kvs.len() + 1) as u64).to_le_bytes());
        put_str(&mut o, "general.architecture");
        o.extend(8u32.to_le_bytes());
        put_str(&mut o, arch);
        for (k, v) in kvs {
            put_str(&mut o, &format!("{arch}.{k}"));
            match v {
                V::U32(n) => {
                    o.extend(4u32.to_le_bytes());
                    o.extend(n.to_le_bytes());
                }
                V::Str(t) => {
                    o.extend(8u32.to_le_bytes());
                    put_str(&mut o, t);
                }
                V::ArrU32(a) => {
                    o.extend(9u32.to_le_bytes());
                    o.extend(4u32.to_le_bytes());
                    o.extend((a.len() as u64).to_le_bytes());
                    for n in a {
                        o.extend(n.to_le_bytes());
                    }
                }
            }
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;

    #[test]
    fn ac_044_25_block_count_and_kv_dims_come_from_the_header() {
        let h = header(
            "qwen3",
            &[
                ("context_length", V::U32(40960)),
                ("block_count", V::U32(28)),
                ("embedding_length", V::U32(2048)),
                ("attention.head_count", V::U32(16)),
                ("attention.head_count_kv", V::U32(8)),
                ("attention.key_length", V::U32(128)),
            ],
        );
        let m = parse_meta(&h);
        assert_eq!(m.block_count, Some(28));
        assert_eq!(m.head_count_kv, Some(8));
        assert_eq!(m.head_dim, Some(128));
    }

    #[test]
    fn ac_044_25_head_dim_falls_back_to_embedding_over_heads_and_arrays_work() {
        let h = header(
            "llama",
            &[
                ("block_count", V::U32(32)),
                ("embedding_length", V::U32(4096)),
                ("attention.head_count", V::U32(32)),
                ("attention.head_count_kv", V::ArrU32(vec![8, 8, 8])),
            ],
        );
        let m = parse_meta(&h);
        assert_eq!(m.head_dim, Some(128));
        assert_eq!(m.head_count_kv, Some(8));
    }

    #[test]
    fn ac_044_25_broken_headers_give_nothing_and_never_panic() {
        assert_eq!(parse_meta(b""), GgufMeta::default());
        assert_eq!(parse_meta(b"NOPE0000000000000000"), GgufMeta::default());
        let h = header("qwen3", &[("block_count", V::U32(28))]);
        for cut in 0..h.len() {
            let _ = parse_meta(&h[..cut]);
        }
        assert_eq!(parse_meta(&h[..h.len() - 2]).block_count, None);
        // Other keys with strings or arrays in front are skipped.
        let h = header(
            "qwen3",
            &[
                ("name", V::Str("x")),
                ("something", V::ArrU32(vec![1, 2, 3])),
                ("block_count", V::U32(7)),
            ],
        );
        assert_eq!(parse_meta(&h).block_count, Some(7));
    }

    #[test]
    fn ac_044_25_deeply_nested_arrays_stop_the_parser_without_overflow() {
        // block_count first, then an array nested 20 000 levels deep.
        let mut h = header("qwen3", &[("block_count", V::U32(7))]);
        // kv count is the 4th field (offset 16): one more entry.
        h[16..24].copy_from_slice(&3u64.to_le_bytes());
        let key = b"deep";
        h.extend((key.len() as u64).to_le_bytes());
        h.extend(key);
        h.extend(9u32.to_le_bytes());
        for _ in 0..20_000 {
            h.extend(9u32.to_le_bytes());
            h.extend(1u64.to_le_bytes());
        }
        let m = parse_meta(&h);
        assert_eq!(m.block_count, Some(7), "what came before is kept");
        // A key after the nest is never reached.
        let mut h = header("qwen3", &[]);
        h[16..24].copy_from_slice(&3u64.to_le_bytes());
        h.extend((key.len() as u64).to_le_bytes());
        h.extend(key);
        h.extend(9u32.to_le_bytes());
        for _ in 0..20_000 {
            h.extend(9u32.to_le_bytes());
            h.extend(1u64.to_le_bytes());
        }
        assert_eq!(parse_meta(&h).block_count, None);
    }

    #[test]
    fn ac_044_25_missing_file_is_none() {
        assert_eq!(read_meta(Path::new("/nonexistent/x.gguf")), None);
    }
}
