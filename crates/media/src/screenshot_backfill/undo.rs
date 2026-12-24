//! Puts a photo [`Candidate::write`] changed back exactly as it was. The
//! write only adds or replaces the `Description` chunk, so that chunk and the
//! checksum of the whole original are enough: no copy of the photo is kept.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::Candidate;

/// The signature and `IHDR`: the write puts its chunk right after them.
const HEAD: usize = 33;

/// What a photo was before the write.
#[derive(Clone, Debug, PartialEq)]
pub struct Original {
    sha256: String,
    /// Where the `Description` chunk was, and its bytes (none: no chunk).
    at: usize,
    chunk: Vec<u8>,
}

fn checksum(bytes: &[u8]) -> String {
    STANDARD.encode(Sha256::digest(bytes))
}

fn changed() -> io::Error {
    io::Error::other("screenshot changed")
}

impl Original {
    pub fn to_json(&self) -> Value {
        json!({
            "sha256": self.sha256,
            "at": self.at,
            "chunk": STANDARD.encode(&self.chunk),
        })
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self {
            sha256: value["sha256"].as_str()?.to_owned(),
            at: usize::try_from(value["at"].as_u64()?).ok()?,
            chunk: STANDARD.decode(value["chunk"].as_str()?).ok()?,
        })
    }

    /// The original's bytes, from the bytes the write left; `None` when they
    /// are not what it left.
    fn rebuild(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        let len = bytes.get(HEAD..HEAD + 4)?;
        let len = u32::from_be_bytes(len.try_into().ok()?) as usize;
        let rest = bytes.get(HEAD.checked_add(len)?.checked_add(12)?..)?;
        let (before, after) = rest.split_at_checked(self.at.checked_sub(HEAD)?)?;
        let original = [&bytes[..HEAD], before, &self.chunk, after].concat();
        (checksum(&original) == self.sha256).then_some(original)
    }

    /// Whether the file at `path` is this original, byte for byte.
    pub fn is_in_place(&self, path: &Path) -> io::Result<bool> {
        Ok(checksum(&fs::read(path)?) == self.sha256)
    }

    /// Restores the photo and keeps its file times. An original still in
    /// place is left alone (`false`); a photo changed since is refused.
    pub fn restore(&self, path: &Path) -> io::Result<bool> {
        let bytes = fs::read(path)?;
        if checksum(&bytes) == self.sha256 {
            return Ok(false);
        }
        let original = self.rebuild(&bytes).ok_or_else(changed)?;
        let stat = path.metadata()?;
        let temp = path.with_extension(format!("{}.restore.tmp", std::process::id()));
        let mut output = File::create_new(&temp)?;
        let result = (|| {
            output.write_all(&original)?;
            output.sync_all()?;
            output.set_times(super::file_times(stat.modified()?, stat.created().ok()))?;
            drop(output);
            // Someone else's edit meanwhile is not overwritten.
            if fs::read(path)? != bytes {
                return Err(changed());
            }
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result.map(|()| true)
    }
}

impl Candidate {
    /// What [`Original::restore`] needs, read before the write.
    pub fn original(&self, path: &Path) -> io::Result<Original> {
        let bytes = fs::read(path)?;
        if bytes.len() as u64 != self.size {
            return Err(changed());
        }
        let (start, end) = self.description.unwrap_or((HEAD as u64, HEAD as u64));
        let (at, end) = (start as usize, end as usize);
        Ok(Original {
            sha256: checksum(&bytes),
            at,
            chunk: bytes.get(at..end).ok_or_else(changed)?.to_vec(),
        })
    }
}
