mod common;

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use bluetts_host::align::Spoken;
use bluetts_host::modes::Mode;
use bluetts_host::speak::Synth;
use bluetts_host::worker::{self, WorkerSynth};
use bluetts_voices::Voice;

/// Three pieces per sentence; some texts make it misbehave.
struct Fake {
    ready: Result<(), &'static str>,
}

impl Synth for Fake {
    fn ready(&mut self) -> anyhow::Result<()> {
        self.ready.map_err(anyhow::Error::msg)
    }

    fn spoken(&mut self) -> Vec<Spoken> {
        vec![Spoken { start: 7, letters: 3 }]
    }

    fn synth(
        &mut self,
        text: &str,
        lang: &str,
        voice: &Voice,
        speed: f64,
        on_chunk: &mut dyn FnMut(&[f32]) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        assert_eq!((lang, voice.id.as_str(), speed), ("he", "noa", 1.5));
        anyhow::ensure!(text != "bad", "cannot read it");
        if text == "slow" {
            thread::sleep(Duration::from_millis(1500));
        }
        for piece in 0..3 {
            on_chunk(&[piece as f32, -0.5])?;
            assert!(text != "die", "the worker dies here");
        }
        Ok(())
    }
}

fn connect(ready: Result<(), &'static str>, patience: Duration) -> anyhow::Result<WorkerSynth> {
    let (from_parent, to_worker) = std::io::pipe().unwrap();
    let (from_worker, to_parent) = std::io::pipe().unwrap();
    thread::spawn(move || worker::serve(from_parent, to_parent, &mut Fake { ready }));
    WorkerSynth::over(from_worker, to_worker, patience)
}

fn say(synth: &mut dyn Synth, text: &str, stop_after: usize) -> (anyhow::Result<()>, Vec<f32>) {
    let mut audio = Vec::new();
    let mut pieces = 0;
    let result = synth.synth(text, "he", &common::voice("noa"), 1.5, &mut |piece| {
        audio.extend_from_slice(piece);
        pieces += usize::from(!piece.is_empty());
        anyhow::ensure!(pieces < stop_after, "cancelled");
        Ok(())
    });
    (result, audio)
}

const WAIT: Duration = Duration::from_secs(5);
const ALL: [f32; 6] = [0.0, -0.5, 1.0, -0.5, 2.0, -0.5];

#[test]
fn audio_and_words_cross_unchanged() {
    let mut synth = connect(Ok(()), WAIT).unwrap();
    let (result, audio) = say(&mut synth, "hi", 99);
    result.unwrap();
    assert_eq!(audio, ALL);
    assert_eq!(synth.spoken(), vec![Spoken { start: 7, letters: 3 }]);
}

#[test]
fn stop_ends_the_sentence_and_the_worker_serves_the_next() {
    let mut synth = connect(Ok(()), WAIT).unwrap();
    let (result, audio) = say(&mut synth, "hi", 2);
    assert_eq!(result.unwrap_err().to_string(), "cancelled");
    assert_eq!(audio, ALL[..4]);
    assert!(say(&mut synth, "bad", 99).0.unwrap_err().to_string().contains("cannot read it"));
    let (result, audio) = say(&mut synth, "again", 99);
    result.unwrap();
    assert_eq!(audio, ALL);
}

#[test]
fn a_load_failure_carries_its_reason() {
    let error = connect(Err("no such card"), WAIT).err().unwrap();
    assert!(error.to_string().contains("no such card"), "{error}");
}

#[test]
fn a_worker_that_dies_mid_sentence_is_an_error() {
    let mut synth = connect(Ok(()), WAIT).unwrap();
    assert!(say(&mut synth, "die", 99).0.is_err());
    assert!(synth.ready().is_err(), "a dead worker is not used again");
}

#[test]
fn a_worker_that_says_nothing_is_given_up_on() {
    let (from_worker, _silent) = std::io::pipe().unwrap();
    let (_unread, to_worker) = std::io::pipe().unwrap();
    let error = WorkerSynth::over(from_worker, to_worker, Duration::from_millis(200)).err().unwrap();
    assert!(error.to_string().contains("did not answer"), "{error}");
}

#[test]
#[ignore = "needs the models"]
fn a_real_worker_speaks() {
    let helper = PathBuf::from(env!("CARGO_BIN_EXE_bluetts-sapi-host"));
    let mut synth = WorkerSynth::spawn(&helper, &Mode::CpuFull).unwrap();
    let mut samples = 0;
    for _ in 0..2 {
        synth
            .synth("שלום לכולם.", "he", &common::voice("noa"), 1.0, &mut |audio| {
                samples += audio.len();
                Ok(())
            })
            .unwrap();
    }
    assert!(samples > 44_100 && !synth.spoken().is_empty());
}

#[test]
fn stop_does_not_wait_for_a_slow_piece() {
    let mut synth = connect(Ok(()), WAIT).unwrap();
    let started = std::time::Instant::now();
    let stopped = synth.synth("slow", "he", &common::voice("noa"), 1.5, &mut |_| anyhow::bail!("cancelled"));
    assert_eq!(stopped.unwrap_err().to_string(), "cancelled");
    assert!(started.elapsed() < Duration::from_millis(800), "{:?}", started.elapsed());
    let (result, audio) = say(&mut synth, "hi", 99);
    result.unwrap();
    assert_eq!(audio, ALL, "none of the stopped sentence comes with the next");
}

#[test]
fn a_hung_load_leaves_time_for_the_cpu() {
    // A program gives up after 60 s of silence; the CPU needs about 5 more.
    assert!(worker::LOADING + Duration::from_secs(15) <= Duration::from_secs(60));
}

/// Intel's compiler takes close to a minute the first time it sees the models.
#[test]
fn openvino_is_given_longer_to_load() {
    assert!(worker::loading(&Mode::OpenVino) >= Duration::from_secs(120));
    assert_eq!(worker::loading(&Mode::Cuda), worker::LOADING);
}
