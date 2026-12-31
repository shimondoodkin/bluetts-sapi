//! Messages between the SAPI DLL and the helper, over a named pipe.
//!
//! A frame is a `u32` little-endian length, a kind byte and the payload: JSON,
//! except audio, which is raw 44.1 kHz 16-bit mono PCM.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const VERSION: u32 = 1;
const MAX_FRAME: u32 = 16 * 1024 * 1024;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Hello { version: u32, voice_id: String },
    Speak(SpeakRequest),
    /// A second launch asking the running helper to open its window.
    Show,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeakRequest {
    pub rate: i32,
    pub volume: u32,
    pub fragments: Vec<Fragment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Fragment {
    Text { text: String, src_offset: u32, lang_id: u16, rate: i32, volume: u32 },
    Bookmark { name: String },
    Silence { ms: u32 },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum Reply {
    Audio(Vec<u8>),
    Word { src_offset: u32, len: u32, byte_offset: u64 },
    Bookmark { name: String, byte_offset: u64 },
    Done,
    Error(String),
}

pub trait Frame: Sized {
    fn encode(&self) -> io::Result<(u8, std::borrow::Cow<'_, [u8]>)>;
    fn decode(kind: u8, payload: Vec<u8>) -> io::Result<Self>;
}

const HELLO: u8 = 1;
const SPEAK: u8 = 2;
const SHOW: u8 = 3;
const AUDIO: u8 = 1;
const EVENT: u8 = 2;

fn invalid(e: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e)
}

fn json<T: DeserializeOwned>(payload: &[u8]) -> io::Result<T> {
    serde_json::from_slice(payload).map_err(invalid)
}

impl Frame for Request {
    fn encode(&self) -> io::Result<(u8, std::borrow::Cow<'_, [u8]>)> {
        let kind = match self {
            Request::Hello { .. } => HELLO,
            Request::Speak(_) => SPEAK,
            Request::Show => SHOW,
        };
        Ok((kind, serde_json::to_vec(self)?.into()))
    }

    fn decode(kind: u8, payload: Vec<u8>) -> io::Result<Self> {
        match kind {
            HELLO | SPEAK | SHOW => json(&payload),
            _ => Err(invalid("unknown request kind")),
        }
    }
}

impl Frame for Reply {
    fn encode(&self) -> io::Result<(u8, std::borrow::Cow<'_, [u8]>)> {
        Ok(match self {
            Reply::Audio(pcm) => (AUDIO, pcm.as_slice().into()),
            other => (EVENT, serde_json::to_vec(other)?.into()),
        })
    }

    fn decode(kind: u8, payload: Vec<u8>) -> io::Result<Self> {
        match kind {
            AUDIO => Ok(Reply::Audio(payload)),
            EVENT => json(&payload),
            _ => Err(invalid("unknown reply kind")),
        }
    }
}

pub fn write_frame<T: Frame>(w: &mut impl Write, m: &T) -> io::Result<()> {
    let (kind, payload) = m.encode()?;
    let length = u32::try_from(payload.len() + 1).ok().filter(|n| *n <= MAX_FRAME);
    let length = length.ok_or_else(|| invalid("message too large"))?;
    let mut frame = Vec::with_capacity(payload.len() + 5);
    frame.extend(length.to_le_bytes());
    frame.push(kind);
    frame.extend_from_slice(&payload);
    w.write_all(&frame)
}

pub fn read_frame<T: Frame>(r: &mut impl Read) -> io::Result<T> {
    let mut header = [0u8; 4];
    r.read_exact(&mut header)?;
    let length = u32::from_le_bytes(header);
    if length == 0 || length > MAX_FRAME {
        return Err(invalid(format!("frame of {length} bytes")));
    }
    let mut kind = [0u8; 1];
    r.read_exact(&mut kind)?;
    let mut payload = vec![0u8; length as usize - 1];
    r.read_exact(&mut payload)?;
    T::decode(kind[0], payload)
}

/// `BLUETTS_SAPI_PIPE`, else a pipe named after the signed-in user.
#[cfg(windows)]
pub fn pipe_name() -> String {
    std::env::var("BLUETTS_SAPI_PIPE")
        .unwrap_or_else(|_| format!(r"\\.\pipe\bluetts-{}", user_sid().unwrap_or_else(|_| "user".into())))
}

fn override_if(name: &str, elevated: bool) -> Option<std::ffi::OsString> {
    std::env::var_os(name).filter(|_| !elevated)
}

/// An environment variable naming code to run. Ignored in an elevated process:
/// any ordinary program can set the user's environment.
#[cfg(windows)]
pub fn trusted_override(name: &str) -> Option<std::ffi::OsString> {
    override_if(name, is_elevated())
}

/// Whether this process runs as administrator; true when that cannot be told.
#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return true;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut length = 0;
        let got = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        );
        let _ = CloseHandle(token);
        got.is_err() || elevation.TokenIsElevated != 0
    }
}

