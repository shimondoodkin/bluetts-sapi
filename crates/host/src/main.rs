// The helper that loads the models and speaks for every program.
// No console window when it is started by hand; the log takes its place.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod commands;

use std::{
    io::IsTerminal,
    os::windows::io::IntoRawHandle,
    sync::{Arc, Mutex, PoisonError},
    thread,
};

use bluetts_host::{
    panel::{BlueCloner, Panel},
    server::{Service, ask_to_show, listen, serve_on},
    settings,
    take,
    speak::{BlueSynth, LazySynth, Synth},
    modes::Mode,
    router::Router,
    worker::{self, WorkerSynth},
};
use windows::Win32::Foundation::HANDLE;
use windows_registry::CURRENT_USER;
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

/// `--worker <mode>`: speaks in that mode for the helper that started us, over
/// stdin and stdout. Its log lines go wherever the helper's do.
fn work(mode: &str) {
    let Some(mode) = Mode::parse(mode) else {
        eprintln!("unknown run mode {mode}");
        std::process::exit(2);
    };
    let models = bluetts_voices::home().join("models");
    let mut synth = LazySynth::new(move || {
        Ok(Box::new(BlueSynth::load_mode(&models, &mode)?) as Box<dyn Synth>)
    });
    if let Err(e) = worker::serve(std::io::stdin().lock(), std::io::stdout().lock(), &mut synth) {
        eprintln!("worker: {e}");
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|arg| arg == worker::ARG) {
        return work(args.get(2).map_or("", String::as_str));
    }
    log_to_file();
    let settings_asked = std::env::args().any(|a| a == "--settings");
    let pipe = bluetts_protocol::pipe_name();
    let listening = match listen(&pipe) {
        Ok(listening) => listening,
        Err(e) => {
            if settings_asked && ask_to_show(&pipe).is_ok() {
                return;
            }
            eprintln!("{e:#}");
            std::process::exit(1);
        }
    };
    let home = bluetts_voices::home();
    // A recording left by a window that was closed is not kept.
    let _ = take::drop_take(&home);
    let known = settings::read(&home);
    // Settings that could not be read say nothing about starting at sign-in.
    if let Some(known) = &known {
        match std::env::current_exe() {
            Ok(exe) => {
                if let Err(e) = settings::set_start_at_sign_in(CURRENT_USER, &exe, known.keep_running) {
                    eprintln!("cannot set the start at sign-in: {e}");
                }
            }
            Err(e) => eprintln!("cannot find the helper's own file: {e}"),
        }
    }
    let settings = known.unwrap_or_default();

    let chosen = Arc::new(Mutex::new(settings.run.clone()));
    let models = home.join("models");
    let router = Router::new(chosen.clone(), move |mode| {
        let started = std::time::Instant::now();
        let synth: Box<dyn Synth> = match mode {
            Mode::CpuInt8 => Box::new(BlueSynth::load(&models)?),
            // Every other mode has its own process.
            _ => Box::new(WorkerSynth::spawn(&std::env::current_exe()?, mode)?),
        };
        eprintln!("{} loaded in {:.1} s", mode.id(), started.elapsed().as_secs_f32());
        Ok(synth)
    });
    let (trouble, spoken) = (router.trouble(), router.count());
    let synth = Arc::new(Mutex::new(router));
    // Load while the program is still getting its first sentence ready.
    let preload = synth.clone();
    thread::spawn(move || {
        if let Err(e) = preload.lock().unwrap_or_else(PoisonError::into_inner).ready() {
            eprintln!("cannot load the models: {e:#}");
        }
    });

    let window = Arc::new(app::Window::default());
    let mut service = Service::new(settings.waits());
    let (asked, asking) = (window.clone(), service.clone());
    // `asking` has the hook that does nothing, so the two do not hold each other.
    service.show = Arc::new(move || asked.show(&asking));
    if settings_asked {
        (service.show)();
    }
    let helper = commands::Helper {
        panel: Panel::new(home.clone(), bluetts_voices::tokens::ROOT.into()),
        cloner: Mutex::new(BlueCloner::new(home.join("models"))),
        synth: synth.clone(),
        chosen,
        trouble,
        spoken,
        home,
        service: service.clone(),
    };
    let serving = thread::spawn({
        let service = service.clone();
        move || {
            if let Err(e) = serve_on(listening, &pipe, synth, service) {
                eprintln!("{e:#}");
                std::process::exit(1);
            }
        }
    });
    if let Err((e, serving)) = app::run(window, helper, serving) {
        eprintln!("no settings window: {e}");
        let _ = serving.join();
    }
}
