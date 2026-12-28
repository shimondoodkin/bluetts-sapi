//! The per-user named pipe programs speak through.

use std::path::PathBuf;
use std::{
    fs::File,
    io,
    os::windows::io::FromRawHandle,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, bail};
use bluetts_protocol::{Reply, Request, VERSION, read_frame, user_sid, write_frame};
use bluetts_voices::Voice;
use windows::Win32::Foundation::{ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT, PeekNamedPipe,
};
use windows::core::HSTRING;

use crate::{
    lifetime::{Lifetime, Waits},
    speak::{Synth, speak},
};

type Shared = Arc<Mutex<Lifetime>>;

/// What the pipe server shares with the rest of the helper.
#[derive(Clone)]
pub struct Service {
    /// Where the voice list is.
    pub home: PathBuf,
    pub lifetime: Shared,
    /// Opens the settings window.
    pub show: Arc<dyn Fn() + Send + Sync>,
}

impl Service {
    /// A helper with no window.
    pub fn new(waits: Waits) -> Self {
        Self { home: bluetts_voices::home(), lifetime: Arc::new(Mutex::new(Lifetime::new(waits, Instant::now()))), show: Arc::new(|| {}) }
    }
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One instance of the pipe, open to this user only. The medium integrity label
/// lets ordinary programs reach a helper that was started as administrator.
fn instance(name: &str, first: bool) -> anyhow::Result<File> {
    // The owner is set so that programs can tell this pipe is their user's.
    let sid = user_sid()?;
    let sddl = HSTRING::from(format!("O:{sid}D:P(A;;GA;;;{sid})S:(ML;;NW;;;ME)"));
    let mode = if first { PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE } else { PIPE_ACCESS_DUPLEX };
    unsafe {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut descriptor, None)?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let handle = CreateNamedPipeW(
            &HSTRING::from(name),
            mode,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            Some(&attributes),
        );
        let error = windows::core::Error::from_win32();
        LocalFree(HLOCAL(descriptor.0));
        if handle.is_invalid() {
            return Err(error).with_context(|| format!("create pipe {name}"));
        }
        Ok(File::from_raw_handle(handle.0))
    }
}

fn accept(pipe: &File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    let handle = windows::Win32::Foundation::HANDLE(pipe.as_raw_handle());
    match unsafe { ConnectNamedPipe(handle, None) } {
        // A client that opened the pipe before this call is connected already.
        Err(e) if e.code() != ERROR_PIPE_CONNECTED.to_hresult() => Err(io::Error::other(e)),
        _ => Ok(()),
    }
}

fn connected(pipe: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    let handle = windows::Win32::Foundation::HANDLE(pipe.as_raw_handle());
    unsafe { PeekNamedPipe(handle, None, 0, None, None, None) }.is_ok()
}

/// Counts a connected program until dropped, even if its thread panics.
struct Program(Shared);
impl Drop for Program {
    fn drop(&mut self) {
        lock(&self.0).disconnected(Instant::now());
    }
}

struct Busy(Shared);
impl Drop for Busy {
    fn drop(&mut self) {
        lock(&self.0).idle(Instant::now());
    }
}

fn converse(mut pipe: File, synth: &Mutex<dyn Synth>, service: &Service) -> io::Result<()> {
    let lifetime = &service.lifetime;
    let mut voice_id = None;
    loop {
        match read_frame::<Request>(&mut pipe)? {
            Request::Hello { version, voice_id: id } => {
                if version != VERSION {
                    let message = format!("the helper speaks version {VERSION}, not {version}");
                    return write_frame(&mut pipe, &Reply::Error(message));
                }
                voice_id = Some(id);
            }
            Request::Show => (service.show)(),
            Request::Speak(request) => {
                // Read each time, so changes in the settings apply at once.
                let catalog = bluetts_voices::load(&service.home);
                let voice: Option<Voice> =
                    catalog.voices.into_iter().find(|v| v.enabled && Some(&v.id) == voice_id.as_ref());
                let Some(voice) = voice else {
                    return write_frame(&mut pipe, &Reply::Error("there is no such voice".into()));
                };
                lock(lifetime).busy();
                let _busy = Busy(lifetime.clone());
                // A program sends nothing while it is spoken to, so a peek only
                // fails once it has closed the pipe: that is how it aborts.
                let watch = pipe.try_clone()?;
                speak(synth, &voice, &request, &|| connected(&watch), &mut |reply| {
                    write_frame(&mut pipe, &reply)
                })?;
            }
        }
    }
}

/// Serves the pipe until nothing has used it for as long as `waits` says.
/// Fails at once if another helper already serves `name`.
pub fn serve(name: &str, synth: Arc<Mutex<dyn Synth>>, service: Service) -> anyhow::Result<()> {
    serve_on(listen(name)?, name, synth, service)
}

/// Takes the pipe. Another helper serving it makes this fail, which is the
/// single instance rule.
pub fn listen(name: &str) -> anyhow::Result<File> {
    instance(name, true)
}

/// Asks the helper already serving `name` to open its window.
pub fn ask_to_show(name: &str) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    // Whoever owns the pipe may learn who we are, never act as us.
    let mut open = std::fs::OpenOptions::new();
    open.read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION.0);
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut pipe = loop {
        match open.open(name) {
            // The helper is between taking one program and offering the next.
            Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            opened => break opened?,
        }
    };
    write_frame(&mut pipe, &Request::Show)?;
    // Closing at once could lose the message before it is read.
    pipe.sync_all()
}

/// Serves a pipe taken with [`listen`].
pub fn serve_on(mut listening: File, name: &str, synth: Arc<Mutex<dyn Synth>>, service: Service) -> anyhow::Result<()> {
    let lifetime = service.lifetime.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));

    // Accepting blocks, so a watcher wakes it by connecting when it is time.
    let watcher = thread::spawn({
        let (lifetime, stop, done, name) = (lifetime.clone(), stop.clone(), done.clone(), name.to_string());
        move || {
            while !done.load(Ordering::SeqCst) {
                if stop.load(Ordering::SeqCst) || lock(&lifetime).should_exit(Instant::now()) {
                    stop.store(true, Ordering::SeqCst);
                    drop(std::fs::OpenOptions::new().read(true).write(true).open(&name));
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    });

    let result = loop {
        if let Err(e) = accept(&listening) {
            // A client that connected and left before we looked.
            if e.raw_os_error().is_none() && !stop.load(Ordering::SeqCst) {
                listening = match instance(name, false) {
                    Ok(next) => next,
                    Err(e) => break Err(e),
                };
                continue;
            }
            break Err(e.into());
        }
        if stop.load(Ordering::SeqCst) {
            break Ok(());
        }
        let next = match instance(name, false) {
            Ok(next) => next,
            Err(e) => break Err(e),
        };
        let client = std::mem::replace(&mut listening, next);
        lock(&lifetime).connected(Instant::now());
        let program = Program(lifetime.clone());
        let synth = synth.clone();
        let service = service.clone();
        thread::spawn(move || {
            // The error is the program closing the pipe, which is how it aborts.
            let _program = program;
            let _ = converse(client, &*synth, &service);
        });
    };
    done.store(true, Ordering::SeqCst);
    drop(listening);
    if watcher.join().is_err() {
        bail!("the exit watcher crashed");
    }
    result
}
