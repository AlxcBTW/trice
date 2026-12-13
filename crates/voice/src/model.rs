//! Speech recognition with NVIDIA Parakeet TDT, run through ONNX Runtime.
//!
//! The model comes as three networks. The preprocessor turns a waveform into
//! log-mel features, the encoder turns those into one vector per 80 ms frame,
//! and the decoder-joint network reads the frames one step at a time. At each
//! step it names the next word piece and how many frames to move ahead.
//!
//! The export and the decoding follow istupakov/onnx-asr (MIT) and
//! cjpais/transcribe-rs (MIT).

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::time::{Duration, Instant};

use ort::session::builder::GraphOptimizationLevel;
use ort::session::{RunOptions, Session, SessionOutputs};
use ort::value::{PrimitiveTensorElementType, TensorRef};

use crate::audio::rms;
use crate::{Audio, VoiceError};

/// The speech model: Parakeet TDT 0.6B v3, int8, which covers 25 European
/// languages including English and German.
pub const MODEL_NAME: &str = "parakeet-tdt-0.6b-v3-int8";

/// Where the model files come from, pinned to one revision.
const SOURCE: &str = "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/resolve/8f23f0c03c8761650bdb5b40aaf3e40d2c15f1ce";

/// Every file of the model with its exact size, so a cut-off download is never used.
const FILES: [(&str, u64); 4] = [
    ("nemo128.onnx", 139_764),
    ("vocab.txt", 93_939),
    ("decoder_joint-model.int8.onnx", 18_202_004),
    ("encoder-model.int8.onnx", 652_183_999),
];

/// Silence put before the speech, 250 ms: the model misses a first word that
/// starts right at the edge of the recording.
const LEAD_IN: usize = 4_000;

/// The most word pieces the decoder may name for one frame before moving on.
const MAX_PIECES_PER_FRAME: usize = 10;

/// The longest speech the encoder takes at once, 30 s. Its working memory
/// grows with the square of the length (2.4 GB for two minutes), so longer
/// speech is recognised in pieces.
const LONGEST_PIECE: usize = 30 * 16_000;

/// Where a piece may end: within its last 5 s, at the quietest moment, so
/// a cut falls between words.
const CUT_WINDOW: usize = 5 * 16_000;

/// The span whose loudness places a cut, 100 ms.
const QUIET_SPAN: usize = 1_600;

/// Makes sure the complete model is in `folder`, downloading what is missing.
///
/// `progress` is told the name, the bytes so far and the size of each file:
/// once before it downloads (0 bytes), then about every 200 ms while bytes
/// arrive, and once more when the file is whole.
pub fn ensure_model(
    folder: &Path,
    mut progress: impl FnMut(&str, u64, u64),
) -> Result<(), VoiceError> {
    fs::create_dir_all(folder).map_err(download)?;
    for (name, size) in FILES {
        let path = folder.join(name);
        if complete(&path, size) {
            continue;
        }
        progress(name, 0, size);
        let partial = folder.join(format!("{name}.partial"));
        let mut response = ureq::get(format!("{SOURCE}/{name}"))
            .call()
            .map_err(download)?;
        let mut file = fs::File::create(&partial).map_err(download)?;
        let mut body = response.body_mut().as_reader();
        let mut chunk = vec![0; 64 * 1024];
        let mut written = 0u64;
        let mut told = Instant::now();
        loop {
            let read = body.read(&mut chunk).map_err(download)?;
            if read == 0 {
                break;
            }
            file.write_all(&chunk[..read]).map_err(download)?;
            written += read as u64;
            if told.elapsed() >= Duration::from_millis(200) {
                progress(name, written, size);
                told = Instant::now();
            }
        }
        drop(file);
        progress(name, written, size);
        if written != size {
            let _ = fs::remove_file(&partial);
            return Err(VoiceError::Download(format!(
                "{name}: expected {size} bytes, got {written}"
            )));
        }
        fs::rename(&partial, &path).map_err(download)?;
    }
    Ok(())
}

/// The model files that are absent from `folder` or incomplete.
pub fn missing_model_files(folder: &Path) -> Vec<&'static str> {
    FILES
        .iter()
        .filter(|(name, size)| !complete(&folder.join(name), *size))
        .map(|(name, _)| *name)
        .collect()
}

