use std::fs;

use bluetts_host::{panel::recording, take};

const RATE: u32 = 44_100;

fn silence(seconds: f32) -> Vec<f32> {
    vec![0.0; (seconds * RATE as f32) as usize]
}

fn tone(seconds: f32, level: f32) -> Vec<f32> {
    (0..(seconds * RATE as f32) as usize).map(|i| level * (i as f32 * 0.03).sin()).collect()
}

fn seconds(samples: &[f32]) -> f32 {
    samples.len() as f32 / RATE as f32
}

fn refusal(samples: &[f32]) -> String {
    take::check(samples, RATE).unwrap_err().to_string()
}

#[test]
fn silence_around_the_speech_is_cut() {
    let kept = take::check(&[silence(2.0), tone(5.0, 0.3), silence(1.5)].concat(), RATE).unwrap();
    // Some of it stays: more before, where soft first sounds are.
    assert!((5.5..5.7).contains(&seconds(&kept)), "{}", seconds(&kept));
}

#[test]
fn faint_noise_counts_as_silence() {
    let kept = take::check(&[tone(2.0, 0.005), tone(4.0, 0.4), tone(2.0, 0.005)].concat(), RATE).unwrap();
    assert!((4.5..4.7).contains(&seconds(&kept)), "{}", seconds(&kept));
}

#[test]
fn a_soft_beginning_is_kept() {
    // Under the level that counts as speech, as a "h" into a quiet microphone is.
    let samples = [silence(1.0), tone(0.3, 0.008), tone(3.0, 0.3), silence(1.0)].concat();
    let kept = take::check(&samples, RATE).unwrap();
    let soft = kept.iter().position(|s| s.abs() > 0.02).unwrap();
    assert!(soft as f32 / RATE as f32 >= 0.3, "{soft}");
}

#[test]
fn a_take_that_will_not_do_is_refused() {
    assert!(refusal(&tone(6.0, 0.03)).contains("too quiet"));
    assert!(refusal(&silence(6.0)).contains("too quiet"));
    assert!(refusal(&[]).contains("too quiet"));
    assert!(refusal(&[silence(3.0), tone(0.7, 0.3), silence(3.0)].concat()).contains("too short"));
    let clipped: Vec<f32> = tone(6.0, 1.6).into_iter().map(|s| s.clamp(-1.0, 1.0)).collect();
    assert!(refusal(&clipped).contains("too loud"));
}

#[test]
fn one_click_does_not_make_a_take_too_loud_or_long_enough() {
    let mut samples = [silence(1.0), tone(5.0, 0.3), silence(3.0)].concat();
    let at = samples.len() - RATE as usize;
    samples[at] = 1.0;
    let kept = take::check(&samples, RATE).unwrap();
    assert!(seconds(&kept) < 5.7, "{}", seconds(&kept));
}

#[test]
fn a_few_words_are_enough() {
    let kept = take::check(&[silence(1.0), tone(1.1, 0.3), silence(1.0)].concat(), RATE).unwrap();
    assert!((1.6..1.8).contains(&seconds(&kept)), "{}", seconds(&kept));
}

#[test]
fn a_kept_take_can_be_read_and_dropped() {
    let home = std::env::temp_dir().join(format!("bluetts-take-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    take::save(&home, &tone(5.0, 0.3), RATE).unwrap();
    let file = take::path(&home);
    let clip = recording(fs::read(&file).unwrap(), Some("wav")).unwrap();
    assert_eq!(clip.sample_rate, RATE);
    assert_eq!(clip.samples.len(), 5 * RATE as usize);
    assert!((clip.samples[100] - 0.3 * 3.0f32.sin()).abs() < 0.001);
    take::drop_take(&home).unwrap();
    assert!(!file.exists());
    take::drop_take(&home).unwrap();
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_refused_take_leaves_no_earlier_one_behind() {
    let home = std::env::temp_dir().join(format!("bluetts-take2-{}", std::process::id()));
    take::save(&home, &tone(5.0, 0.3), RATE).unwrap();
    assert!(take::save(&home, &silence(5.0), RATE).is_err());
    assert!(!take::path(&home).exists());
    let _ = fs::remove_dir_all(&home);
}
