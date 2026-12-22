use evdev::{EventType, KeyCode};
use rodio::{Source, buffer::SamplesBuffer};
use std::{fs::File, io::BufReader, path::Path, sync::mpsc, thread};

const DEFAULT_SOUNDS: &str = "/usr/share/keqsound/sounds";

type Error = Box<dyn std::error::Error>;

/// Decodes every `.ogg` in `dir` into memory once, so a key press only clones an `Arc`.
/// Pre-decoding is also required: rodio 0.23's ogg `Decoder` reports `current_span_len() == Some(0)`
/// before its first packet, which makes `Mixer::add` treat it as finished and play silence.
fn load_clips(dir: &Path) -> Result<Vec<SamplesBuffer>, Error> {
    let mut clips = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "ogg") {
            let dec = rodio::Decoder::new(BufReader::new(File::open(&path)?))?;
            let (channels, rate) = (dec.channels(), dec.sample_rate());
            let samples: Vec<f32> = dec.collect();
            clips.push(SamplesBuffer::new(channels, rate, trim_lead(&samples, channels.get().into(), rate.get())));
        }
    }
    if clips.is_empty() {
        return Err(format!("no .ogg files in {}", dir.display()).into());
    }
    Ok(clips)
}

/// Cuts the leading silence (the game clips start with ~130 ms of it) but keeps 5 ms before the first
/// sample above -40 dB, so the attack is not clipped. Cuts on a frame boundary to keep channels in order.
fn trim_lead(samples: &[f32], channels: usize, rate: u32) -> Vec<f32> {
    let first = samples.iter().position(|s| s.abs() > 0.01).unwrap_or(0);
    let start = (first / channels).saturating_sub(rate as usize / 200) * channels;
    samples[start..].to_vec()
}

fn main() -> Result<(), Error> {
    let dir = std::env::var("KEQSOUND_SOUNDS").unwrap_or_else(|_| DEFAULT_SOUNDS.into());
    let clips = load_clips(Path::new(&dir))?;

    let (tx, rx) = mpsc::channel();
    for (_, mut kbd) in
        evdev::enumerate().filter(|(_, d)| d.supported_keys().is_some_and(|k| k.contains(KeyCode::KEY_A)))
    {
        eprintln!("watching {}", kbd.name().unwrap_or("unnamed device"));
        let tx = tx.clone();
        thread::spawn(move || {
            // A read error means the device was unplugged: let the thread end.
            while let Ok(events) = kbd.fetch_events() {
                // value 1 = press, 0 = release, 2 = autorepeat
                if events.filter(|ev| ev.event_type() == EventType::KEY && ev.value() == 1).count() > 0
                    && tx.send(()).is_err()
                {
                    return;
                }
            }
        });
    }
    drop(tx);

    // rodio defaults to ~50 ms of buffer. Smaller is snappier but can crackle on some systems, so it is a knob.
    let frames = std::env::var("KEQSOUND_BUFFER").ok().and_then(|v| v.parse().ok()).unwrap_or(512);
    let mut sink = rodio::DeviceSinkBuilder::from_default_device()?
        .with_buffer_size(rodio::cpal::BufferSize::Fixed(frames))
        .open_stream()
        .or_else(|e| {
            eprintln!("buffer of {frames} frames refused ({e}), using rodio's default");
            rodio::DeviceSinkBuilder::open_default_sink()
        })?;
    sink.log_on_drop(false);

    // ponytail: keyboards are only scanned at startup; restart after plugging one in
    let mut presses = rx.iter().peekable();
    if presses.peek().is_none() {
        return Err("no readable keyboard in /dev/input (is your user in the input group?)".into());
    }
    for () in presses {
        sink.mixer().add(clips[fastrand::usize(..clips.len())].clone());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_lead_keeps_5ms_on_frame_boundary() {
        // stereo at 1000 Hz: 5 ms = 5 frames. Loud sample at frame 20, right channel.
        let mut s = vec![0.0; 100];
        s[41] = 0.5;
        let t = trim_lead(&s, 2, 1000);
        assert_eq!(t.len(), 100 - 30); // starts at frame 15
        assert_eq!(t[11], 0.5);
        assert_eq!(trim_lead(&[0.0; 4], 2, 1000).len(), 4); // all silent: unchanged
    }

    /// Pushes every clip through a mixer the way `main` does and checks that audible samples come out.
    #[test]
    fn every_clip_plays_through_mixer() {
        let clips = load_clips(&Path::new(env!("CARGO_MANIFEST_DIR")).join("asset/sounds")).unwrap();
        for clip in clips {
            let (mixer, out) = rodio::mixer::mixer(std::num::NonZero::new(2).unwrap(), clip.sample_rate());
            mixer.add(clip);
            assert!(out.fold(0f32, |peak, s| peak.max(s.abs())) > 0.01);
        }
    }
}
