//! The SAPI voice: turns what a program asks into a request for the helper,
//! and the replies into audio and events.

use std::{
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Mutex, PoisonError},
    thread,
};

use bluetts_protocol::{Fragment, Reply, SpeakRequest};
use windows::Win32::Foundation::{E_FAIL, E_OUTOFMEMORY, E_POINTER, LPARAM, WPARAM};
use windows::Win32::Media::Audio::{WAVE_FORMAT_PCM, WAVEFORMATEX};
use windows::Win32::Media::Speech::{
    ISpObjectToken, ISpObjectWithToken, ISpObjectWithToken_Impl, ISpTTSEngine, ISpTTSEngine_Impl,
    ISpTTSEngineSite, SPEI_TTS_BOOKMARK, SPEI_WORD_BOUNDARY, SPET_LPARAM_IS_STRING,
    SPET_LPARAM_IS_UNDEFINED, SPEVENT, SPVA_Bookmark, SPVA_Pronounce, SPVA_Silence, SPVA_Speak,
    SPVA_SpellOut, SPVES_ABORT, SPVES_SKIP, SPVTEXTFRAG,
};
use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree};
use windows::core::{GUID, Result, implement};

use crate::client::{Client, Site};

/// `SPDFID_WaveFormatEx`.
const WAVE_FORMAT_ID: GUID = GUID::from_u128(0xC31ADBAE_527F_4FF5_A230_F62BB61FF70C);

/// The text, bookmarks and silences of SAPI's fragment list.
///
/// # Safety
/// `frag` is null or a list SAPI built.
pub unsafe fn fragments(mut frag: *const SPVTEXTFRAG) -> Vec<Fragment> {
    let mut out = Vec::new();
    while let Some(f) = unsafe { frag.as_ref() } {
        let text = if f.pTextStart.is_null() {
            String::new()
        } else {
            // Lossy keeps one unit per unit, so offsets stay right.
            String::from_utf16_lossy(unsafe {
                std::slice::from_raw_parts(f.pTextStart.0, f.ulTextLen as usize)
            })
        };
        let action = f.State.eAction;
        if [SPVA_Speak, SPVA_Pronounce, SPVA_SpellOut].contains(&action) {
            if !text.is_empty() {
                out.push(Fragment::Text {
                    text,
                    src_offset: f.ulTextSrcOffset,
                    lang_id: f.State.LangID,
                    rate: f.State.RateAdj,
                    volume: f.State.Volume,
                });
            }
        } else if action == SPVA_Silence {
            out.push(Fragment::Silence { ms: f.State.SilenceMSecs });
        } else if action == SPVA_Bookmark {
            out.push(Fragment::Bookmark { name: text });
        }
        frag = f.pNext;
    }
    out
}

/// The SAPI event for a reply. A bookmark's name is put in `name`, which must
/// live until the event is added.
pub fn event(reply: &Reply, name: &mut Vec<u16>) -> Option<SPEVENT> {
    let (id, lparam_type, wparam, lparam, offset) = match reply {
        Reply::Word { src_offset, len, byte_offset } => (
            SPEI_WORD_BOUNDARY,
            SPET_LPARAM_IS_UNDEFINED,
            *len as usize,
            *src_offset as isize,
            *byte_offset,
        ),
        Reply::Bookmark { name: mark, byte_offset } => {
            *name = mark.encode_utf16().chain([0]).collect();
            let digits: String = mark.trim().chars().take_while(char::is_ascii_digit).collect();
            (
                SPEI_TTS_BOOKMARK,
                SPET_LPARAM_IS_STRING,
                digits.parse().unwrap_or(0),
                name.as_ptr() as isize,
                *byte_offset,
            )
        }
        _ => return None,
    };
    Some(SPEVENT {
        _bitfield: id.0 | (lparam_type.0 << 16),
        ulStreamNum: 0,
        ullAudioStreamOffset: offset,
        wParam: WPARAM(wparam),
        lParam: LPARAM(lparam),
    })
}

struct Output<'a>(&'a ISpTTSEngineSite);

