mod common;

use std::{io, sync::Mutex};

use bluetts_host::speak::{BlueSynth, Synth, speak};
use bluetts_protocol::{Fragment, Reply, SpeakRequest};
use common::{FakeSynth, request, text, voice};

fn run(synth: &Mutex<FakeSynth>, req: SpeakRequest) -> Vec<Reply> {
    let mut replies = Vec::new();
    speak(synth, &voice("noa"), &req, &|| true, &mut |r| {
        replies.push(r);
        Ok(())
    })
    .unwrap();
    replies
}

fn pcm(replies: &[Reply]) -> Vec<i16> {
    let bytes: Vec<u8> = replies
        .iter()
        .filter_map(|r| if let Reply::Audio(a) = r { Some(a.clone()) } else { None })
        .flatten()
        .collect();
    bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
}

#[test]
fn events_precede_their_audio_and_offsets_increase() {
    let synth = Mutex::new(FakeSynth::new());
    let replies = run(&synth, request(vec![text("One two three. Four five six.")]));
    let mut written = 0u64;
    let mut offsets = Vec::new();
    for r in &replies {
        match r {
            Reply::Audio(a) => written += a.len() as u64,
            Reply::Word { byte_offset, .. } => {
                assert!(*byte_offset >= written, "event after its audio");
                offsets.push(*byte_offset);
            }
            _ => {}
        }
    }
    assert_eq!(offsets.len(), 6);
    assert!(offsets.windows(2).all(|w| w[0] < w[1]), "{offsets:?}");
    assert_eq!(offsets[0], 0);
    // The second sentence starts where the first one's audio ends.
    assert_eq!(offsets[3], 2 * 100 * "One two three.".len() as u64);
    assert_eq!(replies.last(), Some(&Reply::Done));
}

#[test]
fn bookmark_offset_is_bytes_written_so_far() {
    let synth = Mutex::new(FakeSynth::new());
    let replies = run(
        &synth,
        request(vec![text("one two three"), Fragment::Bookmark { name: "7".into() }]),
    );
    assert!(replies.contains(&Reply::Bookmark { name: "7".into(), byte_offset: 2 * 100 * 13 }));
}

#[test]
fn silence_500ms_writes_44100_bytes() {
    let synth = Mutex::new(FakeSynth::new());
    let audio = pcm(&run(&synth, request(vec![Fragment::Silence { ms: 500 }])));
    assert_eq!(audio.len(), 22_050);
    assert!(audio.iter().all(|s| *s == 0));
}

#[test]
fn volume_50_halves_samples() {
    let synth = Mutex::new(FakeSynth::new());
    let full = pcm(&run(&synth, request(vec![text("one two three")])));
    let half = pcm(&run(&synth, SpeakRequest { volume: 50, ..request(vec![text("one two three")]) }));
    assert_eq!(half.len(), full.len());
    assert!((i32::from(full[0]) - 2 * i32::from(half[0])).abs() <= 1, "{} {}", full[0], half[0]);
}

#[test]
fn punctuation_only_sends_done_without_audio() {
    let synth = Mutex::new(FakeSynth::new());
    assert_eq!(run(&synth, request(vec![text("... 😀 !")])), [Reply::Done]);
    assert!(synth.lock().unwrap().calls.is_empty());
}

