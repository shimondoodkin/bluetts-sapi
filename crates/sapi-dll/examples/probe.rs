//! Speaks through SAPI and prints the events a program receives. It plays to
//! the sound device at volume 0, so it is silent: SAPI delivers no events when
//! the output is a file.
//! Usage: probe <voice token id> <text, may hold SAPI XML>

use windows::Win32::Media::Speech::{
    ISpObjectToken, ISpVoice, SPEVENT, SPF_ASYNC, SPF_IS_XML, SpObjectToken, SpVoice,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, Result};

/// End of stream, bookmarks and word boundaries, with the two bits SAPI requires.
const EVENTS: u64 = (1 << 2) | (1 << 4) | (1 << 5) | (1 << 30) | (1 << 33);

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, token_id, text] = &args[..] else {
        eprintln!("usage: probe <token id> <text>");
        std::process::exit(2);
    };
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let token: ISpObjectToken = CoCreateInstance(&SpObjectToken, None, CLSCTX_ALL)?;
        token.SetId(PCWSTR::null(), &HSTRING::from(token_id.as_str()), false)?;
        let voice: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL)?;
        voice.SetVoice(&token)?;
        voice.SetVolume(0)?;
        voice.SetNotifyWin32Event()?;
        voice.SetInterest(EVENTS, EVENTS)?;
        voice.Speak(&HSTRING::from(text.as_str()), (SPF_IS_XML.0 | SPF_ASYNC.0) as u32, None)?;
        loop {
            let mut event = SPEVENT::default();
            let mut fetched = 0;
            voice.GetEvents(1, &mut event, &mut fetched)?;
            if fetched == 0 {
                voice.WaitForNotifyEvent(60_000)?;
                continue;
            }
            match event._bitfield & 0xFFFF {
                5 => println!("word {} {} {}", event.lParam.0, event.wParam.0, event.ullAudioStreamOffset),
                4 => {
                    let name = PWSTR(event.lParam.0 as *mut u16);
                    println!("bookmark {} {}", name.to_string().unwrap_or_default(), event.wParam.0);
                    CoTaskMemFree(Some(name.0.cast()));
                }
                2 => return Ok(()),
                _ => {}
            }
        }
    }
}
