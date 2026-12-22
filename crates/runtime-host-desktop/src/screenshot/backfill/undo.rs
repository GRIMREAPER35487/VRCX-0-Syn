//! The log of what the backfill changed, one JSON line per photo, written
//! before the photo is, and the restore that reads it back.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use vrcx_0_media::screenshot_backfill::Original;

use super::*;

const LOG_FILE: &str = "screenshot-backfill-undo.jsonl";

/// How a restore went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenshotBackfillRestore {
    pub restored: u32,
    pub failed: u32,
}

fn line(path: &str, original: &Original) -> String {
    let mut entry = original.to_json();
    entry["path"] = path.into();
    format!("{entry}\n")
}

pub(super) fn record(log: &Path, path: &Path, candidate: &Candidate) -> io::Result<()> {
    let name = path
        .to_str()
        .ok_or_else(|| io::Error::other("invalid path"))?;
    let line = line(name, &candidate.original(path)?);
    let mut file = OpenOptions::new().create(true).append(true).open(log)?;
    file.write_all(line.as_bytes())?;
    file.sync_data()
}

/// The photos in the log. Of two records of one photo the later is its state
/// before the last write.
fn read(log: &Path) -> io::Result<BTreeMap<String, Original>> {
    let text = match fs::read_to_string(log) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error),
    };
    Ok(text
        .lines()
        .filter_map(|line| {
            let entry: serde_json::Value = serde_json::from_str(line).ok()?;
            Some((
                entry["path"].as_str()?.to_owned(),
                Original::from_json(&entry)?,
            ))
        })
        .collect())
}

/// Restores every photo in the log that is there. Those that could not be
/// restored, or are on a drive that is not connected, stay in the log.
pub(super) fn restore(
    log: &Path,
    on_progress: impl Fn(u32, u32),
) -> io::Result<ScreenshotBackfillRestore> {
    let mut entries = read(log)?;
    let present: Vec<String> = entries
        .keys()
        .filter(|path| Path::new(path).is_file())
        .cloned()
        .collect();
    let mut result = ScreenshotBackfillRestore::default();
    for path in &present {
        if entries[path].restore(Path::new(path)).is_ok() {
            entries.remove(path);
            result.restored += 1;
        } else {
            result.failed += 1;
        }
        on_progress(result.restored + result.failed, present.len() as u32);
    }
    if entries.is_empty() {
        if log.exists() {
            fs::remove_file(log)?;
        }
    } else {
        let text: String = entries
            .iter()
            .map(|(p, original)| line(p, original))
            .collect();
        let temp = log.with_extension("tmp");
        fs::write(&temp, text)?;
        fs::rename(temp, log)?;
    }
    Ok(result)
}

impl DesktopScreenshotRuntime {
    pub(super) fn undo_log(&self) -> PathBuf {
        self.paths.app_data.join(LOG_FILE)
    }

    /// How many photos [`Self::restore_backfill`] would put back.
    pub fn restorable_backfill(&self) -> Result<u32> {
        let entries = read(&self.undo_log())?;
        Ok(entries
            .keys()
            .filter(|path| Path::new(path).is_file())
            .count() as u32)
    }

    /// Puts the photos the backfill changed back as they were.
    pub fn restore_backfill(&self) -> Result<ScreenshotBackfillRestore> {
        let id = self.backfill.next.fetch_add(1, Ordering::Relaxed) + 1;
        {
            let mut running = self.backfill.running.lock().unwrap();
            if running.is_some() {
                return Err(io::Error::other("Backfill already running").into());
            }
            *running = Some((id, Arc::default()));
        }
        let result = restore(&self.undo_log(), |processed, total| {
            self.event_bus.emit(ScreenshotBackfillProgress {
                id,
                processed,
                total,
            });
        });
        *self.backfill.running.lock().unwrap() = None;
        Ok(result?)
    }
}