#[test]
fn failing_out_stops_after_current_chunk() {
    let synth = Mutex::new(FakeSynth::new());
    let req = request(vec![text("a b c. d e f. g h i. j k l. m n o.")]);
    let mut sent = 0;
    let result = speak(&synth, &voice("noa"), &req, &|| true, &mut |_| {
        sent += 1;
        Err(io::Error::from(io::ErrorKind::BrokenPipe))
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(sent, 1);
    assert_eq!(synth.lock().unwrap().calls.len(), 1);
}

#[test]
fn synth_error_becomes_error_reply() {
    let synth = Mutex::new(FakeSynth { fail: Some("no models"), ..FakeSynth::new() });
    let replies = run(&synth, request(vec![text("one two three")]));
    assert!(matches!(&replies[..], [Reply::Error(m)] if m.contains("no models")), "{replies:?}");
}

#[test]
fn a_panicking_synth_becomes_an_error_reply_and_stays_usable() {
    let synth = Mutex::new(FakeSynth { panic: true, ..FakeSynth::new() });
    let replies = run(&synth, request(vec![text("one two three")]));
    assert!(matches!(&replies[..], [Reply::Error(_)]), "{replies:?}");
    synth.lock().unwrap_or_else(|e| e.into_inner()).panic = false;
    assert_eq!(run(&synth, request(vec![text("one two three")])).last(), Some(&Reply::Done));
}

#[test]
fn word_events_come_where_the_words_are_said() {
    let synth = Mutex::new(FakeSynth { said: vec![(0, 3), (900, 3), (1000, 5)], ..FakeSynth::new() });
    let replies = run(&synth, request(vec![text("one two three")]));
    let at: Vec<u64> = replies
        .iter()
        .filter_map(|r| match r {
            Reply::Word { byte_offset, .. } => Some(*byte_offset),
            _ => None,
        })
        .collect();
    assert_eq!(at, [0, 1800, 2000]);
}

#[test]
fn a_sentence_stops_at_the_next_chunk_once_nobody_listens() {
    let synth = Mutex::new(FakeSynth { chunks: 10, ..FakeSynth::new() });
    let req = request(vec![text("one two three")]);
    let result = speak(&synth, &voice("noa"), &req, &|| false, &mut |_| Ok(()));
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    assert_eq!(synth.lock().unwrap().made, 1);
}

#[test]
fn a_sentence_that_cannot_be_spoken_is_skipped() {
    let synth = Mutex::new(FakeSynth { refuses: Some("bad"), ..FakeSynth::new() });
    let replies = run(&synth, request(vec![text("one two three. a bad line. four five six.")]));
    assert_eq!(replies.last(), Some(&Reply::Done));
    assert_eq!(pcm(&replies).len(), 100 * ("one two three.".len() + "four five six.".len()));
}

#[test]
fn an_engine_that_cannot_load_is_tried_once() {
    let tries = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = tries.clone();
    let lazy = Mutex::new(bluetts_host::speak::LazySynth::new(move || {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        anyhow::bail!("models are missing")
    }));
    let mut replies = Vec::new();
    speak(&lazy, &voice("noa"), &request(vec![text("a b c. d e f. g h i.")]), &|| true, &mut |r| {
        replies.push(r);
        Ok(())
    })
    .unwrap();
    assert!(matches!(&replies[..], [Reply::Error(_)]), "{replies:?}");
    assert_eq!(tries.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
#[ignore = "needs the developer models"]
fn real_voice_speaks_hebrew() {
    let models = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../dev/models");
    let mut synth = BlueSynth::load(&models).unwrap();
    for (lang, words) in [("he", "שלום, מה שלומך היום?"), ("en", "Hello, how are you today?")] {
        let mut audio = Vec::new();
        synth
            .synth(words, lang, &voice("adam"), 1.0, &mut |chunk| {
                audio.extend_from_slice(chunk);
                Ok(())
            })
            .unwrap();
        assert!(audio.len() > 22_050, "{lang}");
        assert!(audio.iter().any(|s| s.abs() > 0.05), "{lang}");
    }
}

#[test]
fn the_graphics_engine_takes_nothing_from_outside() {
    // Its worker program and its cache of failed cards can both be pointed
    // elsewhere by any program; the helper is the worker and keeps no cache.
    let options = bluetts_host::speak::gpu_options(&bluetts_host::modes::Mode::GpuEngine);
    assert!(options.wanted && options.worker.is_none() && options.fault.is_none());
    assert_eq!(options.verdicts.path(), None);
    assert_eq!(options.isolation, blue_rs::gpu_flow::Isolation::InProcess);
    assert!(!bluetts_host::speak::gpu_options(&bluetts_host::modes::Mode::CpuFull).wanted);
}

#[test]
fn a_graphics_engine_that_left_the_card_is_a_failure() {
    use bluetts_host::modes::Mode;
    use bluetts_host::speak::still_on_card;
    assert!(still_on_card(&Mode::GpuEngine, Some("a card")).is_ok());
    assert!(still_on_card(&Mode::GpuEngine, None).is_err());
    assert!(still_on_card(&Mode::Cuda, None).is_ok());
}
