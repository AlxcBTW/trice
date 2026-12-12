use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Episode, Reaction};

/// The local record of every episode, one JSON object per line.
///
/// Lines are only ever appended, so the file survives a crash mid-write with
/// at most its last line damaged: `read` skips such a line, and `open`
/// ends it so the next line starts clean. A reaction,
/// learned later than its episode, gets a line of its own.
pub struct Log {
    file: File,
}

impl Log {
    /// Opens the log at `path` for appending, creating it and its folder if needed.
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

    /// Appends one episode and flushes it to disk.
    pub fn append(&mut self, episode: &Episode) -> io::Result<()> {
        self.write(episode)
    }

    /// Records the user's reaction to the episode that started at
    /// `started_at_ms`.
    pub fn react(&mut self, started_at_ms: u64, reaction: &Reaction) -> io::Result<()> {
        self.write(&Reacted {
            reaction_to: started_at_ms,
            reaction: reaction.clone(),
        })
    }

    fn write(&mut self, record: &impl Serialize) -> io::Result<()> {
        let mut line = serde_json::to_vec(record)?;
        line.push(b'\n');
        self.file.write_all(&line)?;
        self.file.flush()
    }

    /// Reads every episode in the log at `path`, each with the reaction
    /// recorded for it. A missing log is empty.
    pub fn read(path: &Path) -> io::Result<Vec<Episode>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut episodes = Vec::new();
        for line in BufReader::new(file).split(b'\n') {
            match serde_json::from_slice(&line?) {
                Ok(Line::Episode(episode)) => episodes.push(*episode),
                Ok(Line::Reacted(Reacted {
                    reaction_to,
                    reaction,
                })) => {
                    let episode = episodes
                        .iter_mut()
                        .rev()
                        .find(|e: &&mut Episode| e.started_at_ms == reaction_to);
                    if let Some(episode) = episode {
                        episode.reaction = Some(reaction);
                    }
                }
                Err(_) => {}
            }
        }
        Ok(episodes)
    }
}

/// A reaction, recorded after its episode.
#[derive(Serialize, Deserialize)]
struct Reacted {
    reaction_to: u64,
    reaction: Reaction,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Line {
    Episode(Box<Episode>),
    Reacted(Reacted),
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
            app: Some("Mail".into()),
            asked: false,
            text: text.into(),
            outcome,
            actions: Vec::new(),
            by_convention: false,
            by_routine: false,
            reaction: None,
            check: None,
            tokens: crate::Tokens::default(),
            pace: Default::default(),
            answer: None,
            trail: crate::Trail::default(),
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
        let first = episode(
            "Rename the file to draft",
            Outcome::Inserted("Rename the file to draft".into()),
        );
        let second = episode("", Outcome::Failed("no microphone".into()));

        let mut log = Log::open(&path).unwrap();
        log.append(&first).unwrap();
        log.append(&second).unwrap();

        assert_eq!(Log::read(&path).unwrap(), vec![first, second]);
    }

    #[test]
    fn a_reaction_joins_its_episode() {
        let path = scratch("reaction.jsonl");
        let mut first = episode(
            "see you Thursday",
            Outcome::Inserted("see you Thursday".into()),
        );
        let mut second = first.clone();
        second.started_at_ms += 5_000;

        let mut log = Log::open(&path).unwrap();
        log.append(&first).unwrap();
        log.append(&second).unwrap();
        let edited = Reaction::Edited {
            to: "see you Friday".into(),
        };
        log.react(first.started_at_ms, &edited).unwrap();

        first.reaction = Some(edited);
        second.reaction = None;
        assert_eq!(Log::read(&path).unwrap(), vec![first, second]);
    }

    #[test]
    fn the_final_words_of_an_acted_run_are_kept_and_old_lines_still_read() {
        let path = scratch("answer.jsonl");
        let mut asked = episode("write to Jamie", Outcome::Acted);
        asked.answer = Some("Did you mean Jaimy?".into());
        let mut log = Log::open(&path).unwrap();
        log.append(&asked).unwrap();
        let old = episode("older", Outcome::Acted);
        log.append(&old).unwrap();
        drop(log);
        // A line written before the field existed has none.
        let mut line = serde_json::to_value(&old).unwrap();
        assert!(line.as_object_mut().unwrap().remove("answer").is_none());
        fs::write(
            &path,
            format!("{}\n{line}\n", serde_json::to_string(&asked).unwrap()),
        )
        .unwrap();
        assert_eq!(Log::read(&path).unwrap(), vec![asked, old]);
    }

    #[test]
    fn a_missing_log_reads_as_empty() {
        let path = scratch("missing.jsonl");
        assert!(Log::read(&path).unwrap().is_empty());
    }

    #[test]
    fn a_damaged_line_is_skipped() {
        let path = scratch("damaged.jsonl");
        let kept = episode("hello", Outcome::Inserted("hello".into()));
        let mut log = Log::open(&path).unwrap();
        log.append(&kept).unwrap();
        // A crash in the middle of a line, cut inside a character.
        log.file.write_all(b"{\"text\":\"caf\xc3").unwrap();
        drop(log);
        let after = episode("again", Outcome::Inserted("again".into()));
        Log::open(&path).unwrap().append(&after).unwrap();

        assert_eq!(Log::read(&path).unwrap(), vec![kept, after]);
    }
}