/// The security identifier of the user this process runs as.
#[cfg(windows)]
pub fn user_sid() -> windows::core::Result<String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        // u64s keep the TOKEN_USER inside aligned.
        let mut buffer = [0u64; 64];
        let mut length = 0;
        let got = GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut length,
        );
        let _ = CloseHandle(token);
        got?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = windows::core::PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let sid = text.to_string().unwrap_or_default();
        LocalFree(HLOCAL(text.0.cast()));
        Ok(sid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, ErrorKind};

    fn round_trip<T: Frame + PartialEq + std::fmt::Debug>(message: T) {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &message).unwrap();
        let mut cursor = Cursor::new(bytes);
        assert_eq!(read_frame::<T>(&mut cursor).unwrap(), message);
        assert_eq!(cursor.position() as usize, cursor.get_ref().len());
    }

    #[test]
    fn round_trips_every_message() {
        round_trip(Request::Hello { version: VERSION, voice_id: "noa".into() });
        round_trip(Request::Speak(SpeakRequest {
            rate: -3,
            volume: 80,
            fragments: vec![
                Fragment::Text { text: "שָׁלוֹם 😀".into(), src_offset: 7, lang_id: 0x40D, rate: 2, volume: 50 },
                Fragment::Bookmark { name: "7".into() },
                Fragment::Silence { ms: 500 },
            ],
        }));
        round_trip(Request::Show);
        round_trip(Reply::Audio(vec![0, 1, 255]));
        round_trip(Reply::Word { src_offset: 3, len: 4, byte_offset: 1 << 40 });
        round_trip(Reply::Bookmark { name: "x".into(), byte_offset: 9 });
        round_trip(Reply::Done);
        round_trip(Reply::Error("אין מודלים".into()));
    }

    #[test]
    fn audio_is_not_json_encoded() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &Reply::Audio(vec![200; 1000])).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[..4].try_into().unwrap()), 1001);
        assert_eq!(bytes.len(), 4 + 1001);
    }

    #[test]
    fn oversize_length_is_rejected() {
        let mut bytes = (16 * 1024 * 1024 + 1u32).to_le_bytes().to_vec();
        bytes.push(1);
        let e = read_frame::<Reply>(&mut Cursor::new(bytes)).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn empty_and_unknown_frames_are_invalid() {
        for bytes in [vec![0, 0, 0, 0], vec![1, 0, 0, 0, 99]] {
            let e = read_frame::<Reply>(&mut Cursor::new(bytes)).unwrap_err();
            assert_eq!(e.kind(), ErrorKind::InvalidData);
        }
    }

    #[test]
    fn truncated_frame_is_unexpected_eof() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &Reply::Error("boom".into())).unwrap();
        bytes.pop();
        let e = read_frame::<Reply>(&mut Cursor::new(bytes)).unwrap_err();
        assert_eq!(e.kind(), ErrorKind::UnexpectedEof);
    }

    #[test]
    fn environment_overrides_are_ignored_when_elevated() {
        assert!(override_if("PATH", false).is_some());
        assert!(override_if("PATH", true).is_none());
    }

    #[test]
    fn pipe_name_is_per_user() {
        if std::env::var_os("BLUETTS_SAPI_PIPE").is_none() {
            assert!(pipe_name().starts_with(r"\\.\pipe\bluetts-S-1-"), "{}", pipe_name());
        }
    }
}