fn complete(path: &Path, size: u64) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() == size)
}

/// Turns speech into text on the device.
pub struct Transcriber {
    preprocessor: Session,
    encoder: Session,
    decoder: Session,
    /// Word pieces by id; a piece that starts a word begins with a space.
    pieces: Vec<String>,
    blank: i32,
    /// Shapes of the decoder's two recurrent states.
    states: [[i64; 3]; 2],
    /// Runs the encoder so that its working memory, which grows with the
    /// length of speech, goes back to the system afterwards.
    shrinking: RunOptions,
}

impl Transcriber {
    /// Loads the model from `folder` and runs it once, so the first real
    /// transcription is as fast as later ones. This takes a few seconds; do it once.
    pub fn load(folder: &Path) -> Result<Self, VoiceError> {
        // Speech stays on the device, and so does how the model is used.
        let environment = ort::init()
            .with_name("trice")
            .with_telemetry(false)
            .build()
            .map_err(model)?;
        let open = |file: &str| -> Result<Session, VoiceError> {
            Session::builder(&environment)
                .map_err(model)?
                .with_optimization_level(GraphOptimizationLevel::Level3)
                .map_err(model)?
                .commit_from_file(folder.join(file))
                .map_err(model)
        };
        let decoder = open("decoder_joint-model.int8.onnx")?;
        let states = [
            state_shape(&decoder, "input_states_1")?,
            state_shape(&decoder, "input_states_2")?,
        ];
        let (pieces, blank) = read_vocabulary(&folder.join("vocab.txt"))?;
        let mut shrinking = RunOptions::new().map_err(model)?;
        shrinking
            .set("memory.enable_memory_arena_shrinkage", "cpu:0")
            .map_err(model)?;
        let mut transcriber = Self {
            preprocessor: open("nemo128.onnx")?,
            encoder: open("encoder-model.int8.onnx")?,
            decoder,
            pieces,
            blank,
            states,
            shrinking,
        };
        transcriber.transcribe(&Audio::new(&[0.0; 16_000], 1, 16_000))?;
        Ok(transcriber)
    }

    /// Returns what was said in `audio`, or an empty string if nothing was.
    /// Speech longer than 30 s is recognised piece by piece, which also
    /// keeps the time it takes growing in step with its length.
    pub fn transcribe(&mut self, audio: &Audio) -> Result<String, VoiceError> {
        let mut text = String::new();
        for piece in pieces(audio.samples()) {
            let words = self.recognise(piece)?;
            if !text.is_empty() && !words.is_empty() {
                text.push(' ');
            }
            text.push_str(&words);
        }
        Ok(text)
    }

    /// What was said in `samples`, at most 30 s of them.
    fn recognise(&mut self, samples: &[f32]) -> Result<String, VoiceError> {
        if samples.is_empty() {
            return Ok(String::new());
        }
        let mut wave = vec![0.0; LEAD_IN];
        wave.extend_from_slice(samples);
        let frames = self.encode(&wave)?;
        let ids = self.decode(&frames)?;
        Ok(detokenize(
            ids.iter()
                .filter_map(|&id| self.pieces.get(id as usize))
                .map(String::as_str),
        ))
    }

