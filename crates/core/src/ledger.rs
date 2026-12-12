use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

/// What happened to a learned path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum What {
    /// Built from these episodes.
    Learned {
        /// The episodes it was built from, by when they started.
        sources: Vec<u64>,
    },
    /// Its sources stood unchallenged for the observation window, so it
    /// now watches the model.
    Shadowing,
    /// The model did, for this episode, what the path would have done.
    Agreed {
        /// The episode, by when it started.
        episode: u64,
    },
    /// The model did something else.
    Differed {
        /// The episode, by when it started.
        episode: u64,
    },
    /// It earned the right to run without the model.
    Promoted,
    /// It ran for this episode.
    Used {
        /// The episode, by when it started.
        episode: u64,
        /// Whether the run was verified.
        done: bool,
    },
    /// The model answered a request the path matches while the path could
    /// have run.
    Handoff {
        /// The episode, by when it started.
        episode: u64,
    },
    /// It went back to watching the model, with its evidence reset.
    Demoted {
        /// Why.
        why: Why,
    },
    /// The user forgot it, and with it the episodes it came from.
    Forgot {
        /// The episodes learning may no longer use.
        excluded: Vec<u64>,
    },
}

/// Why a path was demoted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "episode")]
pub enum Why {
    /// The user undid what it, or the model doing the same, did.
    Undone(u64),
    /// Its run was checked and not done.
    NotDone(u64),
    /// A step of it failed.
    Failed(u64),
    /// The app it was learned in is not the one that ran.
    AppChanged(u64),
}

/// One line of the ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// When it was recorded, in milliseconds since the Unix epoch.
    pub at_ms: u64,
    /// The path it is about, by its id.
    pub path: u64,
    /// What happened.
    pub what: What,
}

/// The append-only record of what Trice learned, used, demoted and
/// forgot, one JSON object per line. What a path is now follows from it
/// and the log; nothing is ever rewritten.
pub struct Ledger {
    file: File,
}

impl Ledger {
    /// Opens the ledger at `path` for appending, creating it and its
    /// folder if needed, and ends a line a crash cut short.
    pub fn open(path: &Path) -> io::Result<Self> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(path)?;
        let mut last = [0u8];
        if file.seek(SeekFrom::End(-1)).is_ok() {
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                file.write_all(b"\n")?;
            }
        }
        Ok(Self { file })
    }

    /// Appends `entries` and flushes them to disk.
    pub fn append(&mut self, entries: &[Entry]) -> io::Result<()> {
        for entry in entries {
            let mut line = serde_json::to_vec(entry)?;
            line.push(b'\n');
            self.file.write_all(&line)?;
        }
        self.file.flush()
    }

    /// Reads every entry at `path`, in the order they were recorded. A
    /// missing ledger is empty, and a damaged line is skipped.
    pub fn read(path: &Path) -> io::Result<Vec<Entry>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut entries = Vec::new();
        for line in BufReader::new(file).split(b'\n') {
            if let Ok(entry) = serde_json::from_slice(&line?) {
                entries.push(entry);
            }
        }
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir()
            .join(format!("trice-ledger-test-{}", std::process::id()))
            .join(name);
        let _ = fs::remove_file(&path);
        path
    }

    fn entry(at_ms: u64, what: What) -> Entry {
        Entry {
            at_ms,
            path: 7,
            what,
        }
    }

    #[test]
    fn entries_round_trip_in_order_and_a_damaged_line_is_skipped() {
        let path = scratch("round-trip.jsonl");
        let first = entry(
            1,
            What::Learned {
                sources: vec![1, 2],
            },
        );
        let second = entry(
            2,
            What::Demoted {
                why: Why::Undone(5),
            },
        );
        let mut ledger = Ledger::open(&path).unwrap();
        ledger.append(std::slice::from_ref(&first)).unwrap();
        ledger.file.write_all(b"{\"at_ms\":3,\"pa").unwrap();
        drop(ledger);
        Ledger::open(&path)
            .unwrap()
            .append(std::slice::from_ref(&second))
            .unwrap();

        assert_eq!(Ledger::read(&path).unwrap(), vec![first, second]);
    }

    #[test]
    fn a_missing_ledger_reads_as_empty() {
        assert!(Ledger::read(&scratch("missing.jsonl")).unwrap().is_empty());
    }
}
