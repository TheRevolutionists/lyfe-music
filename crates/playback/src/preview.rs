//! One-shot preview of a sound (the sample browser's "listen before you add"), on its own small
//! output stream so it plays whether or not the session is playing.
//!
//! The decoded audio is moved into the callback once; the callback only copies samples and never
//! allocates, locks or logs. Dropping the [`Preview`] stops it.

use crate::devices::AudioConfig;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A sound playing on the output device. Keep it alive while it plays; drop it to stop.
pub struct Preview {
    _stream: cpal::Stream,
    done: Arc<AtomicBool>,
}

impl Preview {
    /// Open the output device, ask `decode` for the sound at the device's rate (channels of
    /// samples, any count), and start playing it once.
    pub fn play(cfg: &AudioConfig, decode: impl FnOnce(u32) -> Result<Vec<Vec<f32>>, String>) -> Result<Preview, String> {
        let (device, config, format, _name, _range) = crate::stream::open_device(48_000, 2, cfg)?;
        let channels = decode(config.sample_rate)?;
        if channels.is_empty() || channels.iter().all(Vec::is_empty) {
            return Err("no audio".into());
        }
        let done = Arc::new(AtomicBool::new(false));
        let sound: Arc<[Vec<f32>]> = channels.into();
        let stream = match format {
            cpal::SampleFormat::F32 => build::<f32>(&device, &config, &sound, &done),
            cpal::SampleFormat::I32 => build::<i32>(&device, &config, &sound, &done),
            cpal::SampleFormat::I16 => build::<i16>(&device, &config, &sound, &done),
            other => return Err(format!("unsupported device sample format {other:?}")),
        }
        .map_err(|e| e.to_string())?;
        if !crate::stream::start_stream(&stream) {
            return Err("the audio device would not start".into());
        }
        Ok(Preview { _stream: stream, done })
    }

    /// Whether the whole sound has played.
    pub fn finished(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }
}

fn build<T>(device: &cpal::Device, config: &cpal::StreamConfig, sound: &Arc<[Vec<f32>]>, done: &Arc<AtomicBool>) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    use cpal::traits::DeviceTrait;
    let out_ch = usize::from(config.channels.max(1));
    let (sound, done) = (Arc::clone(sound), Arc::clone(done));
    let frames = sound.iter().map(Vec::len).max().unwrap_or(0);
    let mut pos = 0usize;
    device.build_output_stream(
        *config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            for frame in data.chunks_mut(out_ch) {
                for (c, o) in frame.iter_mut().enumerate() {
                    // Mono plays on every output; stereo maps L/R, extra outputs stay silent.
                    let src = if sound.len() == 1 { sound.first() } else { sound.get(c) };
                    let x = src.and_then(|s| s.get(pos)).copied().unwrap_or(0.0);
                    *o = T::from_sample(x);
                }
                if pos < frames {
                    pos += 1;
                } else {
                    done.store(true, Ordering::Relaxed);
                }
            }
        },
        |e: cpal::Error| log::warn!("preview stream error: {e}"),
        None,
    )
}
