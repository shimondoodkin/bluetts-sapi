//! What the page can ask for. Each is a call into the library.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, atomic::AtomicU64},
    time::{Duration, Instant},
};

use bluetts_host::{
    panel::{BlueCloner, Panel},
    preview,
    server::Service,
    modes::{self, Choice, Machine, Mode},
    settings::{self, Settings},
    speak::Synth,
    speed::{self, Speed},
    worker::WorkerSynth,
    take,
};
use bluetts_voices::{Gender, Voice};
use tauri::{
    State, WebviewWindow,
    ipc::{InvokeBody, Request},
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows::core::{PCWSTR, PWSTR, w};
use windows_registry::CURRENT_USER;

pub struct Helper {
    pub panel: Panel,
    pub cloner: Mutex<BlueCloner>,
    pub synth: Arc<Mutex<dyn Synth>>,
    /// The run mode in force, as the router reads it.
    pub chosen: Arc<Mutex<String>>,
    pub trouble: Arc<Mutex<Option<String>>>,
    /// Sentences programs have asked for.
    pub spoken: Arc<AtomicU64>,
    pub home: PathBuf,
    pub service: Service,
}

/// Keeps the helper from leaving while it works for the window.
struct Busy<'a>(&'a Service);

impl<'a> Busy<'a> {
    fn new(service: &'a Service) -> Self {
        service.lifetime.lock().unwrap_or_else(PoisonError::into_inner).busy();
        Busy(service)
    }
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.lifetime.lock().unwrap_or_else(PoisonError::into_inner).idle(Instant::now());
    }
}

type Answer<T = ()> = Result<T, String>;

fn told<T>(result: anyhow::Result<T>) -> Answer<T> {
    result.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub fn voices(helper: State<Helper>) -> Vec<Voice> {
    helper.panel.list()
}

#[tauri::command]
pub fn notice(helper: State<Helper>) -> Option<String> {
    helper.panel.notice()
}

#[tauri::command]
pub fn built_in(id: &str) -> bool {
    bluetts_voices::is_built_in(id)
}

#[tauri::command]
pub fn set_enabled(helper: State<Helper>, id: &str, enabled: bool) -> Answer {
    told(helper.panel.set_enabled(id, enabled))
}

#[tauri::command]
pub fn rename(helper: State<Helper>, id: &str, name: &str) -> Answer {
    told(helper.panel.rename(id, name))
}

#[tauri::command]
pub fn set_speed(helper: State<Helper>, id: &str, speed: f32) -> Answer {
    told(helper.panel.set_speed(id, speed))
}

#[tauri::command]
pub fn set_latin(helper: State<Helper>, id: &str, lang: &str) -> Answer {
    told(helper.panel.set_latin(id, lang))
}

#[tauri::command]
pub fn delete(helper: State<Helper>, id: &str) -> Answer {
    told(helper.panel.delete(id))
}

/// The recording the user chose, or nothing if they closed the dialog.
#[tauri::command(async)]
pub fn pick_recording(window: WebviewWindow) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(window.hwnd().map(|h| h.0.cast()).unwrap_or(std::ptr::null_mut())),
        lpstrFilter: PCWSTR(w!("Recordings\0*.wav;*.mp3;*.flac;*.ogg;*.m4a\0All files\0*.*\0").0),
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !unsafe { GetOpenFileNameW(&mut dialog) }.as_bool() {
        return None;
    }
    let length = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Some(String::from_utf16_lossy(&path[..length]))
}

#[tauri::command(async)]
pub fn add_voice(helper: State<Helper>, recording: &str, name: &str, gender: Gender) -> Answer<Voice> {
    let _busy = Busy::new(&helper.service);
    let mut cloner = helper.cloner.lock().unwrap_or_else(PoisonError::into_inner);
    let voice = told(helper.panel.add(&mut *cloner, recording.as_ref(), name, gender))?;
    // The user's own recording is not kept once the voice is made of it.
    if std::path::Path::new(recording) == take::path(&helper.home) {
        // The voice exists by now; an error here would invite a second one.
        if let Err(e) = take::drop_take(&helper.home) {
            eprintln!("cannot remove the take: {e}");
        }
    }
    Ok(voice)
}

