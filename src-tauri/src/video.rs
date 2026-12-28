//! Embedded video output for the in-process libmpv engine.
//!
//! macOS: an OpenGL layer (`CAOpenGLLayer`) is placed below the transparent
//! WKWebView, and libmpv's render API draws frames into it. The Vue player
//! overlay supplies the HTML/CSS controls on top of the native picture.
//!
//! Other platforms currently fall back to the external `mpv` process engine.

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use std::sync::Arc;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use vesper_core::Result as VResult;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
use vesper_playback::libmpv::MpvCore;

#[cfg(target_os = "macos")]
mod macos {
    use std::os::raw::{c_char, c_int, c_void};
    use std::sync::{Arc, Condvar, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    use tauri::Manager;
    use vesper_core::{Result as VResult, VesperError};
    use vesper_playback::libmpv::{
        self, mpv_render_context, MpvApi, MpvCore, MpvOpenGLFbo, MpvOpenGLInitParams,
        MpvRenderParam, MPV_RENDER_PARAM_ADVANCED_CONTROL, MPV_RENDER_PARAM_API_TYPE,
        MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME, MPV_RENDER_PARAM_DEPTH,
        MPV_RENDER_PARAM_FLIP_Y, MPV_RENDER_PARAM_OPENGL_FBO,
        MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, MPV_RENDER_UPDATE_FRAME,
    };

    extern "C" {
        fn vesper_video_attach(ns_window: *mut c_void, wk_webview: *mut c_void) -> *mut c_void;
        fn vesper_video_layer(view: *mut c_void) -> *mut c_void;
        fn vesper_video_cgl_context(view: *mut c_void) -> *mut c_void;
        fn vesper_video_request_frame(layer: *mut c_void);
        fn vesper_video_set_blur(layer: *mut c_void, strength: f32, duration: f64);
        fn vesper_video_detach(view: *mut c_void);
    }

    #[link(name = "OpenGL", kind = "framework")]
    extern "C" {
        fn CGLGetCurrentContext() -> *mut c_void;
        fn CGLSetCurrentContext(ctx: *mut c_void) -> c_int;
        fn CGLLockContext(ctx: *mut c_void) -> c_int;
        fn CGLUnlockContext(ctx: *mut c_void) -> c_int;
    }

    /// Options for the embedded mpv core. Same performance tuning as the
    /// process-based engine, but rendering through libmpv's render API.
    const CORE_OPTIONS: &[(&str, &str)] = &[
        ("config", "no"),
        ("load-scripts", "no"),
        ("idle", "yes"),
        ("terminal", "no"),
        ("input-default-bindings", "no"),
        ("input-vo-keyboard", "no"),
        ("osc", "no"),
        ("osd-level", "0"),
        ("vo", "libmpv"),
        ("hwdec", "videotoolbox-copy"),
        ("cache", "yes"),
        ("cache-secs", "30"),
        ("demuxer-readahead-secs", "30"),
        ("demuxer-max-bytes", "402653184"),      // 384 MiB
        ("demuxer-max-back-bytes", "134217728"), // 128 MiB
        // The render callback runs on Core Animation's display-link render
        // thread right before a display update; present frames immediately
        // instead of blocking that thread until mpv's target time. The
        // CAOpenGLLayer draw is already scheduled at the next refresh.
        ("video-timing-offset", "0"),
        ("network-timeout", "30"),
        ("keep-open", "no"),
        ("force-window", "no"),
    ];

    /// OpenGL context (created by VesperVideoLayer) is current on the calling
    /// thread while `f` runs.
    fn with_cgl<R>(ctx: *mut c_void, f: impl FnOnce() -> VResult<R>) -> VResult<R> {
        if ctx.is_null() {
            return Err(VesperError::Player("OpenGL-контекст недоступен".into()));
        }
        unsafe {
            let prev = CGLGetCurrentContext();
            CGLLockContext(ctx);
            if CGLSetCurrentContext(ctx) != 0 {
                CGLUnlockContext(ctx);
                return Err(VesperError::Player(
                    "не удалось активировать OpenGL-контекст".into(),
                ));
            }
            let result = f();
            CGLSetCurrentContext(prev);
            CGLUnlockContext(ctx);
            result
        }
    }

    unsafe extern "C" fn gl_get_proc(_ctx: *mut c_void, name: *const c_char) -> *mut c_void {
        if name.is_null() {
            return std::ptr::null_mut();
        }
        static GL_LIB: OnceLock<usize> = OnceLock::new();
        let handle = *GL_LIB.get_or_init(|| unsafe {
            let path = b"/System/Library/Frameworks/OpenGL.framework/Versions/A/OpenGL\0";
            libc::dlopen(path.as_ptr() as *const c_char, libc::RTLD_LAZY | libc::RTLD_GLOBAL)
                as usize
        });
        if handle != 0 {
            let p = unsafe { libc::dlsym(handle as *mut c_void, name) };
            if !p.is_null() {
                return p;
            }
        }
        const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
        unsafe { libc::dlsym(RTLD_DEFAULT, name) }
    }

    struct GlobalRender {
        api: Arc<MpvApi>,
        ctx: *mut mpv_render_context,
    }
    // The render context is used under this mutex from Core Animation callbacks.
    unsafe impl Send for GlobalRender {}

    static GLOBAL_RENDER: Mutex<Option<GlobalRender>> = Mutex::new(None);

    use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
    static FRAMES_PRESENTED: AtomicU64 = AtomicU64::new(0);
    static CB_CALLS: AtomicU64 = AtomicU64::new(0);
    static CAN_DRAW_CALLS: AtomicU64 = AtomicU64::new(0);
    static CAN_DRAW_YES: AtomicU64 = AtomicU64::new(0);
    static DRAW_CALLS: AtomicU64 = AtomicU64::new(0);
    static DRAW_ERRORS: AtomicU64 = AtomicU64::new(0);
    static LAST_RENDER_RC: AtomicI64 = AtomicI64::new(0);

    pub fn frames_presented() -> u64 {
        FRAMES_PRESENTED.load(Ordering::Relaxed)
    }

    pub fn diagnostics() -> Option<String> {
        Some(format!(
            "render: frames={} callbacks={} can_draw_calls={} can_draw_yes={} draw_calls={} draw_errors={} last_rc={} attached={} render_ctx={}",
            FRAMES_PRESENTED.load(Ordering::Relaxed),
            CB_CALLS.load(Ordering::Relaxed),
            CAN_DRAW_CALLS.load(Ordering::Relaxed),
            CAN_DRAW_YES.load(Ordering::Relaxed),
            DRAW_CALLS.load(Ordering::Relaxed),
            DRAW_ERRORS.load(Ordering::Relaxed),
            LAST_RENDER_RC.load(Ordering::Relaxed),
            GLOBAL_RENDER.lock().map(|g| g.is_some()).unwrap_or(false),
            GLOBAL_RENDER.lock().map(|g| g.is_some()).unwrap_or(false),
        ))
    }

    /// Called by Core Animation before `drawInCGLContext` with the layer's GL
    /// context already current. Returns non-zero when mpv has a frame to draw.
    #[no_mangle]
    pub extern "C" fn vesper_video_can_draw() -> c_int {
        CAN_DRAW_CALLS.fetch_add(1, Ordering::Relaxed);
        let guard = GLOBAL_RENDER.lock().unwrap_or_else(|p| p.into_inner());
        let Some(render) = guard.as_ref() else {
            return 0;
        };
        let flags = unsafe { (render.api.render_context_update)(render.ctx) };
        if flags & MPV_RENDER_UPDATE_FRAME != 0 {
            CAN_DRAW_YES.fetch_add(1, Ordering::Relaxed);
            1
        } else {
            0
        }
    }

    /// Renders the current mpv frame into the FBO provided by CAOpenGLLayer.
    #[no_mangle]
    pub extern "C" fn vesper_video_draw(fbo: c_int, width: c_int, height: c_int) -> c_int {
        DRAW_CALLS.fetch_add(1, Ordering::Relaxed);
        let guard = GLOBAL_RENDER.lock().unwrap_or_else(|p| p.into_inner());
        let Some(render) = guard.as_ref() else {
            LAST_RENDER_RC.store(-1, Ordering::Relaxed);
            return -1;
        };
        if width <= 0 || height <= 0 {
            return -1;
        }
        let mut fbo_params = MpvOpenGLFbo {
            fbo,
            w: width,
            h: height,
            internal_format: 0,
        };
        let flip: c_int = 1;
        let depth: c_int = 8;
        let block_for_target_time: c_int = 0;
        let mut params = [
            MpvRenderParam {
                kind: MPV_RENDER_PARAM_OPENGL_FBO,
                data: &mut fbo_params as *mut MpvOpenGLFbo as *mut c_void,
            },
            MpvRenderParam {
                kind: MPV_RENDER_PARAM_FLIP_Y,
                data: &flip as *const c_int as *mut c_void,
            },
            MpvRenderParam {
                kind: MPV_RENDER_PARAM_DEPTH,
                data: &depth as *const c_int as *mut c_void,
            },
            MpvRenderParam {
                kind: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                data: &block_for_target_time as *const c_int as *mut c_void,
            },
            MpvRenderParam {
                kind: 0,
                data: std::ptr::null_mut(),
            },
        ];
        let rc = unsafe { (render.api.render_context_render)(render.ctx, params.as_mut_ptr()) };
        LAST_RENDER_RC.store(rc as i64, Ordering::Relaxed);
        if rc < 0 {
            DRAW_ERRORS.fetch_add(1, Ordering::Relaxed);
            return rc;
        }
        FRAMES_PRESENTED.fetch_add(1, Ordering::Relaxed);
        unsafe { (render.api.render_context_report_swap)(render.ctx) };
        0
    }

    unsafe extern "C" fn render_update_callback(cb_ctx: *mut c_void) {
        CB_CALLS.fetch_add(1, Ordering::Relaxed);
        if !cb_ctx.is_null() {
            unsafe { vesper_video_request_frame(cb_ctx) };
        }
    }

    #[derive(Clone, Copy)]
    struct Attached {
        view: usize,
        layer: usize,
        cgl: usize,
    }

    struct RenderSlot {
        api: Arc<MpvApi>,
        ctx: *mut mpv_render_context,
        core: Arc<MpvCore>,
        #[allow(dead_code)]
        view: usize,
    }
    unsafe impl Send for RenderSlot {}

    /// Owns the native video surface and the libmpv render context bound to it.
    pub struct VideoController {
        attached: Mutex<Option<Attached>>,
        ready: Condvar,
        render: Mutex<Option<RenderSlot>>,
    }

    impl VideoController {
        /// Schedules attaching the native layer to the main window. The actual
        /// attach happens on the main thread shortly after app setup; playback
        /// waits for it in `create_core`.
        pub fn attach(app: &tauri::AppHandle) -> Option<Arc<Self>> {
            let window = app.get_webview_window("main")?;
            let ns_window = match window.ns_window() {
                Ok(ptr) => ptr as usize,
                Err(e) => {
                    tracing::warn!("video: ns_window unavailable: {e}");
                    return None;
                }
            };
            let controller = Arc::new(Self {
                attached: Mutex::new(None),
                ready: Condvar::new(),
                render: Mutex::new(None),
            });
            let weak = Arc::downgrade(&controller);
            let result = window.with_webview(move |wv| {
                let wk = wv.inner() as usize;
                let view = unsafe {
                    vesper_video_attach(ns_window as *mut c_void, wk as *mut c_void)
                };
                if view.is_null() {
                    tracing::warn!("video: failed to attach native video view");
                    return;
                }
                let layer = unsafe { vesper_video_layer(view) } as usize;
                let cgl = unsafe { vesper_video_cgl_context(view) } as usize;
                if layer == 0 || cgl == 0 {
                    unsafe { vesper_video_detach(view) };
                    tracing::warn!("video: native layer or OpenGL context unavailable");
                    return;
                }
                if let Some(controller) = weak.upgrade() {
                    let mut guard = controller
                        .attached
                        .lock()
                        .unwrap_or_else(|p| p.into_inner());
                    *guard = Some(Attached {
                        view: view as usize,
                        layer,
                        cgl,
                    });
                    controller.ready.notify_all();
                    tracing::info!("video: native libmpv layer attached");
                } else {
                    unsafe { vesper_video_detach(view) };
                }
            });
            if let Err(e) = result {
                tracing::warn!("video: with_webview failed: {e}");
                return None;
            }
            Some(controller)
        }

        fn wait_attached(&self, timeout: Duration) -> VResult<Attached> {
            let deadline = Instant::now() + timeout;
            let mut guard = self.attached.lock().unwrap_or_else(|p| p.into_inner());
            loop {
                if let Some(attached) = *guard {
                    return Ok(attached);
                }
                let now = Instant::now();
                if now >= deadline {
                    return Err(VesperError::Player("видео-слой Vesper ещё не готов".into()));
                }
                let (next, _) = self
                    .ready
                    .wait_timeout(guard, deadline - now)
                    .unwrap_or_else(|p| p.into_inner());
                guard = next;
            }
        }

        /// Creates the libmpv core together with its render context. Must be
        /// called before the first file is loaded (mpv creates its VO on load).
        pub fn create_core(&self) -> VResult<Arc<MpvCore>> {
            let attached = self.wait_attached(Duration::from_secs(8))?;
            let mut render_guard = self.render.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(slot) = render_guard.as_ref() {
                return Ok(Arc::clone(&slot.core));
            }

            let api = libmpv::load_api()?;
            let core = MpvCore::create(Arc::clone(&api), CORE_OPTIONS)?;

            let mut render: *mut mpv_render_context = std::ptr::null_mut();
            let init = MpvOpenGLInitParams {
                get_proc_address: Some(gl_get_proc),
                get_proc_address_ctx: std::ptr::null_mut(),
            };
            let mut advanced: c_int = 1;
            let api_type: &'static [u8] = b"opengl\0";
            with_cgl(attached.cgl as *mut c_void, || {
                let mut params = [
                    MpvRenderParam {
                        kind: MPV_RENDER_PARAM_API_TYPE,
                        data: api_type.as_ptr() as *mut c_void,
                    },
                    MpvRenderParam {
                        kind: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                        data: &init as *const MpvOpenGLInitParams as *mut c_void,
                    },
                    MpvRenderParam {
                        kind: MPV_RENDER_PARAM_ADVANCED_CONTROL,
                        data: &mut advanced as *mut c_int as *mut c_void,
                    },
                    MpvRenderParam {
                        kind: 0,
                        data: std::ptr::null_mut(),
                    },
                ];
                let code = unsafe {
                    (api.render_context_create)(&mut render, core.handle(), params.as_mut_ptr())
                };
                if code < 0 {
                    return Err(VesperError::Player(format!(
                        "mpv_render_context_create: {}",
                        api.error_text(code)
                    )));
                }
                Ok(())
            })?;
            if render.is_null() {
                return Err(VesperError::Player(
                    "mpv_render_context_create вернул NULL".into(),
                ));
            }

            unsafe {
                (api.render_context_set_update_callback)(
                    render,
                    Some(render_update_callback),
                    attached.layer as *mut c_void,
                );
            }
            *GLOBAL_RENDER.lock().unwrap_or_else(|p| p.into_inner()) = Some(GlobalRender {
                api: Arc::clone(&api),
                ctx: render,
            });
            *render_guard = Some(RenderSlot {
                api,
                ctx: render,
                core: Arc::clone(&core),
                view: attached.view,
            });
            tracing::info!("video: libmpv render context created");
            Ok(core)
        }
    }

    impl VideoController {
        /// No-op on macOS: the layer is always attached below the WebView.
        pub fn set_visible(&self, _visible: bool) {}

        /// Blur strength (0..1) with an optional animated transition; executed
        /// inside the native OpenGL layer during the pre-playback reveal.
        pub fn set_blur(&self, strength: f32, duration_ms: u64) {
            let layer = self
                .attached
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .map(|attached| attached.layer as *mut c_void);
            if let Some(layer) = layer {
                unsafe {
                    vesper_video_set_blur(
                        layer,
                        strength.clamp(0.0, 1.0),
                        duration_ms as f64 / 1000.0,
                    );
                }
            }
        }
    }

    impl Drop for VideoController {
        fn drop(&mut self) {
            let slot = self.render.lock().unwrap_or_else(|p| p.into_inner()).take();
            let attached = self.attached.lock().unwrap_or_else(|p| p.into_inner()).take();
            if let Some(slot) = slot {
                unsafe {
                    (slot.api.render_context_set_update_callback)(
                        slot.ctx,
                        None,
                        std::ptr::null_mut(),
                    );
                }
                *GLOBAL_RENDER.lock().unwrap_or_else(|p| p.into_inner()) = None;
                match attached {
                    Some(attached) => {
                        let _ = with_cgl(attached.cgl as *mut c_void, || {
                            unsafe { (slot.api.render_context_free)(slot.ctx) };
                            Ok(())
                        });
                    }
                    None => unsafe { (slot.api.render_context_free)(slot.ctx) },
                }
                drop(slot);
            }
            if let Some(attached) = attached {
                unsafe { vesper_video_detach(attached.view as *mut c_void) };
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::sync::{Arc, Mutex};

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use tauri::Manager;
    use vesper_core::Result as VResult;
    use vesper_playback::libmpv::{self, MpvCore};

    pub fn frames_presented() -> u64 {
        0
    }

    pub fn diagnostics() -> Option<String> {
        Some("embedded libmpv child window (Windows wid, native D3D11 VO)".into())
    }

    /// Embeds libmpv directly into the Tauri main window: mpv creates its
    /// own child video window (`wid`) and drives its native D3D11 renderer
    /// (zero-copy d3d11va) in-process. With the transparent Tauri window and
    /// transparent WebView2 page this gives the same single-window layout as
    /// the macOS embedded libmpv layer, while mpv owns presentation/pacing
    /// and window sizing.
    pub struct VideoController {
        hwnd: isize,
        core: Mutex<Option<Arc<MpvCore>>>,
    }

    impl VideoController {
        pub fn attach(app: &tauri::AppHandle) -> Option<Arc<Self>> {
            if libmpv::find_libmpv().is_none() {
                tracing::info!("video: libmpv не найден, остаётся внешний mpv");
                return None;
            }
            let window = app.get_webview_window("main")?;
            let handle = match window.window_handle() {
                Ok(handle) => handle,
                Err(e) => {
                    tracing::warn!("video: window handle unavailable: {e}");
                    return None;
                }
            };
            let hwnd = match handle.as_raw() {
                RawWindowHandle::Win32(handle) => handle.hwnd.get() as isize,
                _ => {
                    tracing::warn!("video: non-Win32 window handle");
                    return None;
                }
            };
            if hwnd == 0 {
                tracing::warn!("video: main window HWND is null");
                return None;
            }
            tracing::info!("video: libmpv wid target hwnd=0x{hwnd:x}");
            Some(Arc::new(Self {
                hwnd,
                core: Mutex::new(None),
            }))
        }

        /// Creates (once) the embedded libmpv core bound to the Tauri window.
        pub fn create_core(&self) -> VResult<Arc<MpvCore>> {
            let mut guard = self.core.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(core) = guard.as_ref() {
                return Ok(Arc::clone(core));
            }
            let api = libmpv::load_api()?;
            let wid = self.hwnd.to_string();
            let options: &[(&str, &str)] = &[
                ("config", "no"),
                ("load-scripts", "no"),
                ("idle", "yes"),
                ("terminal", "no"),
                ("input-default-bindings", "no"),
                ("input-vo-keyboard", "no"),
                ("osc", "no"),
                ("osd-level", "0"),
                ("vo", "gpu-next"),
                ("hwdec", "auto-safe"),
                // Keep the audio device open while paused (silent output), so
                // the short pause between `ready` and `go` does not tear down
                // WASAPI and slow down the hand-off resume.
                ("audio-stream-silence", "yes"),
                ("wid", wid.as_str()),
                ("cache", "yes"),
                ("cache-secs", "30"),
                ("demuxer-readahead-secs", "30"),
                ("demuxer-max-bytes", "402653184"),      // 384 MiB
                ("demuxer-max-back-bytes", "134217728"), // 128 MiB
                ("network-timeout", "30"),
                ("keep-open", "no"),
                ("force-window", "no"),
            ];
            let core = MpvCore::create(api, options)?;
            tracing::info!("video: embedded libmpv core created with wid");
            *guard = Some(Arc::clone(&core));
            Ok(core)
        }

        /// The mpv-owned child window is managed by mpv itself. Kept for
        /// parity with the macOS controller so commands are cross-platform.
        pub fn set_visible(&self, _visible: bool) {}

        pub fn set_blur(&self, _strength: f32, _duration_ms: u64) {}
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub struct VideoController;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl VideoController {
    pub fn attach(_app: &tauri::AppHandle) -> Option<Arc<Self>> {
        None
    }

    pub fn create_core(&self) -> VResult<Arc<MpvCore>> {
        Err(vesper_core::VesperError::Player(
            "встроенный libmpv пока поддерживается только на macOS и Windows; используется внешний mpv".into(),
        ))
    }

    pub fn set_visible(&self, _visible: bool) {}

    pub fn set_blur(&self, _strength: f32, _duration_ms: u64) {}
}
#[cfg(target_os = "macos")]
pub use macos::VideoController;
#[cfg(target_os = "windows")]
pub use windows::VideoController;

/// Count of frames presented by the native video layer (0 where unavailable).
pub fn frames_presented() -> u64 {
    #[cfg(target_os = "macos")]
    {
        macos::frames_presented()
    }
    #[cfg(target_os = "windows")]
    {
        windows::frames_presented()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        0
    }
}

/// Render-loop diagnostics (embedded video platforms only; None elsewhere).
pub fn diagnostics() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        macos::diagnostics()
    }
    #[cfg(target_os = "windows")]
    {
        windows::diagnostics()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}
