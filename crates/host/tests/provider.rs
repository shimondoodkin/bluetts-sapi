//! Speaks with the real models in one mode, and says how long it took.
//! `BLUETTS_SAPI_HOME=dev BLUETTS_SAPI_TEST_MODE=directml:0 cargo test --release -p bluetts-host
//!  --test provider -- --ignored --nocapture`

mod common;

use std::path::PathBuf;
use std::time::Instant;

use bluetts_host::modes::Mode;
use bluetts_host::speak::{BlueSynth, Synth};

#[test]
#[ignore = "needs the models, and for some modes a graphics card"]
fn the_mode_speaks_and_reports_its_time() {
    let mode = std::env::var("BLUETTS_SAPI_TEST_MODE").unwrap_or_else(|_| "cpu-int8".into());
    let mode = Mode::parse(&mode).expect("a mode id");
    let models = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(r"..\..\dev\models");
    let started = Instant::now();
    let mut synth = BlueSynth::load_mode(&models, &mode).unwrap();
    let load = started.elapsed().as_secs_f32();
    let voice = common::voice("noa");
    let mut run = |text: &str, lang: &str| {
        let mut samples = 0usize;
        synth
            .synth(text, lang, &voice, 1.0, &mut |audio| {
                samples += audio.len();
                Ok(())
            })
            .unwrap();
        assert!(samples > 44_100, "{text}: {samples}");
        samples
    };
    // The first run on a card compiles its kernels, so it is timed apart.
    let started = Instant::now();
    run("שלום, זה משפט ראשון לבדיקה.", "he");
    let first = started.elapsed().as_secs_f32();
    let started = Instant::now();
    let samples = run("היום אנחנו בודקים כמה מהר הקול מדבר במחשב הזה, במשפט ארוך יותר.", "he")
        + run("And this one is in English, so both languages are timed.", "en");
    let spent = started.elapsed().as_secs_f32();
    let audio = samples as f32 / 44_100.0;
    let timed = !synth.spoken().is_empty();
    println!(
        "{}: load {load:.1} s, first sentence {first:.1} s, then {spent:.1} s for {audio:.1} s of audio ({:.2} per second), words timed: {timed}",
        mode.id(),
        spent / audio
    );
    assert_eq!(timed, mode != Mode::GpuEngine);
}
