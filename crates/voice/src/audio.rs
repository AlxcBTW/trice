use std::path::Path;
use std::time::Duration;

use crate::VoiceError;

/// The sample rate the speech model expects.
const RATE: u32 = 16_000;

/// Below this level (-60 dBFS) a sample is digital silence: even a quiet room
/// is louder through an open microphone.
const SILENCE: f32 = 0.001;

/// Speech as the model wants it: mono samples at 16 kHz.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Audio {
    samples: Vec<f32>,
}

impl Audio {
    /// Takes interleaved samples with `channels` channels at `rate` Hz,
    /// mixes them down to mono and resamples them to 16 kHz.
    pub fn new(interleaved: &[f32], channels: u16, rate: u32) -> Self {
        let channels = usize::from(channels.max(1));
        let mono: Vec<f32> = interleaved
            .chunks(channels)
            .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
            .collect();
        Self {
            samples: resample(&mono, rate),
        }
    }

    /// Reads a WAV file of any sample rate and channel count.
    pub fn from_wav(path: &Path) -> Result<Self, VoiceError> {
        let file = |e: hound::Error| VoiceError::File(format!("{}: {e}", path.display()));
        let mut reader = hound::WavReader::open(path).map_err(file)?;
        let spec = reader.spec();
        let samples: Vec<f32> = match spec.sample_format {
            hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>(),
            hound::SampleFormat::Int => {
                let full_scale = (1u64 << (spec.bits_per_sample.max(1) - 1)) as f32;
                reader
                    .samples::<i32>()
                    .map(|s| s.map(|s| s as f32 / full_scale))
                    .collect::<Result<_, _>>()
            }
        }
        .map_err(file)?;
        Ok(Self::new(&samples, spec.channels, spec.sample_rate))
    }

    /// How long the audio lasts.
    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.samples.len() as f64 / f64::from(RATE))
    }

    /// Whether the audio is digital silence, as from a muted microphone.
    pub fn is_silent(&self) -> bool {
        self.samples.iter().all(|s| s.abs() < SILENCE)
    }

    /// Root mean square loudness, from 0 (silence) to 1 (full scale).
    pub fn rms(&self) -> f32 {
        rms(&self.samples)
    }

    pub(crate) fn samples(&self) -> &[f32] {
        &self.samples
    }
}

/// Converts `input` from `rate` Hz to 16 kHz.
///
/// Downsampling averages the input samples that fall into each output
/// sample, which also damps frequencies the lower rate cannot hold.
/// Upsampling interpolates linearly.
/// Root mean square: how loud samples are, from 0 to 1.
pub(crate) fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    power.sqrt()
}

fn resample(input: &[f32], rate: u32) -> Vec<f32> {
    if rate == RATE || rate == 0 || input.is_empty() {
        return input.to_vec();
    }
    let ratio = f64::from(rate) / f64::from(RATE);
    let len = (input.len() as f64 / ratio) as usize;
    if ratio > 1.0 {
        (0..len)
            .map(|i| {
                let start = (i as f64 * ratio) as usize;
                let end = (((i + 1) as f64 * ratio) as usize).clamp(start + 1, input.len());
                let window = &input[start..end];
                window.iter().sum::<f32>() / window.len() as f32
            })
            .collect()
    } else {
        (0..len)
            .map(|i| {
                let position = i as f64 * ratio;
                let j = position as usize;
                let fraction = (position - j as f64) as f32;
                let a = input[j];
                let b = input.get(j + 1).copied().unwrap_or(a);
                a + (b - a) * fraction
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_khz_passes_through() {
        let input = [0.1, -0.2, 0.3];
        assert_eq!(resample(&input, 16_000), input);
    }

    #[test]
    fn forty_eight_khz_keeps_a_third_of_the_samples() {
        let input = vec![0.5; 48_000];
        let output = resample(&input, 48_000);
        assert_eq!(output.len(), 16_000);
        assert!(output.iter().all(|&s| (s - 0.5).abs() < 1e-6));
    }

    #[test]
    fn forty_four_one_khz_keeps_the_duration() {
        let output = resample(&vec![0.0; 44_100], 44_100);
        assert_eq!(output.len(), 16_000);
    }

    #[test]
    fn downsampling_averages_each_window() {
        let output = resample(&[0.0, 0.3, 0.6, 1.0, 1.0, 1.0], 48_000);
        assert_eq!(output.len(), 2);
        assert!((output[0] - 0.3).abs() < 1e-6);
        assert!((output[1] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn eight_khz_is_interpolated_up() {
        let output = resample(&[0.0, 1.0], 8_000);
        assert_eq!(output, vec![0.0, 0.5, 1.0, 1.0]);
    }

    #[test]
    fn a_muted_microphone_is_silent_and_a_quiet_room_is_not() {
        assert!(Audio::new(&[0.0, 0.0003, -0.0002], 1, 16_000).is_silent());
        assert!(!Audio::new(&[0.0, 0.004, -0.002], 1, 16_000).is_silent());
    }

    #[test]
    fn stereo_is_mixed_down_to_mono() {
        let audio = Audio::new(&[1.0, 0.0, 0.5, 0.5], 2, 16_000);
        assert_eq!(audio.samples(), &[0.5, 0.5]);
    }

    #[test]
    fn duration_follows_the_sample_count() {
        let audio = Audio::new(&vec![0.0; 32_000], 1, 16_000);
        assert_eq!(audio.duration(), Duration::from_secs(2));
    }
}
