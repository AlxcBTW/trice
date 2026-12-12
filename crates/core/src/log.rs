use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;

use crate::Episode;

/// The local record of every episode, one JSON object per line.
///
/// Lines are only ever appended, so the file survives a crash mid-write with
/// at most its last line damaged; `read` skips such a line.
pub struct Log {
    file: File,
}

impl Log {
    /// Opens the log at `path` for appending, creating it and its folder if needed.
    pub fn open(path: &Path) -> io::Result<Self> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self { file })
    }

    /// Appends one episode and flushes it to disk.
    pub fn append(&mut self, episode: &Episode) -> io::Result<()> {
        let mut line = serde_json::to_vec(episode)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.flush()
    }

    /// Reads every episode in the log at `path`. A missing log is empty.
    pub fn read(path: &Path) -> io::Result<Vec<Episode>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut episodes = Vec::new();
        for line in BufReader::new(file).lines() {
            if let Ok(episode) = serde_json::from_str(&line?) {
                episodes.push(episode);
            }
        }
        Ok(episodes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Outcome;

    fn episode(text: &str, outcome: Outcome) -> Episode {
        Episode {
            started_at_ms: 1_765_500_000_000,
            held_ms: 1_200,
            latency_ms: 180,
            text: text.into(),
            outcome,
            reaction: None,
        }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir()
            .join(format!("trice-log-test-{}", std::process::id()))
            .join(name);
        let _ = fs::remove_file(&path);
        path
    }

    #[test]
    fn episodes_round_trip_in_order() {
        let path = scratch("round-trip.jsonl");
        let first = episode("Rename the file to draft", Outcome::Inserted);
        let second = episode("", Outcome::Failed("no microphone".into()));

        let mut log = Log::open(&path).unwrap();
        log.append(&first).unwrap();
        log.append(&second).unwrap();

        assert_eq!(Log::read(&path).unwrap(), vec![first, second]);
    }

    #[test]
    fn a_missing_log_reads_as_empty() {
        let path = scratch("missing.jsonl");
        assert!(Log::read(&path).unwrap().is_empty());
    }

    #[test]
    fn a_damaged_line_is_skipped() {
        let path = scratch("damaged.jsonl");
        let kept = episode("hello", Outcome::Inserted);
        let mut log = Log::open(&path).unwrap();
        log.append(&kept).unwrap();
        log.file.write_all(b"{\"started_at_ms\":17").unwrap();

        assert_eq!(Log::read(&path).unwrap(), vec![kept]);
    }
}
