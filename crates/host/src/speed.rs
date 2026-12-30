//! How fast one run mode is on this computer.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::ensure;
use bluetts_voices::Voice;

use crate::speak::Synth;

/// Said first and not timed: a graphics card gets itself ready on it.
const WARM_UP: &str = "שלום, זו בדיקת מהירות.";
/// Two runs of three sentences, every one a different length.
const RUNS: [[&str; 3]; 2] = [
    [
        "הספר נמצא על השולחן ליד החלון.",
        "היום אנחנו בודקים כמה מהר הקול מדבר במחשב הזה, במשפט ארוך יותר.",
        "מחר בבוקר ניסע יחד לבקר את המשפחה בצפון הארץ.",
    ],
    [
        "אפשר לקבל כוס מים קרים בבקשה?",
        "כשהגשם הפסיק, יצאנו לטייל ברחובות העיר הישנה וחיפשנו בית קפה פתוח.",
        "המורה ביקשה מהתלמידים להכין את שיעורי הבית עד יום חמישי.",
    ],
];

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct Speed {
    pub load_secs: f32,
    /// Work per second of speech; less is faster.
    pub secs_per_audio_sec: f32,
}

/// Times a measurement is taken again because a program spoke during it.
const RETRIES: u32 = 3;

/// Measures, and again while `spoken` says a program was speaking meanwhile,
/// which would make the time too long. `None` when it never stopped.
pub fn undisturbed<T>(
    spoken: &AtomicU64,
    pause: Duration,
    mut measure: impl FnMut() -> anyhow::Result<T>,
) -> anyhow::Result<Option<T>> {
    for attempt in 0..=RETRIES {
        if attempt > 0 {
            std::thread::sleep(pause);
        }
        let asked = spoken.load(Ordering::Relaxed);
        let measured = measure()?;
        if spoken.load(Ordering::Relaxed) == asked {
            return Ok(Some(measured));
        }
    }
    Ok(None)
}

/// Loads `synth`, lets it warm up, and times two runs of new sentences. The
/// faster run counts: other programs can only make one slower.
pub fn measure(synth: &mut dyn Synth, voice: &Voice) -> anyhow::Result<Speed> {
    let started = Instant::now();
    synth.ready()?;
    let load_secs = started.elapsed().as_secs_f32();
    let mut time = |sentences: &[&str]| -> anyhow::Result<f32> {
        let mut samples = 0;
        let started = Instant::now();
        for sentence in sentences {
            synth.synth(sentence, "he", voice, 1.0, &mut |audio| {
                samples += audio.len();
                Ok(())
            })?;
        }
        let spent = started.elapsed().as_secs_f32();
        ensure!(samples > 0, "it made no sound");
        Ok(spent / (samples as f32 / 44_100.0))
    };
    time(&[WARM_UP])?;
    let mut best = time(&RUNS[0])?;
    best = best.min(time(&RUNS[1])?);
    Ok(Speed { load_secs, secs_per_audio_sec: best })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use super::undisturbed;

    /// A test during which a program speaks `times` times in a row.
    fn disturbed(times: u32) -> (Option<u32>, u32) {
        let spoken = AtomicU64::new(0);
        let mut runs = 0;
        let result = undisturbed(&spoken, Duration::ZERO, || {
            runs += 1;
            if runs <= times {
                spoken.fetch_add(1, Ordering::Relaxed);
            }
            Ok(runs)
        });
        (result.unwrap(), runs)
    }

    #[test]
    fn a_disturbed_measurement_is_quietly_taken_again() {
        assert_eq!(disturbed(0), (Some(1), 1));
        assert_eq!(disturbed(3), (Some(4), 4));
    }

    #[test]
    fn a_program_that_keeps_speaking_is_given_up_on() {
        assert_eq!(disturbed(100), (None, 4));
    }
}
