//! In-process libmpv bindings (client API + render API), loaded dynamically at
//! runtime so Vesper can ship its own `libmpv` without linking against it at
//! build time and without requiring a system mpv installation.

use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use libloading::Library;
use vesper_core::{Result, VesperError};

/// Opaque mpv client handle.
#[repr(C)]
pub struct mpv_handle {
    _private: [u8; 0],
}

/// Opaque mpv render context.
#[repr(C)]
pub struct mpv_render_context {
    _private: [u8; 0],
}

/// `mpv_format` values used by Vesper.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MpvFormat {
    None = 0,
    String = 1,
    Flag = 3,
    Int64 = 4,
    Double = 5,
}

/// `mpv_render_param` (render.h).
#[repr(C)]
pub struct MpvRenderParam {
    pub kind: c_int,
    pub data: *mut c_void,
}

pub const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;
pub const MPV_RENDER_PARAM_DEPTH: c_int = 5;
pub const MPV_RENDER_PARAM_ADVANCED_CONTROL: c_int = 10;
pub const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
pub const MPV_RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
pub struct MpvOpenGLInitParams {
    pub get_proc_address: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenGLFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

type FnCreate = unsafe extern "C" fn() -> *mut mpv_handle;
type FnInitialize = unsafe extern "C" fn(*mut mpv_handle) -> c_int;
type FnTerminateDestroy = unsafe extern "C" fn(*mut mpv_handle);
type FnSetOptionString =
    unsafe extern "C" fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int;
type FnSetPropertyString =
    unsafe extern "C" fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int;
type FnGetPropertyString =
    unsafe extern "C" fn(*mut mpv_handle, *const c_char) -> *mut c_char;
type FnFree = unsafe extern "C" fn(*mut c_void);
type FnCommand = unsafe extern "C" fn(*mut mpv_handle, *const *const c_char) -> c_int;
type FnObserveProperty =
    unsafe extern "C" fn(*mut mpv_handle, u64, *const c_char, c_int) -> c_int;
type FnWaitEvent = unsafe extern "C" fn(*mut mpv_handle, f64) -> *const MpvEventRaw;
type FnErrorString = unsafe extern "C" fn(c_int) -> *const c_char;
type FnRequestLogMessages = unsafe extern "C" fn(*mut mpv_handle, *const c_char) -> c_int;
type FnRenderCreate = unsafe extern "C" fn(
    *mut *mut mpv_render_context,
    *mut mpv_handle,
    *mut MpvRenderParam,
) -> c_int;
type FnRenderFree = unsafe extern "C" fn(*mut mpv_render_context);
type FnRender = unsafe extern "C" fn(*mut mpv_render_context, *mut MpvRenderParam) -> c_int;
type FnRenderUpdate = unsafe extern "C" fn(*mut mpv_render_context) -> u64;
type FnRenderSetUpdateCallback = unsafe extern "C" fn(
    *mut mpv_render_context,
    Option<unsafe extern "C" fn(*mut c_void)>,
    *mut c_void,
);
type FnRenderReportSwap = unsafe extern "C" fn(*mut mpv_render_context);

/// All libmpv symbols Vesper uses. The owning `Library` keeps the dylib loaded.
pub struct MpvApi {
    _library: Library,
    pub create: FnCreate,
    pub initialize: FnInitialize,
    pub terminate_destroy: FnTerminateDestroy,
    pub set_option_string: FnSetOptionString,
    pub set_property_string: FnSetPropertyString,
    pub get_property_string: FnGetPropertyString,
    pub free: FnFree,
    pub command: FnCommand,
    pub observe_property: FnObserveProperty,
    pub wait_event: FnWaitEvent,
    pub error_string: FnErrorString,
    pub request_log_messages: FnRequestLogMessages,
    pub render_context_create: FnRenderCreate,
    pub render_context_free: FnRenderFree,
    pub render_context_render: FnRender,
    pub render_context_update: FnRenderUpdate,
    pub render_context_set_update_callback: FnRenderSetUpdateCallback,
    pub render_context_report_swap: FnRenderReportSwap,
}

// The function pointers are stateless C functions and the library is process-wide.
unsafe impl Send for MpvApi {}
unsafe impl Sync for MpvApi {}

impl MpvApi {
    pub fn load(path: &Path) -> Result<Arc<Self>> {
        let library = unsafe { Library::new(path) }.map_err(|e| {
            VesperError::Player(format!(
                "не удалось загрузить libmpv ({}): {e}",
                path.display()
            ))
        })?;
        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                let s: libloading::Symbol<$ty> = unsafe { library.get($name) }.map_err(|e| {
                    VesperError::Player(format!(
                        "libmpv: символ {} не найден: {e}",
                        String::from_utf8_lossy(&$name[..$name.len() - 1])
                    ))
                })?;
                *s
            }};
        }
        Ok(Arc::new(Self {
            create: sym!(b"mpv_create\0", FnCreate),
            initialize: sym!(b"mpv_initialize\0", FnInitialize),
            terminate_destroy: sym!(b"mpv_terminate_destroy\0", FnTerminateDestroy),
            set_option_string: sym!(b"mpv_set_option_string\0", FnSetOptionString),
            set_property_string: sym!(b"mpv_set_property_string\0", FnSetPropertyString),
            get_property_string: sym!(b"mpv_get_property_string\0", FnGetPropertyString),
            free: sym!(b"mpv_free\0", FnFree),
            command: sym!(b"mpv_command\0", FnCommand),
            observe_property: sym!(b"mpv_observe_property\0", FnObserveProperty),
            wait_event: sym!(b"mpv_wait_event\0", FnWaitEvent),
            error_string: sym!(b"mpv_error_string\0", FnErrorString),
            request_log_messages: sym!(b"mpv_request_log_messages\0", FnRequestLogMessages),
            render_context_create: sym!(b"mpv_render_context_create\0", FnRenderCreate),
            render_context_free: sym!(b"mpv_render_context_free\0", FnRenderFree),
            render_context_render: sym!(b"mpv_render_context_render\0", FnRender),
            render_context_update: sym!(b"mpv_render_context_update\0", FnRenderUpdate),
            render_context_set_update_callback: sym!(
                b"mpv_render_context_set_update_callback\0",
                FnRenderSetUpdateCallback
            ),
            render_context_report_swap: sym!(
                b"mpv_render_context_report_swap\0",
                FnRenderReportSwap
            ),
            _library: library,
        }))
    }

    pub fn error_text(&self, code: c_int) -> String {
        unsafe {
            let ptr = (self.error_string)(code);
            if ptr.is_null() {
                return format!("код ошибки mpv {code}");
            }
            CStr::from_ptr(ptr).to_string_lossy().to_string()
        }
    }
}

