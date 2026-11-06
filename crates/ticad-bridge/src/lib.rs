//! Rust side of the headless-KiCad bridge (`cpp/ticad_bridge`).
//!
//! The library is loaded at runtime, so ticad builds and runs without a KiCad build. Point
//! `TICAD_KICAD_BRIDGE` at `libticad_bridge.so`, or build it with `scripts/build-kicad.sh
//! ticad_bridge` (found automatically under `third_party/kicad-build`).

use libloading::{Library, Symbol};
use serde_json::Value;
use std::ffi::{c_char, c_int, CStr, CString};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone)]
pub struct BridgeError(pub String);
impl std::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "kicad bridge: {}", self.0)
    }
}
impl std::error::Error for BridgeError {}

type R<T> = Result<T, BridgeError>;

struct Api {
    _lib: Library,
    init: unsafe extern "C" fn() -> c_int,
    open: unsafe extern "C" fn(*const c_char, *mut *mut c_char) -> *mut std::ffi::c_void,
    close: unsafe extern "C" fn(*mut std::ffi::c_void),
    drc: unsafe extern "C" fn(*mut std::ffi::c_void, c_int) -> *mut c_char,
    clearance: unsafe extern "C" fn(*mut std::ffi::c_void, *const c_char, *const c_char, *const c_char) -> *mut c_char,
    fill: unsafe extern "C" fn(*mut std::ffi::c_void) -> c_int,
    save: unsafe extern "C" fn(*mut std::ffi::c_void, *const c_char, *mut *mut c_char) -> c_int,
    info: unsafe extern "C" fn(*mut std::ffi::c_void) -> *mut c_char,
    free: unsafe extern "C" fn(*mut c_char),
}

// KiCad's globals are not thread-safe: every call goes through this lock.
static API: OnceLock<Result<Mutex<Api>, String>> = OnceLock::new();

pub fn library_path() -> PathBuf {
    if let Ok(p) = std::env::var("TICAD_KICAD_BRIDGE") {
        return p.into();
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    root.join("third_party/kicad-build/ticad_bridge/libticad_bridge.so")
}

fn api() -> R<std::sync::MutexGuard<'static, Api>> {
    let a = API.get_or_init(|| unsafe {
        let lib = Library::new(library_path()).map_err(|e| format!("load {}: {e}", library_path().display()))?;
        macro_rules! sym {
            ($n:literal) => {{
                let s: Symbol<_> = lib.get($n).map_err(|e| format!("symbol {}: {e}", String::from_utf8_lossy($n)))?;
                *s
            }};
        }
        let api = Api {
            init: sym!(b"tk_init"),
            open: sym!(b"tk_open"),
            close: sym!(b"tk_close"),
            drc: sym!(b"tk_drc"),
            clearance: sym!(b"tk_clearance"),
            fill: sym!(b"tk_fill_zones"),
            save: sym!(b"tk_save"),
            info: sym!(b"tk_info"),
            free: sym!(b"tk_free"),
            _lib: lib,
        };
        if (api.init)() != 0 {
            return Err("headless KiCad init failed".into());
        }
        Ok(Mutex::new(api))
    });
    match a {
        Ok(m) => Ok(m.lock().unwrap_or_else(|p| p.into_inner())),
        Err(e) => Err(BridgeError(e.clone())),
    }
}

/// Is the bridge library available?
pub fn available() -> bool {
    api().is_ok()
}

unsafe fn take(a: &Api, p: *mut c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    unsafe { (a.free)(p) };
    s
}

/// A board loaded in headless KiCad.
pub struct KicadBoard {
    h: *mut std::ffi::c_void,
}

// Access is serialised through the API mutex.
unsafe impl Send for KicadBoard {}

impl KicadBoard {
    pub fn open(path: &std::path::Path) -> R<KicadBoard> {
        let a = api()?;
        let c = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| BridgeError(e.to_string()))?;
        let mut err: *mut c_char = std::ptr::null_mut();
        let h = unsafe { (a.open)(c.as_ptr(), &mut err) };
        if h.is_null() {
            return Err(BridgeError(unsafe { take(&a, err) }));
        }
        Ok(KicadBoard { h })
    }

    fn json(&self, f: impl FnOnce(&Api) -> *mut c_char) -> R<Value> {
        let a = api()?;
        let s = unsafe { take(&a, f(&a)) };
        serde_json::from_str(&s).map_err(|e| BridgeError(format!("bad json from bridge: {e}")))
    }

    /// KiCad's full DRC: {"violations":[{type,message,pos,layer,items}],"unconnected":N}
    pub fn drc(&self, refill_zones: bool) -> R<Value> {
        self.json(|a| unsafe { (a.drc)(self.h, refill_zones as c_int) })
    }

    /// KiCad's resolved clearance between two items (by uuid) and their actual distance.
    pub fn clearance(&self, uuid_a: &str, uuid_b: &str, layer: &str) -> R<Value> {
        let (ca, cb, cl) = (CString::new(uuid_a).unwrap(), CString::new(uuid_b).unwrap(), CString::new(layer).unwrap());
        self.json(|a| unsafe { (a.clearance)(self.h, ca.as_ptr(), cb.as_ptr(), cl.as_ptr()) })
    }

    pub fn info(&self) -> R<Value> {
        self.json(|a| unsafe { (a.info)(self.h) })
    }

    pub fn fill_zones(&self) -> R<()> {
        let a = api()?;
        if unsafe { (a.fill)(self.h) } == 0 { Ok(()) } else { Err(BridgeError("zone fill failed".into())) }
    }

    pub fn save(&self, path: &std::path::Path) -> R<()> {
        let a = api()?;
        let c = CString::new(path.to_string_lossy().as_bytes()).unwrap();
        let mut err: *mut c_char = std::ptr::null_mut();
        if unsafe { (a.save)(self.h, c.as_ptr(), &mut err) } == 0 {
            Ok(())
        } else {
            Err(BridgeError(unsafe { take(&a, err) }))
        }
    }
}

impl Drop for KicadBoard {
    fn drop(&mut self) {
        if let Ok(a) = api() {
            unsafe { (a.close)(self.h) };
        }
    }
}
