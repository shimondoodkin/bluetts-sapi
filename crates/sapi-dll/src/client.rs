//! The DLL's side of the pipe: find or start the helper, send one request,
//! hand its replies to SAPI.

use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

use bluetts_protocol::{
    Reply, Request, SpeakRequest, VERSION, pipe_name, read_frame, user_sid, write_frame,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetSecurityInfo, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID};
use windows::Win32::System::Pipes::PeekNamedPipe;
use windows::Win32::System::Threading::{
    CreateProcessW, DETACHED_PROCESS, PROCESS_INFORMATION, STARTUPINFOW,
};
use windows::core::{HSTRING, PCWSTR};

/// How long to wait for a helper to appear.
const CONNECT: Duration = Duration::from_secs(10);
/// The longest silence from the helper, which includes loading the models.
const REPLY: Duration = Duration::from_secs(60);
/// Replies taken from the helper before they are played: about a minute.
const AHEAD: usize = 600;
/// Lets the pipe's owner learn who we are, never act as us.
const SECURITY_IDENTIFICATION: u32 = 1 << 16;

/// Where a request's replies go.
pub trait Site {
    fn aborted(&self) -> bool;
    fn write(&self, pcm: &[u8]) -> io::Result<()>;
    fn event(&self, reply: &Reply);
}

pub struct Client {
    name: String,
    voice_id: String,
    helper: Option<PathBuf>,
    pipe: Option<File>,
}

/// `BLUETTS_SAPI_HOST`, else `bluetts-sapi-host.exe` beside this DLL or one folder up.
fn helper_path() -> Option<PathBuf> {
    if let Some(path) = bluetts_protocol::trusted_override("BLUETTS_SAPI_HOST") {
        return Some(path.into());
    }
    let dll = PathBuf::from(crate::com::dll_path()?);
    let folder = dll.parent()?;
    [Some(folder), folder.parent()]
        .into_iter()
        .flatten()
        .map(|f| f.join("bluetts-sapi-host.exe"))
        .find(|p| p.is_file())
}

/// The pipe's name can be guessed, so another account could create it first
/// and receive everything spoken. The helper makes its user the owner, which
/// nobody else can do.
fn check_owner(pipe: &File, sid: &str) -> io::Result<()> {
    let mut owner = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    let mut text = windows::core::PWSTR::null();
    unsafe {
        GetSecurityInfo(
            HANDLE(pipe.as_raw_handle()),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            Some(&mut descriptor),
        )
        .ok()
        .map_err(io::Error::other)?;
        let converted = ConvertSidToStringSidW(owner, &mut text);
        let found = converted.ok().and_then(|()| text.to_string().ok());
        LocalFree(HLOCAL(text.0.cast()));
        LocalFree(HLOCAL(descriptor.0));
        match found {
            Some(found) if found == sid => Ok(()),
            _ => Err(io::Error::new(io::ErrorKind::PermissionDenied, "the pipe belongs to another account")),
        }
    }
}

/// Starts the helper without handing it any of the host program's handles,
/// so it cannot keep that program's files or pipes open.
fn start(helper: &PathBuf) -> windows::core::Result<()> {
    let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut process = PROCESS_INFORMATION::default();
    let folder = helper.parent().map(|p| HSTRING::from(p.as_os_str()));
    unsafe {
        CreateProcessW(
            &HSTRING::from(helper.as_os_str()),
            windows::core::PWSTR::null(),
            None,
            None,
            false,
            // No console at all, so the helper writes its log file.
            DETACHED_PROCESS,
            None,
            folder.as_ref().map_or(PCWSTR::null(), |f| PCWSTR(f.as_ptr())),
            &startup,
            &mut process,
        )?;
        let _ = CloseHandle(process.hProcess);
        let _ = CloseHandle(process.hThread);
    }
    Ok(())
}

fn broken(e: &io::Error) -> bool {
    use io::ErrorKind::{BrokenPipe, NotConnected, UnexpectedEof, WriteZero};
    // 109 broken pipe, 232 pipe closing, 233 nobody on the other end.
    matches!(e.kind(), BrokenPipe | NotConnected | UnexpectedEof | WriteZero)
        || matches!(e.raw_os_error(), Some(109 | 232 | 233))
}