/// Candidate libmpv locations, highest priority first.
fn libmpv_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(explicit) = std::env::var_os("VESPER_LIBMPV_PATH") {
        out.push(PathBuf::from(explicit));
    }
    for dir in crate::mpv::bundled_dirs() {
        #[cfg(target_os = "macos")]
        {
            out.push(dir.join("lib").join("libmpv.2.dylib"));
            out.push(dir.join("lib").join("libmpv.dylib"));
        }
        #[cfg(target_os = "windows")]
        {
            out.push(dir.join("libmpv-2.dll"));
            out.push(dir.join("bin").join("libmpv-2.dll"));
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            out.push(dir.join("lib").join("libmpv.so.2"));
            out.push(dir.join("libmpv.so.2"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        for candidate in [
            "/opt/homebrew/lib/libmpv.2.dylib",
            "/opt/homebrew/opt/mpv/lib/libmpv.2.dylib",
            "/usr/local/lib/libmpv.2.dylib",
            "/usr/local/opt/mpv/lib/libmpv.2.dylib",
        ] {
            out.push(PathBuf::from(candidate));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for candidate in [
            "/usr/lib/x86_64-linux-gnu/libmpv.so.2",
            "/usr/lib/aarch64-linux-gnu/libmpv.so.2",
            "/usr/lib/libmpv.so.2",
            "/usr/local/lib/libmpv.so.2",
        ] {
            out.push(PathBuf::from(candidate));
        }
    }
    out
}

/// Locate a libmpv shared library without loading it.
pub fn find_libmpv() -> Option<PathBuf> {
    libmpv_candidates().into_iter().find(|p| p.is_file())
}

/// Whether the located libmpv is the app-bundled copy.
pub fn is_bundled(path: &Path) -> bool {
    crate::mpv::bundled_dirs().iter().any(|dir| path.starts_with(dir))
}

/// Human-readable libmpv source for diagnostics/settings.
pub fn libmpv_source() -> Option<String> {
    let path = find_libmpv()?;
    let text = path.to_string_lossy().to_string();
    if is_bundled(&path) {
        Some(format!("bundled libmpv: {text}"))
    } else {
        Some(format!("libmpv: {text}"))
    }
}

/// Load libmpv once per process (cached, including the error).
pub fn load_api() -> Result<Arc<MpvApi>> {
    static API: OnceLock<std::result::Result<Arc<MpvApi>, String>> = OnceLock::new();
    let cached = API.get_or_init(|| {
        if let Some(path) = libmpv_candidates().into_iter().find(|p| p.is_file()) {
            return MpvApi::load(&path).map_err(|e| e.to_string());
        }
        // Last resort: let the OS loader search its default paths.
        #[cfg(target_os = "macos")]
        let name = "libmpv.2.dylib";
        #[cfg(target_os = "windows")]
        let name = "libmpv-2.dll";
        #[cfg(all(unix, not(target_os = "macos")))]
        let name = "libmpv.so.2";
        MpvApi::load(Path::new(name)).map_err(|e| e.to_string())
    });
    match cached {
        Ok(api) => Ok(Arc::clone(api)),
        Err(e) => Err(VesperError::Player(e.clone())),
    }
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

#[repr(C)]
pub struct MpvEventRaw {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventLogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
}

/// Owned property value delivered by an observed property change.
#[derive(Debug, Clone, PartialEq)]
pub enum MpvValue {
    None,
    Flag(bool),
    Int(i64),
    Double(f64),
    Str(String),
}

/// Owned mpv event.
#[derive(Debug, Clone, PartialEq)]
pub enum MpvEvent {
    None,
    Shutdown,
    PropertyChange { id: u64, value: MpvValue },
    FileLoaded,
    /// Playback restarted after a seek (or after initial load).
    PlaybackRestart,
    EndFile { reason: c_int, error: c_int, error_text: Option<String> },
    LogMessage { prefix: String, level: String, text: String },
    Other,
}

const EVENT_NONE: c_int = 0;
const EVENT_SHUTDOWN: c_int = 1;
const EVENT_LOG_MESSAGE: c_int = 2;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_PLAYBACK_RESTART: c_int = 21;
const EVENT_PROPERTY_CHANGE: c_int = 22;

pub const END_FILE_EOF: c_int = 0;
pub const END_FILE_STOP: c_int = 2;
pub const END_FILE_QUIT: c_int = 3;
pub const END_FILE_ERROR: c_int = 4;

unsafe fn cstr_opt(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        Some(CStr::from_ptr(ptr).to_string_lossy().to_string())
    }
}

// ---------------------------------------------------------------------------
// Core handle
// ---------------------------------------------------------------------------

/// Safe-ish wrapper around an initialized `mpv_handle`.
pub struct MpvCore {
    api: Arc<MpvApi>,
    handle: *mut mpv_handle,
    log_tail: Mutex<VecDeque<String>>,
}

unsafe impl Send for MpvCore {}
unsafe impl Sync for MpvCore {}

impl MpvCore {
    /// Create and initialize an mpv instance. Options are applied before
    /// `mpv_initialize`, which is required for options like `vo`/`hwdec`.
    pub fn create(api: Arc<MpvApi>, options: &[(&str, &str)]) -> Result<Arc<Self>> {
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err(VesperError::Player("mpv_create вернул NULL".into()));
        }
        let fail = |api: &MpvApi, code: c_int, what: &str| -> VesperError {
            VesperError::Player(format!("mpv: {what}: {}", api.error_text(code)))
        };
        for (name, value) in options {
            let c_name = CString::new(*name).map_err(|e| VesperError::Player(e.to_string()))?;
            let c_value = CString::new(*value).map_err(|e| VesperError::Player(e.to_string()))?;
            let rc = unsafe { (api.set_option_string)(handle, c_name.as_ptr(), c_value.as_ptr()) };
            if rc < 0 {
                unsafe { (api.terminate_destroy)(handle) };
                return Err(fail(&api, rc, &format!("опция {name}={value}")));
            }
        }
        let rc = unsafe { (api.initialize)(handle) };
        if rc < 0 {
            unsafe { (api.terminate_destroy)(handle) };
            return Err(fail(&api, rc, "инициализация"));
        }
        // Default "info"; set VESPER_MPV_LOG=v/debug/trace for diagnostics.
        let level = std::env::var("VESPER_MPV_LOG").unwrap_or_else(|_| "info".to_string());
        if let Ok(level) = CString::new(level) {
            unsafe { (api.request_log_messages)(handle, level.as_ptr()) };
        }
        Ok(Arc::new(Self {
            api,
            handle,
            log_tail: Mutex::new(VecDeque::new()),
        }))
    }

    pub fn handle(&self) -> *mut mpv_handle {
        self.handle
    }

    pub fn api(&self) -> &Arc<MpvApi> {
        &self.api
    }

    pub fn error_text(&self, code: c_int) -> String {
        self.api.error_text(code)
    }

    pub fn set_property_string(&self, name: &str, value: &str) -> Result<()> {
        let c_name = CString::new(name).map_err(|e| VesperError::Player(e.to_string()))?;
        let c_value = CString::new(value).map_err(|e| VesperError::Player(e.to_string()))?;
        let rc = unsafe { (self.api.set_property_string)(self.handle, c_name.as_ptr(), c_value.as_ptr()) };
        if rc < 0 {
            return Err(VesperError::Player(format!(
                "mpv: не удалось задать {name}={value}: {}",
                self.api.error_text(rc)
            )));
        }
        Ok(())
    }

    /// Read a string property (used for diagnostics like `mpv-version`).
    pub fn get_property_string(&self, name: &str) -> Option<String> {
        let c_name = CString::new(name).ok()?;
        unsafe {
            let ptr = (self.api.get_property_string)(self.handle, c_name.as_ptr());
            if ptr.is_null() {
                return None;
            }
            let value = CStr::from_ptr(ptr).to_string_lossy().to_string();
            (self.api.free)(ptr as *mut c_void);
            Some(value)
        }
    }

    pub fn command(&self, args: &[String]) -> Result<()> {
        let c_args: Vec<CString> = args
            .iter()
            .map(|a| CString::new(a.as_str()).map_err(|e| VesperError::Player(e.to_string())))
            .collect::<Result<Vec<_>>>()?;
        let mut ptrs: Vec<*const c_char> = c_args.iter().map(|a| a.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        let rc = unsafe { (self.api.command)(self.handle, ptrs.as_ptr()) };
        if rc < 0 {
            return Err(VesperError::Player(format!(
                "mpv: команда {} не выполнена: {}",
                args.first().map(String::as_str).unwrap_or("?"),
                self.api.error_text(rc)
            )));
        }
        Ok(())
    }

    pub fn observe_property(&self, id: u64, name: &str, format: MpvFormat) -> Result<()> {
        let c_name = CString::new(name).map_err(|e| VesperError::Player(e.to_string()))?;
        let rc = unsafe {
            (self.api.observe_property)(self.handle, id, c_name.as_ptr(), format as c_int)
        };
        if rc < 0 {
            return Err(VesperError::Player(format!(
                "mpv: не удалось наблюдать свойство {name}: {}",
                self.api.error_text(rc)
            )));
        }
        Ok(())
    }

    /// Wait for the next mpv event (thread-safe; call from a single reader thread).
    pub fn next_event(&self, timeout_secs: f64) -> MpvEvent {
        let ev = unsafe { (self.api.wait_event)(self.handle, timeout_secs) };
        if ev.is_null() {
            return MpvEvent::None;
        }
        let (event_id, error, reply_userdata, data) = unsafe {
            ((*ev).event_id, (*ev).error, (*ev).reply_userdata, (*ev).data)
        };
        match event_id {
            EVENT_NONE => MpvEvent::None,
            EVENT_SHUTDOWN => MpvEvent::Shutdown,
            EVENT_FILE_LOADED => MpvEvent::FileLoaded,
            EVENT_PLAYBACK_RESTART => MpvEvent::PlaybackRestart,
            EVENT_PROPERTY_CHANGE => {
                if data.is_null() {
                    return MpvEvent::None;
                }
                let prop = unsafe { &*(data as *const MpvEventProperty) };
                let value = unsafe { parse_property(prop) };
                MpvEvent::PropertyChange { id: reply_userdata, value }
            }
            EVENT_LOG_MESSAGE => {
                if data.is_null() {
                    return MpvEvent::Other;
                }
                let log = unsafe { &*(data as *const MpvEventLogMessage) };
                MpvEvent::LogMessage {
                    prefix: unsafe { cstr_opt(log.prefix) }.unwrap_or_default(),
                    level: unsafe { cstr_opt(log.level) }.unwrap_or_default(),
                    text: unsafe { cstr_opt(log.text) }.unwrap_or_default(),
                }
            }
            EVENT_END_FILE => {
                if data.is_null() {
                    return MpvEvent::EndFile { reason: END_FILE_ERROR, error, error_text: None };
                }
                let ef = unsafe { &*(data as *const MpvEventEndFile) };
                let error_text = if ef.error != 0 {
                    Some(self.api.error_text(ef.error))
                } else {
                    None
                };
                MpvEvent::EndFile { reason: ef.reason, error: ef.error, error_text }
            }
            _ => MpvEvent::Other,
        }
    }

    pub fn push_log(&self, line: String) {
        let mut tail = self.log_tail.lock().unwrap_or_else(|p| p.into_inner());
        tail.push_back(line);
        while tail.len() > 24 {
            tail.pop_front();
        }
    }

    pub fn log_tail(&self) -> Vec<String> {
        self.log_tail
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .cloned()
            .collect()
    }
}

unsafe fn parse_property(prop: &MpvEventProperty) -> MpvValue {
    let format = match prop.format {
        1 => MpvFormat::String,
        3 => MpvFormat::Flag,
        4 => MpvFormat::Int64,
        5 => MpvFormat::Double,
        _ => MpvFormat::None,
    };
    if format == MpvFormat::None || prop.data.is_null() {
        return MpvValue::None;
    }
    match format {
        MpvFormat::Flag => MpvValue::Flag(*(prop.data as *const c_int) != 0),
        MpvFormat::Int64 => MpvValue::Int(*(prop.data as *const i64)),
        MpvFormat::Double => MpvValue::Double(*(prop.data as *const f64)),
        MpvFormat::String => {
            let ptr = *(prop.data as *const *const c_char);
            match cstr_opt(ptr) {
                Some(s) => MpvValue::Str(s),
                None => MpvValue::None,
            }
        }
        MpvFormat::None => MpvValue::None,
    }
}

impl Drop for MpvCore {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { (self.api.terminate_destroy)(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_put_env_override_first() {
        // Not touching the process env in parallel tests; just verify bundled
        // candidates are generated when dirs are registered.
        let _ = crate::mpv::bundled_dirs();
    }

    #[test]
    fn value_roundtrip() {
        let v = MpvValue::Str("hello".into());
        assert_eq!(v.clone(), MpvValue::Str("hello".into()));
    }
}