    /// Runs the preprocessor and the encoder.
    fn encode(&mut self, wave: &[f32]) -> Result<Frames, VoiceError> {
        let wave_len = [wave.len() as i64];
        let features = self
            .preprocessor
            .run_with_options(ort::inputs![
                "waveforms" => TensorRef::from_array_view(([1, wave.len()], wave)).map_err(model)?,
                "waveforms_lens" => TensorRef::from_array_view(([1], &wave_len[..])).map_err(model)?,
            ], &self.shrinking)
            .map_err(model)?;
        let (feature_shape, feature_data) = features
            .get("features")
            .ok_or_else(|| missing("features"))?
            .try_extract_tensor::<f32>()
            .map_err(model)?;
        let feature_len: &[i64] = tensor(&features, "features_lens")?;

        let encoded = self
            .encoder
            .run_with_options(ort::inputs![
                "audio_signal" => TensorRef::from_array_view((feature_shape.clone(), feature_data)).map_err(model)?,
                "length" => TensorRef::from_array_view(([1], feature_len)).map_err(model)?,
            ], &self.shrinking)
            .map_err(model)?;
        let (shape, data) = encoded
            .get("outputs")
            .ok_or_else(|| missing("outputs"))?
            .try_extract_tensor::<f32>()
            .map_err(model)?;
        let lengths: &[i64] = tensor(&encoded, "encoded_lengths")?;

        // The encoder writes [batch, width, frames]; the decoder wants one
        // contiguous vector per frame.
        let &[_, width, total] = &shape[..] else {
            return Err(VoiceError::Model(format!(
                "unexpected encoder output {shape:?}"
            )));
        };
        let (width, total) = (width as usize, total as usize);
        let count = lengths.first().map_or(total, |&n| (n as usize).min(total));
        let mut by_frame = vec![0.0; count * width];
        for (d, row) in data.chunks_exact(total).take(width).enumerate() {
            for (t, &value) in row.iter().take(count).enumerate() {
                by_frame[t * width + d] = value;
            }
        }
        Ok(Frames {
            data: by_frame,
            width,
        })
    }

    /// Reads the frames with the decoder-joint network.
    fn decode(&mut self, frames: &Frames) -> Result<Vec<i32>, VoiceError> {
        let decoder = &mut self.decoder;
        let (blank, vocabulary) = (self.blank, self.pieces.len());
        let [shape_1, shape_2] = self.states;
        let mut state_1 = vec![0.0f32; shape_1.iter().product::<i64>() as usize];
        let mut state_2 = vec![0.0f32; shape_2.iter().product::<i64>() as usize];
        let width = frames.width;

        greedy_decode(frames.count(), blank, |t, last| {
            let target = [last];
            let outputs = decoder
                .run(ort::inputs![
                    "encoder_outputs" => TensorRef::from_array_view(([1, width, 1], frames.get(t))).map_err(model)?,
                    "targets" => TensorRef::from_array_view(([1, 1], &target[..])).map_err(model)?,
                    "target_length" => TensorRef::from_array_view(([1], &[1i32][..])).map_err(model)?,
                    "input_states_1" => TensorRef::from_array_view((shape_1, &state_1[..])).map_err(model)?,
                    "input_states_2" => TensorRef::from_array_view((shape_2, &state_2[..])).map_err(model)?,
                ])
                .map_err(model)?;
            // The joint output holds a score per word piece, then a score
            // per duration (0 to 4 frames).
            let scores: &[f32] = tensor(&outputs, "outputs")?;
            let (pieces, durations) = scores.split_at(vocabulary.min(scores.len()));
            let piece = argmax(pieces) as i32;
            if piece != blank {
                state_1.copy_from_slice(tensor(&outputs, "output_states_1")?);
                state_2.copy_from_slice(tensor(&outputs, "output_states_2")?);
            }
            Ok((piece, argmax(durations)))
        })
    }
}

/// Encoder output, one vector of `width` values per 80 ms frame.
struct Frames {
    data: Vec<f32>,
    width: usize,
}

impl Frames {
    fn count(&self) -> usize {
        self.data.len() / self.width.max(1)
    }

    fn get(&self, t: usize) -> &[f32] {
        &self.data[t * self.width..(t + 1) * self.width]
    }
}

/// Greedy decoding for a token-and-duration transducer.
///
/// `joint(frame, last_piece)` names the next piece and how many frames to
/// move ahead. A blank always moves at least one frame, and a frame never
/// yields more than `MAX_PIECES_PER_FRAME` pieces, so decoding ends. A
/// frame that reaches that many is caught in a loop, as on speech cut off
/// mid-word ("the F the F the"), and its pieces are dropped.
fn greedy_decode(
    frames: usize,
    blank: i32,
    mut joint: impl FnMut(usize, i32) -> Result<(i32, usize), VoiceError>,
) -> Result<Vec<i32>, VoiceError> {
    let mut pieces = Vec::new();
    let (mut t, mut emitted) = (0, 0);
    while t < frames {
        let last = pieces.last().copied().unwrap_or(blank);
        let (piece, skip) = joint(t, last)?;
        if piece != blank {
            pieces.push(piece);
            emitted += 1;
        }
        if emitted == MAX_PIECES_PER_FRAME {
            pieces.truncate(pieces.len() - emitted);
        }
        if skip > 0 {
            t += skip;
            emitted = 0;
        } else if piece == blank || emitted == MAX_PIECES_PER_FRAME {
            t += 1;
            emitted = 0;
        }
    }
    Ok(pieces)
}

