//! The DLL's COM entry points and registration.

use std::ffi::c_void;

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_POINTER, HMODULE, S_FALSE, S_OK,
};
use windows::Win32::Media::Speech::ISpTTSEngine;
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows::core::{GUID, HRESULT, IUnknown, Interface, PCWSTR, implement};
use windows_registry::{Key, LOCAL_MACHINE};

pub const ENGINE_CLSID: GUID = GUID::from_u128(0xC8711049_BCA1_47EB_BFA0_A5D626E74FED);
pub const ENGINE_CLSID_STR: &str = bluetts_voices::tokens::ENGINE_CLSID;
pub const ENUM_CLSID: GUID = GUID::from_u128(0x2588FBFE_9930_4F34_B73F_FD2EA39FFD50);
const ENUM_CLSID_STR: &str = "2588FBFE-9930-4F34-B73F-FD2EA39FFD50";

pub const ONECORE_CLSID: GUID = GUID::from_u128(0x7A1D5C3E_4B2F_4E8A_9C61_0D3F8B5A2E47);
const ONECORE_CLSID_STR: &str = "7A1D5C3E-4B2F-4E8A-9C61-0D3F8B5A2E47";

/// The voice list goes in both of Windows' voice categories: most programs read
/// `Speech`, but Chrome and Edge read only `Speech_OneCore`, and take a single
/// language from each voice, so that list has its own. Under HKLM, which
/// Windows redirects for the 32-bit DLL, so each view gets its own.
const ENUM_KEYS: [(&str, &str); 2] = [
    (r"SOFTWARE\Microsoft\Speech\Voices\TokenEnums\BlueTTS", ENUM_CLSID_STR),
    (r"SOFTWARE\Microsoft\Speech_OneCore\Voices\TokenEnums\BlueTTS", ONECORE_CLSID_STR),
];

fn list_voices(root: &Key) -> windows::core::Result<()> {
    for (path, list) in ENUM_KEYS {
        root.create(path)?.set_string("CLSID", &format!("{{{list}}}"))?;
    }
    Ok(())
}

fn unlist_voices(root: &Key) {
    for (path, _) in ENUM_KEYS {
        let _ = root.remove_tree(path);
    }
}

/// Makes the voice list or a voice, whichever it was built for.
#[implement(IClassFactory)]
struct Factory(GUID);

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Option<&IUnknown>,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        if object.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *object = std::ptr::null_mut() };
        if outer.is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let made = std::panic::catch_unwind(|| -> windows::core::Result<IUnknown> {
            if self.0 == ENUM_CLSID {
                crate::enumerator::voices()?.cast()
            } else if self.0 == ONECORE_CLSID {
                crate::enumerator::voices_per_language()?.cast()
            } else {
                let engine: ISpTTSEngine = crate::engine::Engine::new().into();
                engine.cast()
            }
        })
        .map_err(|_| windows::core::Error::from(E_FAIL))??;
        unsafe { made.query(iid, object).ok() }
    }

    fn LockServer(&self, _lock: windows::Win32::Foundation::BOOL) -> windows::core::Result<()> {
        Ok(())
    }
}

/// # Safety
/// Called by COM with valid pointers.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    if clsid.is_null() || iid.is_null() || object.is_null() {
        return E_POINTER;
    }
    unsafe {
        *object = std::ptr::null_mut();
        if ![ENUM_CLSID, ONECORE_CLSID, ENGINE_CLSID].contains(&*clsid) {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory(*clsid).into();
        factory.query(iid, object)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    match register() {
        Ok(()) => S_OK,
        Err(e) => e.code(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    unlist_voices(LOCAL_MACHINE);
    for clsid in [ENGINE_CLSID_STR, ENUM_CLSID_STR, ONECORE_CLSID_STR] {
        let _ = LOCAL_MACHINE.remove_tree(format!(r"SOFTWARE\Classes\CLSID\{{{clsid}}}"));
    }
    S_OK
}

fn register() -> windows::core::Result<()> {
    let dll = dll_path().ok_or_else(|| windows::core::Error::from(E_FAIL))?;
    for (clsid, name) in [
        (ENGINE_CLSID_STR, "BlueTTS voice"),
        (ENUM_CLSID_STR, "BlueTTS voice list"),
        (ONECORE_CLSID_STR, "BlueTTS voice list for Chromium"),
    ] {
        let key = LOCAL_MACHINE.create(format!(r"SOFTWARE\Classes\CLSID\{{{clsid}}}"))?;
        key.set_string("", name)?;
        let server = key.create("InprocServer32")?;
        server.set_string("", &dll)?;
        server.set_string("ThreadingModel", "Both")?;
    }
    list_voices(LOCAL_MACHINE)
}

/// Full path of this DLL.
pub fn dll_path() -> Option<String> {
    let mut module = HMODULE::default();
    let mut buffer = vec![0u16; 1024];
    let length = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(dll_path as *const () as *const u16),
            &mut module,
        )
        .ok()?;
        GetModuleFileNameW(module, &mut buffer) as usize
    };
    (length > 0).then(|| String::from_utf16_lossy(&buffer[..length]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_registry::CURRENT_USER;

    #[test]
    fn the_voice_list_is_in_both_of_windows_voice_categories() {
        let path = format!(r"Software\BlueTTS\Test{}", std::process::id());
        let root = CURRENT_USER.create(&path).unwrap();
        list_voices(&root).unwrap();
        // Chrome and Edge read only the OneCore one; most programs only the other.
        for (category, list) in [("Speech", ENUM_CLSID_STR), ("Speech_OneCore", ONECORE_CLSID_STR)] {
            let key = root
                .open(format!(r"SOFTWARE\Microsoft\{category}\Voices\TokenEnums\BlueTTS"))
                .unwrap_or_else(|e| panic!("{category}: {e}"));
            assert_eq!(key.get_string("CLSID").unwrap(), format!("{{{list}}}"));
        }
        unlist_voices(&root);
        for category in ["Speech", "Speech_OneCore"] {
            let gone = root.open(format!(r"SOFTWARE\Microsoft\{category}\Voices\TokenEnums\BlueTTS"));
            assert!(gone.is_err(), "{category} still listed");
        }
        CURRENT_USER.remove_tree(&path).unwrap();
    }
}
