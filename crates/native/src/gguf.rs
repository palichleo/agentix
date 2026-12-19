//! Bounded GGUF v3 reader for the Qwen4 text preset. Never read the weights.
use std::{
    collections::{BTreeMap, hash_map::DefaultHasher},
    fs::File,
    hash::{Hash, Hasher},
    io::{self, BufReader, Read, Take},
    path::Path,
};

fn invalid() -> io::Error {
    io::Error::other("GGUF Qwen4 incomplet, invalide ou non pris en charge")
}

const HEADER_LIMIT: u64 = 64 << 20;
struct Header<R>(Take<R>);
impl<R: Read> Header<R> {
    fn number(&mut self, n: usize) -> io::Result<u64> {
        let mut b = [0; 8];
        self.0.read_exact(&mut b[..n])?;
        Ok(u64::from_le_bytes(b))
    }
    fn name(&mut self) -> io::Result<String> {
        let len = self.number(8)?;
        if len == 0 || len > 1024 {
            return Err(invalid());
        }
        let mut buf = vec![0; len as usize];
        self.0.read_exact(&mut buf)?;
        String::from_utf8(buf).map_err(|_| invalid())
    }
    fn skip(&mut self, mut len: u64) -> io::Result<()> {
        if len > self.0.limit() {
            return Err(invalid());
        }
        let mut buf = [0; 1024];
        while len > 0 {
            let n = len.min(1024);
            self.0.read_exact(&mut buf[..n as usize])?;
            len -= n;
        }
        Ok(())
    }
    fn metadata(&mut self, kind: u64) -> io::Result<Option<u64>> {
        let (ty, count) = if kind == 9 {
            (self.number(4)?, self.number(8)?)
        } else {
            (kind, 1)
        };
        if count > 2_000_000 {
            return Err(invalid());
        }
        let size = match ty {
            0 | 1 | 7 => 1,
            2 | 3 => 2,
            4..=6 => 4,
            10..=12 => 8,
            8 => {
                for _ in 0..count {
                    let len = self.number(8)?;
                    self.skip(len)?;
                }
                return Ok(None);
            }
            _ => return Err(invalid()),
        };
        if kind == 9 {
            self.skip(count * size)?;
            Ok(None)
        } else {
            self.number(size as usize).map(Some)
        }
    }
}

struct Shard {
    count: u64,
    total: u64,
    tensors: BTreeMap<String, u64>,
}

fn read_shard(reader: impl Read, length: u64, index: u64) -> io::Result<Shard> {
    let mut h = Header(reader.take(HEADER_LIMIT));
    if h.number(4)? != u32::from_le_bytes(*b"GGUF") as u64 || h.number(4)? != 3 {
        return Err(invalid());
    }
    let n = h.number(8)?;
    let fields = h.number(8)?;
    if !(1..=16_384).contains(&n) || fields > 8192 || length > 1 << 40 {
        return Err(invalid());
    }
    let (mut count, mut total, mut no, mut alignment) = (1, n, None, 32);
    let mut arch = None;
    for _ in 0..fields {
        let key = h.name()?;
        let kind = h.number(4)?;
        if key == "general.architecture" && kind == 8 {
            arch = Some(h.name()?);
            continue;
        }
        let value = h.metadata(kind)?;
        match key.as_str() {
            "general.alignment" => alignment = value.ok_or_else(invalid)?,
            "split.count" => count = value.ok_or_else(invalid)?,
            "split.no" => no = value,
            "split.tensors.count" => total = value.ok_or_else(invalid)?,
            _ => (),
        }
    }
    if (index == 0 && arch.as_deref() != Some("qwen4exp"))
        || !(1..=16).contains(&count)
        || index >= count
        || (count > 1 && no != Some(index))
        || !alignment.is_power_of_two()
        || alignment > 4096
    {
        return Err(invalid());
    }
    let mut entries = Vec::new();
    for _ in 0..n {
        let name = h.name()?;
        let dims = h.number(4)?;
        if !(1..=4).contains(&dims) {
            return Err(invalid());
        }
        let mut elements = 1u64;
        for _ in 0..dims {
            elements = elements.checked_mul(h.number(8)?).ok_or_else(invalid)?;
        }
        // Block sizes from gguf-py/gguf/constants.py, GGML_QUANT_SIZES.
        let (block, bytes) = match h.number(4)? {
            0 => (1, 4),
            1 | 30 => (1, 2),
            2 => (32, 18),
            6 => (32, 22),
            8 => (32, 34),
            11 => (256, 110),
            12 => (256, 144),
            13 => (256, 176),
            14 => (256, 210),
            18 => (256, 98),
            20 => (32, 18),
            21 => (256, 110),
            23 => (256, 136),
            _ => return Err(invalid()),
        };
        if elements == 0 || !elements.is_multiple_of(block) {
            return Err(invalid());
        }
        let len = (elements / block).checked_mul(bytes).ok_or_else(invalid)?;
        entries.push((h.number(8)?, name, len));
    }
    entries.sort_unstable_by_key(|e| e.0);
    let start = (HEADER_LIMIT - h.0.limit()).next_multiple_of(alignment);
    let mut end = 0;
    let mut tensors = BTreeMap::new();
    for (offset, name, len) in entries {
        if offset != end || len > length || tensors.insert(name, len).is_some() {
            return Err(invalid());
        }
        end = (offset + len).next_multiple_of(alignment);
        if start + end > length {
            return Err(invalid());
        }
    }
    if start + end != length {
        return Err(invalid());
    }
    Ok(Shard {
        count,
        total,
        tensors,
    })
}