#[tauri::command(async)]
pub fn preview_voice(helper: State<Helper>, id: &str) -> Answer {
    let _busy = Busy::new(&helper.service);
    let voice = helper.panel.list().into_iter().find(|v| v.id == id);
    let voice = voice.ok_or("there is no such voice")?;
    let asked = preview::ticket();
    preview::play_if(asked, told(preview::wav(&*helper.synth, &voice))?);
    Ok(())
}

#[tauri::command]
pub fn stop_preview() {
    preview::stop();
}

#[derive(serde::Serialize)]
pub struct Take {
    path: PathBuf,
    seconds: f32,
}

/// The page's microphone samples: 16-bit mono at 44.1 kHz.
#[tauri::command(async)]
pub fn save_take(helper: State<Helper>, request: Request) -> Answer<Take> {
    let InvokeBody::Raw(bytes) = request.body() else { return Err("no sound was sent".into()) };
    let samples: Vec<f32> =
        bytes.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect();
    told(take::save(&helper.home, &samples, 44_100))?;
    let path = take::path(&helper.home);
    let size = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    Ok(Take { seconds: size.saturating_sub(44) as f32 / 88_200.0, path })
}

#[tauri::command]
pub fn play_take(helper: State<Helper>) -> Answer {
    let wav = std::fs::read(take::path(&helper.home)).map_err(|e| format!("cannot play the take: {e}"))?;
    preview::play(wav);
    Ok(())
}

#[tauri::command]
pub fn drop_take(helper: State<Helper>) -> Answer {
    preview::stop();
    take::drop_take(&helper.home).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_settings(helper: State<Helper>) -> Settings {
    settings::load(&helper.home)
}

#[tauri::command]
pub fn set_settings(helper: State<Helper>, settings: Settings) -> Answer {
    settings::save(&helper.home, &settings).map_err(|e| format!("cannot save the settings: {e}"))?;
    helper.service.lifetime.lock().unwrap_or_else(PoisonError::into_inner).set_waits(settings.waits());
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    settings::set_start_at_sign_in(CURRENT_USER, &exe, settings.keep_running)
        .map_err(|e| format!("cannot set the start at sign-in: {e}"))?;
    let changed = {
        let mut chosen = helper.chosen.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *chosen, settings.run.clone()) != settings.run
    };
    if changed {
        // Load the new mode, and let the old one go, before it is next needed.
        let synth = helper.synth.clone();
        std::thread::spawn(move || {
            if let Err(e) = synth.lock().unwrap_or_else(PoisonError::into_inner).ready() {
                eprintln!("cannot load the models: {e:#}");
            }
        });
    }
    Ok(())
}

/// The ways the voices can run, and which of them this computer can.
#[tauri::command(async)]
pub fn run_modes(helper: State<Helper>) -> Answer<Vec<Choice>> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let beside = exe.parent().ok_or("the helper has no folder")?;
    Ok(modes::list(&Machine::detect(&helper.home.join("models"), beside)))
}

/// Times one mode in a process of its own, gone again afterwards.
#[tauri::command(async)]
pub fn test_speed(helper: State<Helper>, id: &str) -> Answer<Speed> {
    let _busy = Busy::new(&helper.service);
    let mode = Mode::parse(id).ok_or("this mode cannot be tested")?;
    let voice = helper.panel.list().into_iter().find(|v| v.enabled);
    let voice = voice.ok_or("turn a voice on first")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // Starting the process and loading its models is the loading time.
    let started = Instant::now();
    let mut synth = told(WorkerSynth::spawn(&exe, &mode))?;
    let loading = started.elapsed().as_secs_f32();
    // Only the first run loads the models, so only it knows how long that takes.
    let mut models = None;
    let speed = told(speed::undisturbed(&helper.spoken, Duration::from_secs(2), || {
        let speed = speed::measure(&mut synth, &voice)?;
        models.get_or_insert(speed.load_secs);
        Ok(speed)
    }))?;
    let mut speed = speed.ok_or("a program was speaking during the test; try again")?;
    speed.load_secs = loading + models.unwrap_or_default();
    Ok(speed)
}

/// Why the chosen mode is not the one speaking, if it is not.
#[tauri::command]
pub fn run_trouble(helper: State<Helper>) -> Option<String> {
    helper.trouble.lock().unwrap_or_else(PoisonError::into_inner).clone()
}