/// Bytes waiting to be read; an error when the helper is gone.
fn waiting(pipe: &File) -> io::Result<u32> {
    let mut available = 0;
    unsafe {
        PeekNamedPipe(HANDLE(pipe.as_raw_handle()), None, 0, None, Some(&mut available), None)
    }
    .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
    Ok(available)
}

enum End {
    Done,
    Aborted,
}

/// Takes the helper's replies off the pipe as they come, until the request is
/// over or nobody wants them.
fn receive(pipe: &File, replies: SyncSender<io::Result<Reply>>, stop: &AtomicBool) {
    let mut reader = pipe;
    let mut heard = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let reply = match waiting(pipe) {
            Ok(0) if heard.elapsed() > REPLY => Err(io::ErrorKind::TimedOut.into()),
            Ok(0) => {
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            Ok(_) => read_frame::<Reply>(&mut reader),
            Err(e) => Err(e),
        };
        let last = matches!(reply, Ok(Reply::Done | Reply::Error(_)) | Err(_));
        // Waits here while playback is a minute behind; fails once it is left.
        if replies.send(reply).is_err() || last {
            return;
        }
        heard = Instant::now();
    }
}

fn exchange(pipe: &mut File, req: &SpeakRequest, site: &dyn Site, replied: &mut bool) -> io::Result<End> {
    write_frame(pipe, &Request::Speak(req.clone()))?;
    let pipe = &*pipe;
    let stop = AtomicBool::new(false);
    // Writing to the site takes as long as playing does. The helper makes the
    // next sentence only once this one has been taken, so another thread takes
    // it: otherwise there is a silence between sentences.
    thread::scope(|scope| {
        let (sender, replies) = mpsc::sync_channel(AHEAD);
        scope.spawn(|| receive(pipe, sender, &stop));
        let ended = (|| loop {
            if site.aborted() {
                return Ok(End::Aborted);
            }
            let reply = match replies.recv_timeout(Duration::from_millis(5)) {
                Ok(reply) => reply?,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(io::ErrorKind::BrokenPipe.into()),
            };
            *replied = true;
            match reply {
                Reply::Audio(pcm) => site.write(&pcm)?,
                Reply::Done => return Ok(End::Done),
                Reply::Error(message) => return Err(io::Error::other(message)),
                event => site.event(&event),
            }
        })();
        stop.store(true, Ordering::Relaxed);
        // Frees a reader waiting for room, so the scope can end.
        drop(replies);
        ended
    })
}

impl Client {
    pub fn connect(voice_id: &str) -> io::Result<Client> {
        Self::connect_to(&pipe_name(), voice_id, helper_path())
    }

    pub fn connect_to(name: &str, voice_id: &str, helper: Option<PathBuf>) -> io::Result<Client> {
        let mut client = Client { name: name.into(), voice_id: voice_id.into(), helper, pipe: None };
        client.pipe = Some(client.open()?);
        Ok(client)
    }

    /// One attempt to reach a helper that is already there.
    fn try_open(&self) -> io::Result<File> {
        let mut pipe = OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(&self.name)?;
        check_owner(&pipe, &user_sid().map_err(io::Error::other)?)?;
        write_frame(&mut pipe, &Request::Hello { version: VERSION, voice_id: self.voice_id.clone() })?;
        Ok(pipe)
    }