/// Joins word pieces into text.
///
/// A piece that starts a word begins with a space. That space survives only
/// before a letter or digit, so "Hello" "," becomes "Hello," and the text
/// never starts with a space.
fn detokenize<'a>(pieces: impl Iterator<Item = &'a str>) -> String {
    let joined: String = pieces.collect();
    let mut text = String::with_capacity(joined.len());
    let mut chars = joined.chars().peekable();
    while let Some(c) = chars.next() {
        if !c.is_whitespace() {
            text.push(c);
        } else if !text.is_empty()
            && chars
                .peek()
                .is_some_and(|&n| n.is_alphanumeric() || n == '_')
        {
            text.push(' ');
        }
    }
    text
}

/// Reads `vocab.txt`: one "piece id" per line, "▁" marking a word start.
fn read_vocabulary(path: &Path) -> Result<(Vec<String>, i32), VoiceError> {
    let text = fs::read_to_string(path).map_err(model)?;
    let mut pieces = Vec::new();
    let mut blank = None;
    for line in text.lines() {
        let Some((piece, id)) = line.trim_end().rsplit_once(' ') else {
            continue;
        };
        let Ok(id) = id.parse::<usize>() else {
            continue;
        };
        if pieces.len() <= id {
            pieces.resize(id + 1, String::new());
        }
        if piece == "<blk>" {
            blank = Some(id as i32);
        }
        pieces[id] = piece.replace('\u{2581}', " ");
    }
    let blank = blank.ok_or_else(|| VoiceError::Model("the vocabulary has no <blk>".into()))?;
    Ok((pieces, blank))
}

/// The shape of a decoder state for a batch of one.
fn state_shape(decoder: &Session, name: &str) -> Result<[i64; 3], VoiceError> {
    let shape = decoder
        .inputs()
        .iter()
        .find(|input| input.name() == name)
        .and_then(|input| input.dtype().tensor_shape())
        .ok_or_else(|| missing(name))?;
    match shape[..] {
        [layers, _, size] => Ok([layers, 1, size]),
        _ => Err(VoiceError::Model(format!(
            "unexpected shape of {name}: {shape:?}"
        ))),
    }
}

fn tensor<'a, T: PrimitiveTensorElementType>(
    outputs: &'a SessionOutputs<'_>,
    name: &str,
) -> Result<&'a [T], VoiceError> {
    let value = outputs.get(name).ok_or_else(|| missing(name))?;
    let (_, data) = value.try_extract_tensor::<T>().map_err(model)?;
    Ok(data)
}

fn argmax(values: &[f32]) -> usize {
    let mut best = 0;
    for (i, &value) in values.iter().enumerate() {
        if value > values[best] {
            best = i;
        }
    }
    best
}

fn missing(name: &str) -> VoiceError {
    VoiceError::Model(format!("the model has no tensor named {name}"))
}

fn model(e: impl std::fmt::Display) -> VoiceError {
    VoiceError::Model(e.to_string())
}

fn download(e: impl std::fmt::Display) -> VoiceError {
    VoiceError::Download(e.to_string())
}

