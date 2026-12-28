// The helper that loads the models and speaks for every program.

use std::{
    io::IsTerminal,
    os::windows::io::IntoRawHandle,
    sync::{Arc, Mutex, PoisonError},
    thread,
};

use bluetts_host::{
    lifetime::Waits,
    server::serve,
    speak::{BlueSynth, LazySynth, Synth},
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::{STD_ERROR_HANDLE, SetStdHandle};

/// Without a console, everything printed goes to `log.txt` in the data folder.
fn log_to_file() {
    if std::io::stderr().is_terminal() {
        return;
    }
    let home = bluetts_voices::home();
    let _ = std::fs::create_dir_all(&home);
    let log = home.join("log.txt");
    let fresh = std::fs::metadata(&log).is_ok_and(|m| m.len() > 1_000_000);
    let mut options = std::fs::OpenOptions::new();
    options.create(true);
    if fresh {
        options.write(true).truncate(true);
    } else {
        options.append(true);
    }
    if let Ok(file) = options.open(log) {
        unsafe {
            let _ = SetStdHandle(STD_ERROR_HANDLE, HANDLE(file.into_raw_handle()));
        }
    }
}

fn main() {
    log_to_file();
    let models = bluetts_voices::home().join("models");
    let synth = Arc::new(Mutex::new(LazySynth::new(move || {
        let started = std::time::Instant::now();
        let synth = BlueSynth::load(&models)?;
        eprintln!("models loaded in {:.1} s", started.elapsed().as_secs_f32());
        Ok(Box::new(synth) as Box<dyn Synth>)
    })));
    // Load while the program is still getting its first sentence ready.
    let preload = synth.clone();
    thread::spawn(move || {
        if let Err(e) = preload.lock().unwrap_or_else(PoisonError::into_inner).load() {
            eprintln!("cannot load the models: {e:#}");
        }
    });
    // Another helper serving the pipe makes this fail, which is the single
    // instance rule.
    if let Err(e) = serve(&bluetts_protocol::pipe_name(), synth, Waits::default()) {
        eprintln!("{e:#}");
        std::process::exit(1);
    }
}
