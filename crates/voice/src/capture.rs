use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::audio::rms;
use crate::{Audio, VoiceError};

/// The default microphone, open only between `start` and `stop`.
///
/// A dedicated thread owns the audio stream, because some platforms tie a
/// stream to the thread that made it. `Microphone` itself works from any
/// thread.
pub struct Microphone {
    commands: mpsc::Sender<Command>,
    /// Loudness of the latest buffer, as f32 bits.
    level: Arc<AtomicU32>,
}

enum Command {
    Start,
    Stop(mpsc::Sender<Result<Audio, VoiceError>>),
}

impl Microphone {
    /// Prepares the microphone without opening it.
    pub fn new() -> Self {
        let (commands, inbox) = mpsc::channel();
        let level = Arc::new(AtomicU32::new(0));
        let meter = Arc::clone(&level);
        thread::Builder::new()
            .name("trice-microphone".into())
            .spawn(move || serve(inbox, &meter))
            .expect("the microphone thread could not start");
        Self { commands, level }
    }

    /// How loud the microphone is right now, as the RMS of its latest
    /// buffer (0 for silence, 1 for full scale). 0 while not recording.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }

    /// Opens the default microphone and starts recording.
    ///
    /// Returns at once; if the microphone cannot be opened, `stop` reports why.
    pub fn start(&self) {
        let _ = self.commands.send(Command::Start);
    }

    /// Stops recording, closes the microphone and returns what it heard.
    pub fn stop(&self) -> Result<Audio, VoiceError> {
        let gone = || VoiceError::Microphone("the microphone thread stopped".into());
        let (reply, answer) = mpsc::channel();
        self.commands
            .send(Command::Stop(reply))
            .map_err(|_| gone())?;
        answer.recv().map_err(|_| gone())?
    }
}

/// The name of the microphone that `Microphone::start` would open now.
pub fn default_microphone() -> Option<String> {
    let device = cpal::default_host().default_input_device()?;
    device.description().ok().map(|d| d.to_string())
}

impl Default for Microphone {
    fn default() -> Self {
        Self::new()
    }
}

struct Recording {
    stream: cpal::Stream,
    /// Interleaved, as the device delivers them.
    samples: Arc<Mutex<Vec<f32>>>,
    channels: u16,
    rate: u32,
}

fn serve(inbox: mpsc::Receiver<Command>, level: &Arc<AtomicU32>) {
    let mut current: Option<Result<Recording, VoiceError>> = None;
    for command in inbox {
        match command {
            Command::Start => {
                // Close a recording that was never stopped before opening the device again.
                drop(current.take());
                current = Some(open(level));
            }
            Command::Stop(reply) => {
                level.store(0, Ordering::Relaxed);
                let result = match current.take() {
                    Some(Ok(recording)) => {
                        drop(recording.stream);
                        let samples = std::mem::take(
                            &mut *recording.samples.lock().unwrap_or_else(|p| p.into_inner()),
                        );
                        Ok(Audio::new(&samples, recording.channels, recording.rate))
                    }
                    Some(Err(e)) => Err(e),
                    None => Err(VoiceError::NotRecording),
                };
                let _ = reply.send(result);
            }
        }
    }
}

fn open(level: &Arc<AtomicU32>) -> Result<Recording, VoiceError> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or(VoiceError::NoMicrophone)?;
    let supported = device.default_input_config().map_err(microphone)?;
    let config = supported.config();
    let channels = config.channels;
    let rate = config.sample_rate;
    let samples = Arc::new(Mutex::new(Vec::with_capacity(
        rate as usize * usize::from(channels) * 30,
    )));
    let sink = Arc::clone(&samples);
    let meter = Arc::clone(level);
    // A dropped buffer costs a few milliseconds of audio, which speech
    // recognition shrugs off; WASAPI reports one on most stream starts.
    let on_error = |e: cpal::Error| {
        if e.kind() != cpal::ErrorKind::Xrun {
            eprintln!("trice: microphone: {e}");
        }
    };

    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(
            config,
            move |data: &[f32], _: &cpal::InputCallbackInfo| push(&sink, &meter, data, |s| s),
            on_error,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            config,
            move |data: &[i16], _: &cpal::InputCallbackInfo| {
                push(&sink, &meter, data, |s| f32::from(s) / 32_768.0)
            },
            on_error,
            None,
        ),
        other => {
            return Err(VoiceError::Microphone(format!(
                "unsupported sample format {other:?}"
            )));
        }
    }
    .map_err(microphone)?;
    stream.play().map_err(microphone)?;
    Ok(Recording {
        stream,
        samples,
        channels,
        rate,
    })
}

/// Appends samples as they arrive, converted to f32, and measures them.
fn push<T: Copy>(sink: &Mutex<Vec<f32>>, level: &AtomicU32, data: &[T], to_f32: impl Fn(T) -> f32) {
    let mut samples = sink.lock().unwrap_or_else(|p| p.into_inner());
    let start = samples.len();
    samples.extend(data.iter().map(|&s| to_f32(s)));
    level.store(rms(&samples[start..]).to_bits(), Ordering::Relaxed);
}

fn microphone(e: cpal::Error) -> VoiceError {
    VoiceError::Microphone(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rms_measures_loudness() {
        assert_eq!(rms(&[]), 0.0);
        assert_eq!(rms(&[0.0; 64]), 0.0);
        assert!((rms(&[0.5, -0.5, 0.5, -0.5]) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn each_buffer_sets_the_level() {
        let sink = Mutex::new(Vec::new());
        let level = AtomicU32::new(0);
        push(&sink, &level, &[16_384i16, -16_384], |s| {
            f32::from(s) / 32_768.0
        });
        assert!((f32::from_bits(level.load(Ordering::Relaxed)) - 0.5).abs() < 1e-6);
        push(&sink, &level, &[0i16, 0], |s| f32::from(s) / 32_768.0);
        assert_eq!(f32::from_bits(level.load(Ordering::Relaxed)), 0.0);
        assert_eq!(sink.lock().unwrap().len(), 4);
    }
}