impl Site for Output<'_> {
    fn aborted(&self) -> bool {
        let actions = unsafe { self.0.GetActions() };
        if actions & SPVES_SKIP.0 as u32 != 0 {
            // The program waits for an answer. Skipping is not done yet, so
            // the answer is that nothing was skipped.
            let (mut kind, mut items) = (Default::default(), 0);
            unsafe {
                if self.0.GetSkipInfo(&mut kind, &mut items).is_ok() {
                    let _ = self.0.CompleteSkip(0);
                }
            }
        }
        actions & SPVES_ABORT.0 as u32 != 0
    }

    fn write(&self, pcm: &[u8]) -> io::Result<()> {
        unsafe { self.0.Write(pcm.as_ptr().cast(), pcm.len() as u32) }
            .map(|_| ())
            .map_err(io::Error::other)
    }

    fn event(&self, reply: &Reply) {
        let mut name = Vec::new();
        if let Some(event) = event(reply, &mut name) {
            // An event nobody takes is not a reason to stop speaking.
            let _ = unsafe { self.0.AddEvents(&event, 1) };
        }
    }
}

#[derive(Default)]
struct Voice {
    id: String,
    client: Option<Client>,
}

#[implement(ISpTTSEngine, ISpObjectWithToken)]
pub struct Engine {
    token: Mutex<Option<ISpObjectToken>>,
    voice: Arc<Mutex<Voice>>,
}

impl Engine {
    pub fn new() -> Self {
        Self { token: Mutex::new(None), voice: Arc::default() }
    }
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// No panic may cross into the host program.
fn guard<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err(E_FAIL.into()))
}

impl ISpObjectWithToken_Impl for Engine_Impl {
    fn SetObjectToken(&self, token: Option<&ISpObjectToken>) -> Result<()> {
        guard(|| {
            let token = token.ok_or(E_POINTER)?;
            let id = unsafe {
                let raw = token.GetId()?;
                let id = raw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(raw.0.cast()));
                id.rsplit('\\').next().unwrap_or_default().to_string()
            };
            *lock(&self.token) = Some(token.clone());
            *lock(&self.voice) = Voice { id, client: None };
            // Start the helper now, so it loads before the first sentence.
            let voice = self.voice.clone();
            thread::spawn(move || {
                let mut voice = lock(&voice);
                if voice.client.is_none() {
                    voice.client = Client::connect(&voice.id).ok();
                }
            });
            Ok(())
        })
    }

    fn GetObjectToken(&self) -> Result<ISpObjectToken> {
        lock(&self.token).clone().ok_or_else(|| E_FAIL.into())
    }
}

impl ISpTTSEngine_Impl for Engine_Impl {
    fn Speak(
        &self,
        _flags: u32,
        _format_id: *const GUID,
        _format: *const WAVEFORMATEX,
        text: *const SPVTEXTFRAG,
        site: Option<&ISpTTSEngineSite>,
    ) -> Result<()> {
        guard(|| {
            let site = site.ok_or(E_POINTER)?;
            let request = SpeakRequest {
                rate: unsafe { site.GetRate() }.unwrap_or(0),
                volume: unsafe { site.GetVolume() }.map_or(100, u32::from),
                fragments: unsafe { fragments(text) },
            };
            let mut voice = lock(&self.voice);
            if voice.client.is_none() {
                voice.client = Some(Client::connect(&voice.id).map_err(|_| E_FAIL)?);
            }
            let client = voice.client.as_mut().ok_or(E_FAIL)?;
            client.speak(&request, &Output(site)).map_err(|_| E_FAIL.into())
        })
    }

    fn GetOutputFormat(
        &self,
        _target_id: *const GUID,
        _target: *const WAVEFORMATEX,
        format_id: *mut GUID,
        format: *mut *mut WAVEFORMATEX,
    ) -> Result<()> {
        if format_id.is_null() || format.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            let out = CoTaskMemAlloc(size_of::<WAVEFORMATEX>()).cast::<WAVEFORMATEX>();
            if out.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            out.write_unaligned(WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: 1,
                nSamplesPerSec: 44_100,
                nAvgBytesPerSec: 88_200,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            });
            *format = out;
            *format_id = WAVE_FORMAT_ID;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bluetts_protocol::{Fragment, Reply};
    use windows::Win32::Media::Speech::{
        ISpEventSink_Impl, ISpTTSEngineSite_Impl, SPVES_SKIP, SPVSKIPTYPE, SPVST_SENTENCE,
    };
    use windows::Win32::Media::Speech::{SPVA_Bookmark, SPVA_Section, SPVA_Silence, SPVA_Speak, SPVACTIONS};