    /// Connects, starting the helper if it is not there.
    fn open(&self) -> io::Result<File> {
        let deadline = Instant::now() + CONNECT;
        let helper = self.helper.as_ref().filter(|p| p.is_file());
        let mut started: Option<Instant> = None;
        loop {
            let error = match self.try_open() {
                Ok(pipe) => return Ok(pipe),
                Err(e) => e,
            };
            let absent = error.kind() == io::ErrorKind::NotFound;
            match helper {
                // Again each second: a start can lose to a helper that is leaving.
                Some(path) if absent && started.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) => {
                    start(path).map_err(io::Error::other)?;
                    started = Some(Instant::now());
                }
                None if absent => return Err(error),
                _ => {}
            }
            if Instant::now() > deadline {
                return Err(error);
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn speak(&mut self, req: &SpeakRequest, site: &dyn Site) -> io::Result<()> {
        let mut retried = false;
        loop {
            let mut pipe = match self.pipe.take() {
                Some(pipe) => pipe,
                None => self.open()?,
            };
            let mut replied = false;
            match exchange(&mut pipe, req, site, &mut replied) {
                Ok(End::Done) => {
                    self.pipe = Some(pipe);
                    return Ok(());
                }
                Ok(End::Aborted) => {
                    // Closing the pipe is what tells the helper to stop. Connect
                    // again at once so it still counts this program.
                    drop(pipe);
                    self.pipe = self.try_open().ok();
                    return Ok(());
                }
                Err(e) if !replied && !retried && broken(&e) => retried = true,
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        fs::File,
        os::windows::io::{AsRawHandle, FromRawHandle},
        sync::Mutex,
        thread,
        time::{Duration, Instant},
    };

    use bluetts_protocol::{Fragment, Request, read_frame, write_frame};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
    use windows::Win32::Security::SECURITY_ATTRIBUTES;
    use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
    use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE};
    use windows::core::HSTRING;

    fn pipe(test: &str) -> String {
        format!(r"\\.\pipe\bluetts-client-{}-{test}", std::process::id())
    }

    /// A stand-in helper's pipe. Like the helper it names this user as owner:
    /// an elevated process's objects otherwise belong to the administrators.
    fn instance(name: &str) -> File {
        let sddl = HSTRING::from(format!("O:{}", bluetts_protocol::user_sid().unwrap()));
        unsafe {
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut descriptor, None).unwrap();
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor.0,
                bInheritHandle: false.into(),
            };
            let handle = CreateNamedPipeW(&HSTRING::from(name), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE, 255, 65536, 65536, 0, Some(&attributes));
            LocalFree(HLOCAL(descriptor.0));
            assert!(!handle.is_invalid());
            File::from_raw_handle(handle.0)
        }
    }

    /// Accepts a client and reads its Hello and Speak.
    fn take(pipe: &mut File) {
        unsafe {
            let _ = ConnectNamedPipe(HANDLE(pipe.as_raw_handle()), None);
        }
        assert!(matches!(read_frame::<Request>(pipe).unwrap(), Request::Hello { .. }));
        assert!(matches!(read_frame::<Request>(pipe).unwrap(), Request::Speak(_)));
    }

    #[derive(Default)]
    struct Recorder {
        audio: Mutex<Vec<u8>>,
        events: Mutex<Vec<String>>,
        abort_after: Cell<Option<Instant>>,
    }

    impl Site for Recorder {
        fn aborted(&self) -> bool {
            self.abort_after.get().is_some_and(|t| Instant::now() >= t)
        }
        fn write(&self, pcm: &[u8]) -> io::Result<()> {
            self.audio.lock().unwrap().extend_from_slice(pcm);
            Ok(())
        }
        fn event(&self, reply: &Reply) {
            self.events.lock().unwrap().push(format!("{reply:?}"));
        }
    }

    fn request() -> SpeakRequest {
        SpeakRequest { rate: 0, volume: 100, fragments: vec![Fragment::Silence { ms: 1 }] }
    }

    fn client(name: &str) -> Client {
        Client::connect_to(name, "noa", None).unwrap()
    }

    #[test]
    fn audio_reaches_site_in_order() {
        let name = pipe("order");
        let mut server = instance(&name);
        let serving = thread::spawn(move || {
            take(&mut server);
            for reply in [
                Reply::Word { src_offset: 0, len: 3, byte_offset: 0 },
                Reply::Audio(vec![1, 2]),
                Reply::Audio(vec![3, 4]),
                Reply::Bookmark { name: "7".into(), byte_offset: 4 },
                Reply::Done,
            ] {
                write_frame(&mut server, &reply).unwrap();
            }
            server
        });
        let site = Recorder::default();
        client(&name).speak(&request(), &site).unwrap();
        serving.join().unwrap();
        assert_eq!(*site.audio.lock().unwrap(), [1, 2, 3, 4]);
        assert_eq!(site.events.lock().unwrap().len(), 2);
    }

    #[test]
    fn abort_returns_within_200ms_of_a_silent_server() {
        let name = pipe("abort");
        let mut server = instance(&name);
        thread::spawn(move || {
            take(&mut server);
            thread::sleep(Duration::from_secs(5));
        });
        let site = Recorder::default();
        let mut client = client(&name);
        let abort_at = Instant::now() + Duration::from_millis(100);
        site.abort_after.set(Some(abort_at));
        client.speak(&request(), &site).unwrap();
        assert!(abort_at.elapsed() < Duration::from_millis(200), "{:?}", abort_at.elapsed());
    }

    #[test]
    fn server_dying_mid_reply_is_an_error() {
        let name = pipe("dies");
        let mut server = instance(&name);
        thread::spawn(move || {
            take(&mut server);
            write_frame(&mut server, &Reply::Audio(vec![0; 10])).unwrap();
        });
        let site = Recorder::default();
        assert!(client(&name).speak(&request(), &site).is_err());
        assert_eq!(site.audio.lock().unwrap().len(), 10);
    }

    #[test]
    fn broken_before_the_first_reply_is_retried_once() {
        let name = pipe("retry");
        let mut first = instance(&name);
        let serving = thread::spawn({
            let name = name.clone();
            move || {
                take(&mut first);
                let mut second = instance(&name);
                drop(first);
                take(&mut second);
                write_frame(&mut second, &Reply::Done).unwrap();
                second
            }
        });
        client(&name).speak(&request(), &Recorder::default()).unwrap();
        serving.join().unwrap();
    }

    #[test]
    fn an_error_reply_is_an_error_with_its_message() {
        let name = pipe("error");
        let mut server = instance(&name);
        thread::spawn(move || {
            take(&mut server);
            write_frame(&mut server, &Reply::Error("no models".into())).unwrap();
            thread::sleep(Duration::from_secs(1));
        });
        let e = client(&name).speak(&request(), &Recorder::default()).unwrap_err();
        assert!(e.to_string().contains("no models"));
    }

    #[test]
    fn a_pipe_owned_by_someone_else_is_refused() {
        let name = pipe("owner");
        let _server = instance(&name);
        let client = OpenOptions::new().read(true).write(true).open(&name).unwrap();
        check_owner(&client, &bluetts_protocol::user_sid().unwrap()).unwrap();
        let e = check_owner(&client, "S-1-5-18").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn no_helper_and_no_exe_fails_within_11s() {
        let started = Instant::now();
        assert!(Client::connect_to(&pipe("nobody"), "noa", None).is_err());
        assert!(started.elapsed() < Duration::from_secs(11));
    }

    /// Plays slowly, as a sound card does, counting what it has been given.
    #[derive(Default)]
    struct Speakers(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl Site for Speakers {
        fn aborted(&self) -> bool {
            false
        }
        fn write(&self, _pcm: &[u8]) -> io::Result<()> {
            thread::sleep(Duration::from_millis(50));
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
        fn event(&self, _reply: &Reply) {}
    }

    /// The helper makes the next sentence only once this one is sent, so audio
    /// must be taken from it faster than it is played.
    #[test]
    fn the_helper_is_not_held_up_by_playback() {
        const PIECES: usize = 40;
        let name = pipe("ahead");
        let mut server = instance(&name);
        let played = Speakers::default();
        let heard = played.0.clone();
        let serving = thread::spawn(move || {
            take(&mut server);
            for _ in 0..PIECES {
                write_frame(&mut server, &Reply::Audio(vec![0; 8_820])).unwrap();
            }
            let played_when_sent = heard.load(std::sync::atomic::Ordering::SeqCst);
            write_frame(&mut server, &Reply::Done).unwrap();
            (played_when_sent, server)
        });
        let mut client = Client::connect_to(&name, "noa", None).unwrap();
        client.speak(&request(), &played).unwrap();
        let (played_when_sent, _server) = serving.join().unwrap();
        assert_eq!(played.0.load(std::sync::atomic::Ordering::SeqCst), PIECES);
        assert!(played_when_sent < PIECES / 2, "the helper waited for {played_when_sent} of {PIECES} to play");
    }
}
