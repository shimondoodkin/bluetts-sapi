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
use windows_registry::LOCAL_MACHINE;

pub const ENGINE_CLSID: GUID = GUID::from_u128(0xC8711049_BCA1_47EB_BFA0_A5D626E74FED);
pub const ENGINE_CLSID_STR: &str = "C8711049-BCA1-47EB-BFA0-A5D626E74FED";
pub const ENUM_CLSID: GUID = GUID::from_u128(0x2588FBFE_9930_4F34_B73F_FD2EA39FFD50);
const ENUM_CLSID_STR: &str = "2588FBFE-9930-4F34-B73F-FD2EA39FFD50";

/// HKLM; Windows redirects it for the 32-bit DLL, so each view gets its own.
const ENUM_KEY: &str = r"SOFTWARE\Microsoft\Speech\Voices\TokenEnums\BlueTTS";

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
        if *clsid != ENUM_CLSID && *clsid != ENGINE_CLSID {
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
    let _ = LOCAL_MACHINE.remove_tree(ENUM_KEY);
    for clsid in [ENGINE_CLSID_STR, ENUM_CLSID_STR] {
        let _ = LOCAL_MACHINE.remove_tree(format!(r"SOFTWARE\Classes\CLSID\{{{clsid}}}"));
    }
    S_OK
}

fn register() -> windows::core::Result<()> {
    let dll = dll_path().ok_or_else(|| windows::core::Error::from(E_FAIL))?;
    for (clsid, name) in [(ENGINE_CLSID_STR, "BlueTTS voice"), (ENUM_CLSID_STR, "BlueTTS voice list")] {
        let key = LOCAL_MACHINE.create(format!(r"SOFTWARE\Classes\CLSID\{{{clsid}}}"))?;
        key.set_string("", name)?;
        let server = key.create("InprocServer32")?;
        server.set_string("", &dll)?;
        server.set_string("ThreadingModel", "Both")?;
    }
    LOCAL_MACHINE.create(ENUM_KEY)?.set_string("CLSID", &format!("{{{ENUM_CLSID_STR}}}"))?;
    Ok(())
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