    fn frag(action: SPVACTIONS, text: &[u16], offset: u32) -> SPVTEXTFRAG {
        let mut f: SPVTEXTFRAG = unsafe { std::mem::zeroed() };
        f.State.eAction = action;
        f.State.LangID = 0x409;
        f.State.RateAdj = 2;
        f.State.Volume = 80;
        f.State.SilenceMSecs = 250;
        f.pTextStart = windows::core::PCWSTR(text.as_ptr());
        f.ulTextLen = text.len() as u32;
        f.ulTextSrcOffset = offset;
        f
    }

    #[test]
    fn fragments_follow_the_list_and_skip_what_is_not_spoken() {
        let words: Vec<u16> = "שלום 😀".encode_utf16().collect();
        let mark: Vec<u16> = "7".encode_utf16().collect();
        let mut list = [
            frag(SPVA_Speak, &words, 12),
            frag(SPVA_Bookmark, &mark, 30),
            frag(SPVA_Silence, &[], 0),
            frag(SPVA_Section, &words, 40),
        ];
        for i in (0..list.len() - 1).rev() {
            list[i].pNext = &mut list[i + 1];
        }
        let got = unsafe { fragments(&list[0]) };
        assert_eq!(
            got,
            [
                Fragment::Text { text: "שלום 😀".into(), src_offset: 12, lang_id: 0x409, rate: 2, volume: 80 },
                Fragment::Bookmark { name: "7".into() },
                Fragment::Silence { ms: 250 },
            ]
        );
    }

    /// A site that asks to skip until it is answered.
    #[implement(ISpTTSEngineSite)]
    struct Skipping(std::rc::Rc<std::cell::Cell<i32>>);

    impl ISpEventSink_Impl for Skipping_Impl {
        fn AddEvents(&self, _: *const SPEVENT, _: u32) -> Result<()> {
            Ok(())
        }
        fn GetEventInterest(&self, _: *mut u64) -> Result<()> {
            Ok(())
        }
    }

    impl ISpTTSEngineSite_Impl for Skipping_Impl {
        fn GetActions(&self) -> u32 {
            if self.0.get() < 0 { SPVES_SKIP.0 as u32 } else { 0 }
        }
        fn Write(&self, _: *const std::ffi::c_void, n: u32) -> Result<u32> {
            Ok(n)
        }
        fn GetRate(&self) -> Result<i32> {
            Ok(0)
        }
        fn GetVolume(&self) -> Result<u16> {
            Ok(100)
        }
        fn GetSkipInfo(&self, kind: *mut SPVSKIPTYPE, items: *mut i32) -> Result<()> {
            unsafe {
                *kind = SPVST_SENTENCE;
                *items = 3;
            }
            Ok(())
        }
        fn CompleteSkip(&self, skipped: i32) -> Result<()> {
            self.0.set(skipped);
            Ok(())
        }
    }

    #[test]
    fn a_skip_request_is_answered_so_the_program_is_not_left_waiting() {
        let answer = std::rc::Rc::new(std::cell::Cell::new(-1));
        let site: ISpTTSEngineSite = Skipping(answer.clone()).into();
        assert!(!Output(&site).aborted());
        assert_eq!(answer.get(), 0, "nothing skipped, but answered");
    }

    #[test]
    fn events_carry_what_sapi_expects() {
        let mut name = Vec::new();
        let word = event(&Reply::Word { src_offset: 9, len: 4, byte_offset: 100 }, &mut name).unwrap();
        assert_eq!(word._bitfield & 0xFFFF, 5);
        assert_eq!((word.wParam.0, word.lParam.0, word.ullAudioStreamOffset), (4, 9, 100));

        let mark = event(&Reply::Bookmark { name: "42".into(), byte_offset: 8 }, &mut name).unwrap();
        assert_eq!(mark._bitfield & 0xFFFF, 4);
        assert_eq!(mark._bitfield >> 16, 4, "lParam is a string");
        assert_eq!(mark.wParam.0, 42);
        assert_eq!(mark.lParam.0, name.as_ptr() as isize);
        assert_eq!(name, [52, 50, 0]);
        assert!(event(&Reply::Done, &mut name).is_none());
    }
}
