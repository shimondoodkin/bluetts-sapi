mod common;

use std::sync::Mutex;

use bluetts_host::preview;
use common::{FakeSynth, voice};

#[test]
fn a_preview_is_a_wav_of_both_sentences() {
    let synth = Mutex::new(FakeSynth::new());
    let wav = preview::wav(&synth, &voice("noa")).unwrap();
    assert_eq!((&wav[..4], &wav[8..16], &wav[36..40]), (&b"RIFF"[..], &b"WAVEfmt "[..], &b"data"[..]));
    let data = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
    assert_eq!(data, wav.len() - 44);
    assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize, wav.len() - 8);
    assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 44_100);
    let calls = synth.lock().unwrap().calls.clone();
    assert_eq!(calls.len(), 2);
    assert!(calls[0].chars().any(|c| ('\u{5d0}'..='\u{5ea}').contains(&c)), "{calls:?}");
    assert!(calls[1].contains("voice"), "{calls:?}");
}

#[test]
fn each_latin_language_has_its_own_sentence() {
    let mut seen = Vec::new();
    for lang in bluetts_host::panel::LATIN {
        let synth = Mutex::new(FakeSynth::new());
        let mut v = voice("noa");
        v.latin_lang = lang.into();
        preview::wav(&synth, &v).unwrap();
        seen.push(synth.lock().unwrap().calls[1].clone());
    }
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 5);
}

#[test]
fn a_voice_the_engine_cannot_speak_gives_the_reason() {
    let synth = Mutex::new(FakeSynth { fail: Some("the voice file is damaged"), ..FakeSynth::new() });
    let e = preview::wav(&synth, &voice("noa")).unwrap_err();
    assert!(e.to_string().contains("damaged"), "{e}");
}

#[test]
fn a_preview_nobody_waits_for_any_more_is_not_played() {
    let asked = preview::ticket();
    preview::stop();
    assert!(!preview::play_if(asked, Vec::new()));
    assert!(preview::play_if(preview::ticket(), Vec::new()));
}
