//! A recording made in the settings window: checked, cut to the speech and
//! kept as `take.wav` in the data folder until a voice is made of it.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use bluetts_voices::write_whole;

/// The model reads up to nine seconds; a few words make a voice, if a rougher one.
const SHORTEST: f32 = 1.0;
/// The level of a stretch of sound above which someone is speaking.
const SPEECH: f32 = 0.01;

/// The speech in `samples`, with a little of what surrounds it.
/// Fails, saying why, on a take that would make a poor voice.
pub fn check(samples: &[f32], rate: u32) -> Result<Vec<f32>> {
    // 20 ms stretches; three loud ones in a row, so a click is not speech.
    let window = (rate as usize / 50).max(1);
    let loud: Vec<bool> = samples
        .chunks(window)
        .map(|w| (w.iter().map(|s| s * s).sum::<f32>() / w.len() as f32).sqrt() > SPEECH)
        .collect();
    let spoken = |run: &[bool]| run.iter().all(|&l| l);
    let quiet = "the take is too quiet: move closer to the microphone, or check which one Windows uses";
    let (Some(first), Some(last)) = (loud.windows(3).position(spoken), loud.windows(3).rposition(spoken)) else {
        bail!(quiet);
    };
    let (start, end) = (first * window, ((last + 3) * window).min(samples.len()));
    let speech = &samples[start..end];
    if speech.iter().fold(0.0f32, |peak, s| peak.max(s.abs())) < 0.05 {
        bail!(quiet);
    }
    if speech.iter().filter(|s| s.abs() >= 0.99).count() * 100 > speech.len() {
        bail!("the take is too loud: move back from the microphone and record again");
    }
    if (speech.len() as f32) < SHORTEST * rate as f32 {
        bail!("the take is too short: say a little more, or choose One sentence");
    }
    // A soft first sound is under the level of speech, so more stays before.
    let (before, after) = (rate as usize * 2 / 5, rate as usize / 5);
    Ok(samples[start.saturating_sub(before)..(end + after).min(samples.len())].to_vec())
}

/// A mono 16-bit WAV file of `pcm` at `rate`.
pub fn wav_of(pcm: &[u8], rate: u32) -> Vec<u8> {
    let data = u32::try_from(pcm.len()).unwrap_or(u32::MAX - 36);
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 2).to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(data.to_le_bytes());
    wav.extend(pcm);
    wav
}

pub fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let pcm: Vec<u8> =
        samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()).collect();
    wav_of(&pcm, rate)
}

pub fn path(home: &Path) -> PathBuf {
    home.join("take.wav")
}

/// Keeps the take if it will do. Either way an earlier one is gone.
pub fn save(home: &Path, samples: &[f32], rate: u32) -> Result<()> {
    drop_take(home).context("remove the earlier take")?;
    let kept = check(samples, rate)?;
    write_whole(&path(home), &wav(&kept, rate)).context("keep the take")
}

/// Removes the take: it is the user's voice, and is not kept around.
pub fn drop_take(home: &Path) -> io::Result<()> {
    match fs::remove_file(path(home)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