/// Splits `samples` into pieces of at most 30 s, each cut at the quietest
/// moment of the 5 s before the limit.
fn pieces(samples: &[f32]) -> Vec<&[f32]> {
    let mut pieces = Vec::new();
    let mut rest = samples;
    while rest.len() > LONGEST_PIECE {
        let window = LONGEST_PIECE - CUT_WINDOW..LONGEST_PIECE;
        let quietest = rest[window.clone()]
            .chunks(QUIET_SPAN)
            .enumerate()
            .min_by(|(_, a), (_, b)| rms(a).total_cmp(&rms(b)))
            .map_or(0, |(span, _)| span * QUIET_SPAN + QUIET_SPAN / 2);
        let (piece, after) = rest.split_at(window.start + quietest);
        pieces.push(piece);
        rest = after;
    }
    pieces.push(rest);
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_speech_is_one_piece() {
        let speech = vec![0.1; LONGEST_PIECE];
        assert_eq!(pieces(&speech), [&speech[..]]);
        assert_eq!(pieces(&[]), [&[] as &[f32]]);
    }

    #[test]
    fn long_speech_is_cut_where_it_is_quiet() {
        // 70 s of sound with a pause at 27 s.
        let pause = 27 * 16_000;
        let mut speech = vec![0.1; 70 * 16_000];
        speech[pause..pause + 4_000].fill(0.0);
        let cut = pieces(&speech);
        assert_eq!(cut.len(), 3);
        assert!((pause..pause + 4_000).contains(&cut[0].len()));
        assert!(cut.iter().all(|piece| piece.len() <= LONGEST_PIECE));
        assert_eq!(cut.concat(), speech);
    }

    const BLANK: i32 = 99;

    /// Plays back a fixed script of joint outputs and records which frames were read.
    fn run(frames: usize, script: &[(i32, usize)]) -> (Vec<i32>, Vec<usize>) {
        let mut visited = Vec::new();
        let mut steps = script.iter().copied();
        let pieces = greedy_decode(frames, BLANK, |t, _| {
            visited.push(t);
            Ok(steps.next().unwrap_or((BLANK, 1)))
        })
        .unwrap();
        (pieces, visited)
    }

    #[test]
    fn durations_skip_frames() {
        let (pieces, visited) = run(6, &[(5, 2), (BLANK, 3), (BLANK, 1)]);
        assert_eq!(pieces, vec![5]);
        assert_eq!(visited, vec![0, 2, 5]);
    }

    #[test]
    fn a_blank_without_duration_still_moves_one_frame() {
        let (pieces, visited) = run(2, &[(BLANK, 0), (BLANK, 0)]);
        assert!(pieces.is_empty());
        assert_eq!(visited, vec![0, 1]);
    }

    #[test]
    fn a_frame_may_yield_several_pieces() {
        let (pieces, visited) = run(2, &[(1, 0), (2, 0), (BLANK, 1), (3, 1)]);
        assert_eq!(pieces, vec![1, 2, 3]);
        assert_eq!(visited, vec![0, 0, 0, 1]);
    }

    #[test]
    fn a_stuck_model_still_finishes() {
        let pieces = greedy_decode(3, BLANK, |_, _| Ok((7, 0))).unwrap();
        assert!(pieces.is_empty());
    }

    #[test]
    fn a_looping_frame_loses_its_pieces_and_earlier_frames_keep_theirs() {
        let mut script = vec![(1, 1)];
        script.extend([(2, 0), (3, 0)].repeat(MAX_PIECES_PER_FRAME / 2));
        let (pieces, visited) = run(3, &script);
        assert_eq!(pieces, vec![1]);
        assert_eq!(visited.last(), Some(&2));
    }

    #[test]
    fn the_last_piece_is_fed_back() {
        let mut seen = Vec::new();
        greedy_decode(1, BLANK, |_, last| {
            seen.push(last);
            Ok(if seen.len() < 3 {
                (seen.len() as i32, 0)
            } else {
                (BLANK, 1)
            })
        })
        .unwrap();
        assert_eq!(seen, vec![BLANK, 1, 2]);
    }

    #[test]
    fn pieces_join_into_words_and_punctuation() {
        let text = detokenize([" Hello", ",", " wor", "ld", "."].into_iter());
        assert_eq!(text, "Hello, world.");
    }

    #[test]
    fn umlauts_count_as_letters() {
        let text = detokenize([" Grüße", " über", " Ärger", "!"].into_iter());
        assert_eq!(text, "Grüße über Ärger!");
    }

    #[test]
    fn argmax_takes_the_first_of_equal_scores() {
        assert_eq!(argmax(&[0.1, 0.9, 0.9, -1.0]), 1);
        assert_eq!(argmax(&[]), 0);
    }
}
