mod common;

use std::{
    fs::{File, OpenOptions},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use bluetts_host::{
    lifetime::Waits,
    server::{Service, serve},
    speak::{LazySynth, Synth},
};
use bluetts_protocol::{Reply, Request, VERSION, read_frame, write_frame};
use common::{FakeSynth, request, text};

const NEVER: Waits = Waits { unused: None, silent: None };

fn pipe(test: &str) -> String {
    format!(r"\\.\pipe\bluetts-test-{}-{test}", std::process::id())
}

/// A data folder of the tests' own, so the user's voices do not decide them.
fn service(waits: Waits) -> Service {
    let mut service = Service::new(waits);
    service.home = std::env::temp_dir().join(format!("bluetts-server-{}", std::process::id()));
    service
}

fn start(name: &str, synth: Arc<Mutex<dyn Synth>>) {
    let name = name.to_string();
    thread::spawn(move || serve(&name, synth, service(NEVER)).unwrap());
}

fn connect(name: &str, voice: &str, version: u32) -> File {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut file = loop {
        match OpenOptions::new().read(true).write(true).open(name) {
            Ok(f) => break f,
            Err(e) if Instant::now() > deadline => panic!("cannot connect: {e}"),
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    };
    write_frame(&mut file, &Request::Hello { version, voice_id: voice.into() }).unwrap();
    file
}

fn speak(file: &mut File, words: &str) {
    write_frame(file, &Request::Speak(request(vec![text(words)]))).unwrap();
}

/// Reads to `Done` or `Error`; returns the audio length and the last reply.
fn drain(file: &mut File) -> (usize, Reply) {
    let mut audio = 0;
    loop {
        match read_frame::<Reply>(file).unwrap() {
            Reply::Audio(a) => audio += a.len(),
            r @ (Reply::Done | Reply::Error(_)) => return (audio, r),
            _ => {}
        }
    }
}

#[test]
fn hello_then_speak_returns_audio_and_done() {
    let name = pipe("basic");
    start(&name, Arc::new(Mutex::new(FakeSynth::new())));
    let mut client = connect(&name, "noa", VERSION);
    for _ in 0..2 {
        speak(&mut client, "one two three");
        assert_eq!(drain(&mut client), (2 * 100 * 13, Reply::Done));
    }
}

#[test]
fn wrong_version_and_unknown_voice_get_errors() {
    let name = pipe("errors");
    start(&name, Arc::new(Mutex::new(FakeSynth::new())));
    let mut old = connect(&name, "noa", VERSION + 1);
    assert!(matches!(drain(&mut old).1, Reply::Error(_)));
    let mut stranger = connect(&name, "nobody", VERSION);
    speak(&mut stranger, "one two three");
    assert!(matches!(drain(&mut stranger).1, Reply::Error(_)));
}

#[test]
fn two_clients_interleave_and_get_their_own_audio() {
    let name = pipe("two");
    let synth = Arc::new(Mutex::new(FakeSynth { delay: Duration::from_millis(80), ..FakeSynth::new() }));
    start(&name, synth.clone());
    let mut a = connect(&name, "noa", VERSION);
    let mut b = connect(&name, "adam", VERSION);
    let a_text = "a a a. b b b. c c c. d d d. e e e.";
    let b_text = "one two three. four five six. seven eight nine.";
    speak(&mut a, a_text);
    thread::sleep(Duration::from_millis(40));
    speak(&mut b, b_text);
    let reader = thread::spawn(move || drain(&mut a));
    let (b_audio, b_end) = drain(&mut b);
    let (a_audio, a_end) = reader.join().unwrap();
    assert_eq!((a_end, b_end), (Reply::Done, Reply::Done));
    assert_eq!(a_audio, 2 * 100 * (5 * "a a a.".len()));
    assert_eq!(b_audio, 2 * 100 * (b_text.len() - 2));
    let calls = synth.lock().unwrap().calls.clone();
    let who: String = calls.iter().map(|c| if c.starts_with("noa:") { 'A' } else { 'B' }).collect();
    // B waits for at most A's current sentence and the one already queued.
    assert!(who.starts_with("AABAB") || who.starts_with("ABAB"), "{who}");
}

#[test]
fn dropping_a_client_mid_speech_frees_the_engine() {
    let name = pipe("drop");
    let synth = Arc::new(Mutex::new(FakeSynth { delay: Duration::from_millis(200), ..FakeSynth::new() }));
    start(&name, synth.clone());
    let mut a = connect(&name, "noa", VERSION);
    speak(&mut a, &"x x x. ".repeat(20));
    read_frame::<Reply>(&mut a).unwrap();
    drop(a);
    let mut b = connect(&name, "adam", VERSION);
    let asked = Instant::now();
    speak(&mut b, "one two three");
    assert_eq!(drain(&mut b).1, Reply::Done);
    assert!(asked.elapsed() < Duration::from_millis(900), "{:?}", asked.elapsed());
    thread::sleep(Duration::from_millis(500));
    assert!(synth.lock().unwrap().calls.len() < 6, "the dropped request went on");
}

#[test]
fn a_dropped_client_stops_in_the_middle_of_a_sentence() {
    let name = pipe("midsentence");
    let synth = Arc::new(Mutex::new(FakeSynth { long: 100, ..FakeSynth::new() }));
    start(&name, synth.clone());
    let mut a = connect(&name, "noa", VERSION);
    speak(&mut a, "long one two three");
    thread::sleep(Duration::from_millis(200));
    drop(a);
    let mut b = connect(&name, "adam", VERSION);
    let asked = Instant::now();
    speak(&mut b, "one two three");
    assert_eq!(drain(&mut b).1, Reply::Done);
    assert!(asked.elapsed() < Duration::from_millis(900), "{:?}", asked.elapsed());
}

#[test]
fn exits_after_wait_with_no_clients() {
    let name = pipe("exit");
    let (tx, rx) = mpsc::channel();
    let waits = Waits { unused: Some(Duration::from_millis(200)), silent: Some(Duration::from_millis(400)) };
    let started = Instant::now();
    thread::spawn(move || tx.send(serve(&name, Arc::new(Mutex::new(FakeSynth::new())), Service::new(waits)).is_ok()));
    assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap());
    assert!(started.elapsed() >= Duration::from_millis(200));
}

#[test]
fn a_second_helper_on_the_same_pipe_is_refused() {
    let name = pipe("second");
    start(&name, Arc::new(Mutex::new(FakeSynth::new())));
    drop(connect(&name, "noa", VERSION));
    assert!(serve(&name, Arc::new(Mutex::new(FakeSynth::new())), Service::new(NEVER)).is_err());
}

#[test]
fn models_missing_replies_error() {
    let name = pipe("missing");
    let lazy = LazySynth::new(|| anyhow::bail!("models are missing"));
    start(&name, Arc::new(Mutex::new(lazy)));
    let mut client = connect(&name, "noa", VERSION);
    speak(&mut client, "one two three");
    let (audio, end) = drain(&mut client);
    assert_eq!(audio, 0);
    assert!(matches!(end, Reply::Error(m) if m.contains("models are missing")));
}

#[test]
fn show_calls_the_hook() {
    let name = pipe("show");
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let mut service = Service::new(NEVER);
    service.show = Arc::new(move || {
        let _ = tx.lock().unwrap().send(());
    });
    let serving = name.clone();
    thread::spawn(move || serve(&serving, Arc::new(Mutex::new(FakeSynth::new())), service).unwrap());
    let _client = connect(&name, "noa", VERSION);
    bluetts_host::server::ask_to_show(&name).unwrap();
    rx.recv_timeout(Duration::from_secs(1)).expect("the window was asked for");
}

#[test]
fn a_busy_helper_keeps_serving() {
    let name = pipe("busy");
    let service = Service::new(Waits { unused: Some(Duration::from_millis(200)), silent: None });
    let lifetime = service.lifetime.clone();
    lifetime.lock().unwrap().busy();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || tx.send(serve(&name, Arc::new(Mutex::new(FakeSynth::new())), service).is_ok()));
    assert!(rx.recv_timeout(Duration::from_millis(600)).is_err(), "left while the window was open");
    lifetime.lock().unwrap().idle(Instant::now());
    assert!(rx.recv_timeout(Duration::from_secs(5)).unwrap());
}

#[test]
fn a_voice_that_is_switched_off_does_not_speak() {
    let name = pipe("off");
    start(&name, Arc::new(Mutex::new(FakeSynth::new())));
    let mut client = connect(&name, "lily", VERSION);
    speak(&mut client, "one two three");
    assert!(matches!(drain(&mut client), (0, Reply::Error(_))));
}