pub struct Layout {
    pub fixed: u64,
    pub layers: Vec<u64>,
    pub ple: u64,
    pub fingerprint: String,
}

pub fn inspect(path: &Path, context: u64) -> io::Result<Layout> {
    if !(1..=1_048_576).contains(&context) {
        return Err(invalid());
    }
    let mut hash = DefaultHasher::new();
    let mut load = |file: &Path, index: u64| {
        let f = File::open(file)?;
        let meta = f.metadata()?;
        file.hash(&mut hash);
        meta.len().hash(&mut hash);
        meta.modified()?.hash(&mut hash);
        read_shard(BufReader::new(f), meta.len(), index)
    };
    let Shard {
        count,
        total,
        mut tensors,
    } = load(path, 0)?;
    for index in 1..count {
        let prefix = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(&format!("-00001-of-{count:05}.gguf")))
            .ok_or_else(invalid)?;
        let next = path.with_file_name(format!("{prefix}-{:05}-of-{count:05}.gguf", index + 1));
        let part = load(&next, index)?;
        if part.count != count || part.total != total {
            return Err(invalid());
        }
        for (name, len) in part.tensors {
            if tensors.insert(name, len).is_some() {
                return Err(invalid());
            }
        }
    }
    if tensors.len() as u64 != total {
        return Err(invalid());
    }
    let ple = tensors
        .remove("per_layer_token_embd.weight")
        .ok_or_else(invalid)?;
    let mut layers = Vec::new();
    // Only the 40 decoder blocks can move. Block 40 is the MTP head.
    for i in 0..40 {
        let mut size = 0;
        for op in ["gate", "up", "down"] {
            size += tensors
                .remove(&format!("blk.{i}.ffn_{op}_exps.weight"))
                .ok_or_else(invalid)?;
        }
        layers.push(size);
    }
    // Both supported builds need headroom for graphs and CUDA buffers.
    // Halving context did not save 1 GiB on the Q4 build. Keep the 128K
    // reserve as a floor, including when MTP is disabled by calibration.
    let reserve = (3328 + context.saturating_sub(131072).div_ceil(64)) << 20;
    let fixed = tensors.values().sum::<u64>() + reserve;
    Ok(Layout {
        fixed,
        layers,
        ple,
        fingerprint: format!("{:016x}", hash.finish()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn string(out: &mut Vec<u8>, s: &str) {
        out.extend((s.len() as u64).to_le_bytes());
        out.extend(s.as_bytes());
    }

    fn fixture(index: u16, names: &[String]) -> Vec<u8> {
        let mut b = b"GGUF".to_vec();
        b.extend(3u32.to_le_bytes());
        b.extend((names.len() as u64).to_le_bytes());
        b.extend(4u64.to_le_bytes());
        string(&mut b, "general.architecture");
        b.extend(8u32.to_le_bytes());
        string(&mut b, "qwen4exp");
        for (k, v) in [
            ("split.no", index),
            ("split.count", 2),
            ("split.tensors.count", 122),
        ] {
            string(&mut b, k);
            b.extend(2u32.to_le_bytes());
            b.extend(v.to_le_bytes());
        }
        for (i, name) in names.iter().enumerate() {
            string(&mut b, name);
            b.extend(1u32.to_le_bytes());
            b.extend(256u64.to_le_bytes());
            b.extend(21u32.to_le_bytes()); // IQ3_S, 110 bytes, 128 with padding
            b.extend((i as u64 * 128).to_le_bytes());
        }
        b.resize(b.len().next_multiple_of(32) + names.len() * 128, 0);
        b
    }

    #[test]
    fn rejects_truncated_misnumbered_and_duplicate_tensors() {
        let bytes = fixture(0, &["x".into()]);
        let n = bytes.len() as u64;
        assert!(read_shard(&bytes[..], n, 1).is_err());
        assert!(read_shard(&bytes[..], n - 1, 0).is_err());
        assert!(read_shard(&bytes[..30], n, 0).is_err());
        let dup = fixture(0, &["x".into(), "x".into()]);
        assert!(read_shard(&dup[..], dup.len() as u64, 0).is_err());
    }

    #[test]
    fn reads_all_parts_and_keeps_mtp_separate_from_routed_layers() {
        let root = std::env::temp_dir().join(format!(
            "assistant-gguf-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let first = root.join("tiny-00001-of-00002.gguf");
        let second = root.join("tiny-00002-of-00002.gguf");
        let mut names = vec!["blk.40.ffn_down_exps.weight".to_string()];
        for i in 0..40 {
            for op in ["gate", "up", "down"] {
                names.push(format!("blk.{i}.ffn_{op}_exps.weight"));
            }
        }
        std::fs::write(&first, fixture(0, &names)).unwrap();
        assert!(inspect(&first, 65536).is_err());
        std::fs::write(&second, fixture(1, &["per_layer_token_embd.weight".into()])).unwrap();
        let layout = inspect(&first, 131072).unwrap();
        assert_eq!(layout.layers, vec![330; 40]);
        assert_eq!(layout.ple, 110);
        assert_eq!(layout.fixed, (3328 << 20) + 110);
        assert_eq!(layout.fixed, inspect(&first, 65536).unwrap().fixed);
        assert_eq!(
            inspect(&first, 196608).unwrap().fixed - layout.fixed,
            1024 << 20
        );
        assert!(inspect(&second, 65536).is_err());
        std::fs::remove_file(first).unwrap();
        std::fs::remove_file(second).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
