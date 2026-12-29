mod common;

use std::thread;
use std::time::Duration;

use bluetts_host::speak::Synth;
use bluetts_host::speed;
use bluetts_voices::Voice;

/// Loads in 50 ms; each sentence is one second of audio and takes what it is told.
struct Fake {
    ready: Result<(), &'static str>,
    takes: Vec<u64>,
    said: Vec<String>,
}

impl Synth for Fake {
    fn ready(&mut self) -> anyhow::Result<()> {
        thread::sleep(Duration::from_millis(50));
        self.ready.map_err(anyhow::Error::msg)
    }

    fn synth(
        &mut self,
        text: &str,
        _: &str,
        _: &Voice,
        _: f64,
        on_chunk: &mut dyn FnMut(&[f32]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        self.said.push(text.into());
        thread::sleep(Duration::from_millis(self.takes.remove(0)));
        on_chunk(&vec![0.0; 44_100])
    }
}

fn measure(takes: &[u64]) -> anyhow::Result<speed::Speed> {
    let mut fake = Fake { ready: Ok(()), takes: takes.to_vec(), said: Vec::new() };
    speed::measure(&mut fake, &common::voice("noa"))
}

#[test]
fn speed_is_time_over_audio_and_the_first_sentence_is_not_counted() {
    let got = measure(&[900, 200, 200, 200, 200, 200, 200]).unwrap();
    assert!(got.load_secs >= 0.05, "{got:?}");
    assert!((0.19..0.35).contains(&got.secs_per_audio_sec), "{got:?}");
}

#[test]
fn a_slow_run_is_left_out() {
    // A busy moment only ever makes a run slower, so the fastest counts.
    let got = measure(&[10, 600, 600, 600, 100, 100, 100]).unwrap();
    assert!((0.09..0.3).contains(&got.secs_per_audio_sec), "{got:?}");
}

#[test]
fn a_mode_that_cannot_load_reports_why() {
    let mut fake = Fake { ready: Err("no such card"), takes: Vec::new(), said: Vec::new() };
    let error = speed::measure(&mut fake, &common::voice("noa")).unwrap_err();
    assert!(error.to_string().contains("no such card"));
}

#[test]
fn every_sentence_is_new() {
    // Reading never repeats itself, and a graphics card is much quicker at a
    // length it has just done.
    let mut fake = Fake { ready: Ok(()), takes: vec![0; 7], said: Vec::new() };
    speed::measure(&mut fake, &common::voice("noa")).unwrap();
    let mut lengths: Vec<usize> = fake.said.iter().map(|s| s.chars().count()).collect();
    lengths.sort();
    lengths.dedup();
    assert_eq!(lengths.len(), 7, "{:?}", fake.said);
}
