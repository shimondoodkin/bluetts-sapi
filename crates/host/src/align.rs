//! Where each spoken word starts, read from the model's own attention: for
//! every audio frame it says which symbol of the text is being spoken.

use std::ops::Range;

/// One word as the model said it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spoken {
    /// Sample it starts at.
    pub start: usize,
    /// Symbols in it, to tell which written word it came from.
    pub letters: u32,
}

/// The attention reaches a word a little before it is heard: 64 ms at
/// 44.1 kHz, measured against a speech recognizer.
const LATE: usize = 2822;

/// The likeliest symbol for each frame, starting at the first symbol, ending
/// at the last and never going back. Empty when the frames cannot reach it.
fn path(weights: &[f32], frames: usize, symbols: usize) -> Vec<usize> {
    if frames == 0 || symbols == 0 || 2 * (frames - 1) < symbols - 1 {
        return Vec::new();
    }
    let log = |f: usize, s: usize| (weights[f * symbols + s] + 1e-6).ln();
    let mut score = vec![f32::NEG_INFINITY; symbols];
    score[0] = log(0, 0);
    let mut back = vec![0u8; frames * symbols];
    for f in 1..frames {
        // Downwards, so each symbol still reads the last frame's scores.
        for s in (0..symbols).rev() {
            let (step, best) = (0..=2usize.min(s))
                .map(|step| (step, score[s - step]))
                .fold((0, f32::NEG_INFINITY), |a, b| if b.1 > a.1 { b } else { a });
            back[f * symbols + s] = step as u8;
            score[s] = best + log(f, s);
        }
    }
    let mut at = symbols - 1;
    let mut path = vec![at; frames];
    for f in (1..frames).rev() {
        at -= usize::from(back[f * symbols + at]);
        path[f - 1] = at;
    }
    path
}

/// When each word is said. `weights` is frames by symbols, `words` the symbols
/// of each word, `offset` the sample the first frame starts at.
pub fn spoken_words(
    weights: &[f32],
    frames: usize,
    symbols: usize,
    words: &[Range<usize>],
    samples_per_frame: f64,
    offset: usize,
) -> Vec<Spoken> {
    if weights.len() != frames * symbols {
        return Vec::new();
    }
    let path = path(weights, frames, symbols);
    if path.is_empty() {
        return Vec::new();
    }
    words
        .iter()
        .map(|word| {
            // Half way between the symbol before the word and its first.
            let target = word.start as f64 - 0.5;
            let after = path.partition_point(|&s| (s as f64) < target);
            let frame = match after {
                0 => 0.0,
                n if n == path.len() => (n - 1) as f64,
                n => {
                    let (a, b) = (path[n - 1] as f64, path[n] as f64);
                    (n - 1) as f64 + (target - a) / (b - a)
                }
            };
            Spoken {
                start: offset + (frame * samples_per_frame) as usize + LATE,
                letters: word.len() as u32,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `frames` rows, each looking at the symbol given for it.
    fn looking_at(at: &[usize], symbols: usize) -> Vec<f32> {
        let mut weights = vec![0.01; at.len() * symbols];
        for (frame, symbol) in at.iter().enumerate() {
            weights[frame * symbols + symbol] = 0.9;
        }
        weights
    }

    #[test]
    fn words_start_where_the_attention_reaches_them() {
        // Symbols: tag, "ab" (1, 2), space, "cd" (4, 5), tag.
        let weights = looking_at(&[0, 1, 1, 2, 2, 3, 4, 4, 5, 6], 7);
        let spoken = spoken_words(&weights, 10, 7, &[1..3, 4..6], 100.0, 1000);
        assert_eq!(spoken.iter().map(|s| s.letters).collect::<Vec<_>>(), [2, 2]);
        assert!((1000..=1100).contains(&(spoken[0].start - LATE)), "{spoken:?}");
        assert!((1500..=1600).contains(&(spoken[1].start - LATE)), "{spoken:?}");
    }

    #[test]
    fn a_stray_glance_elsewhere_does_not_move_a_word() {
        let weights = looking_at(&[0, 1, 5, 2, 2, 3, 1, 4, 5, 6], 7);
        let spoken = spoken_words(&weights, 10, 7, &[1..3, 4..6], 100.0, 0);
        assert!(spoken[0].start - LATE <= 100, "{spoken:?}");
        assert!((500..=700).contains(&(spoken[1].start - LATE)), "{spoken:?}");
    }

    #[test]
    fn too_few_frames_to_follow_the_text_gives_nothing() {
        let weights = looking_at(&[0, 1], 9);
        assert!(spoken_words(&weights, 2, 9, &[1..3], 100.0, 0).is_empty());
    }

    #[test]
    fn the_attention_runs_ahead_of_the_voice_so_words_are_reported_later() {
        // The word is reached half way into frame 4's move: 4.5 frames, and the lag.
        let weights = looking_at(&[0, 1, 1, 2, 2, 3, 4, 4, 5, 6], 7);
        let spoken = spoken_words(&weights, 10, 7, &[4..6], 3072.0, 0);
        let seconds = spoken[0].start as f64 / 44100.0;
        let unshifted = 5.5 * 3072.0 / 44100.0;
        assert!((seconds - unshifted - 0.064).abs() < 0.005, "{seconds} against {unshifted}");
    }
}
