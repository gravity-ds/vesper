// Native macOS video surface for Vesper's embedded libmpv renderer.
//
// A CAOpenGLLayer-backed NSView is inserted into the window's content view
// BELOW the WKWebView. The WKWebView background is made transparent, so the
// Vue player overlay can draw HTML/CSS controls on top of the native video
// layer inside the same window.
//
// The actual mpv rendering is done from Rust (vesper_video_can_draw /
// vesper_video_draw), using the OpenGL context owned by VesperVideoLayer.

#import <Cocoa/Cocoa.h>
#import <QuartzCore/QuartzCore.h>
#import <OpenGL/OpenGL.h>
#import <OpenGL/gl3.h>
#import <WebKit/WebKit.h>
#include <math.h>
#include <stdatomic.h>
#include <time.h>
#include <dispatch/dispatch.h>

// Implemented in Rust (src-tauri/src/video.rs).
extern int vesper_video_can_draw(void);
extern int vesper_video_draw(int fbo, int width, int height);

@interface VesperVideoLayer : CAOpenGLLayer {
@public
    CGLPixelFormatObj _pixelFormat;
    CGLContextObj _context;
    atomic_bool _forceDraw;
    atomic_bool _frameRequested;
}
- (CGLContextObj)cglContext;
- (void)requestFrame;
@end

static CGLPixelFormatObj vesper_create_pixel_format(void) {
    CGLPixelFormatObj pf = NULL;
    GLint npix = 0;

    CGLPixelFormatAttribute core32[] = {
        kCGLPFAOpenGLProfile, (CGLPixelFormatAttribute)kCGLOGLPVersion_3_2_Core,
        kCGLPFAAccelerated, kCGLPFADoubleBuffer,
        (CGLPixelFormatAttribute)0
    };
    if (CGLChoosePixelFormat(core32, &pf, &npix) == kCGLNoError && pf != NULL) {
        return pf;
    }

    CGLPixelFormatAttribute legacy[] = {
        kCGLPFAAccelerated, kCGLPFADoubleBuffer,
        (CGLPixelFormatAttribute)0
    };
    if (CGLChoosePixelFormat(legacy, &pf, &npix) == kCGLNoError && pf != NULL) {
        return pf;
    }

    CGLPixelFormatAttribute software[] = {
        kCGLPFARendererID, (CGLPixelFormatAttribute)kCGLRendererGenericFloatID,
        kCGLPFADoubleBuffer,
        (CGLPixelFormatAttribute)0
    };
    if (CGLChoosePixelFormat(software, &pf, &npix) == kCGLNoError && pf != NULL) {
        return pf;
    }
    return NULL;
}

// ---------------------------------------------------------------------------
// Optional Gaussian blur pass for the pre-playback reveal.
// The native video frame is rendered into an offscreen FBO and sampled by a
// separable blur shader into the CA layer's FBO. When blur strength is 0 the
// old direct path is used untouched.
// ---------------------------------------------------------------------------

static _Atomic float g_blur_current = 0.0f;
static _Atomic float g_blur_from = 0.0f;
static _Atomic float g_blur_to = 0.0f;
static _Atomic long long g_blur_start_ns = 0;
static _Atomic long long g_blur_duration_ns = 0;
static atomic_bool g_blur_animating = false;

static long long vesper_mono_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (long long)ts.tv_sec * 1000000000LL + (long long)ts.tv_nsec;
}

typedef struct {
    bool attempted;
    bool ready;
    int width;
    int height;
    GLuint src_fbo;
    GLuint src_tex;
    GLuint tmp_fbo;
    GLuint tmp_tex;
    GLuint prog;
    GLuint vao;
    GLuint vbo;
    GLint loc_tex;
    GLint loc_step;
    GLint loc_radius;
} VesperBlurPipe;

static VesperBlurPipe g_blur_pipe = {0};

static GLuint vesper_compile_shader(GLenum type, const char *source) {
    GLuint shader = glCreateShader(type);
    glShaderSource(shader, 1, &source, NULL);
    glCompileShader(shader);
    GLint ok = 0;
    glGetShaderiv(shader, GL_COMPILE_STATUS, &ok);
    if (!ok) {
        char log[512];
        glGetShaderInfoLog(shader, sizeof(log), NULL, log);
        NSLog(@"Vesper blur shader error: %s", log);
        glDeleteShader(shader);
        return 0;
    }
    return shader;
}

static bool vesper_blur_init(void) {
    if (g_blur_pipe.attempted) return g_blur_pipe.ready;
    g_blur_pipe.attempted = true;
    const char *vs =
        "#version 150\n"
        "in vec2 a_pos;\n"
        "out vec2 v_uv;\n"
        "void main() {\n"
        "  v_uv = a_pos * 0.5 + 0.5;\n"
        "  gl_Position = vec4(a_pos, 0.0, 1.0);\n"
        "}\n";
    const char *fs =
        "#version 150\n"
        "uniform sampler2D u_tex;\n"
        "uniform vec2 u_step;\n"
        "uniform float u_radius;\n"
        "in vec2 v_uv;\n"
        "out vec4 frag_color;\n"
        "void main() {\n"
        "  if (u_radius < 0.5) { frag_color = texture(u_tex, v_uv); return; }\n"
        "  float sigma = max(u_radius * 0.42, 0.5);\n"
        "  vec4 sum = texture(u_tex, v_uv);\n"
        "  float wsum = 1.0;\n"
        "  for (int i = 1; i <= 7; i++) {\n"
        "    float t = float(i) / 7.0;\n"
        "    float x = t * u_radius;\n"
        "    float w = exp(-(x * x) / (2.0 * sigma * sigma));\n"
        "    vec2 off = u_step * x;\n"
        "    sum += (texture(u_tex, v_uv + off) + texture(u_tex, v_uv - off)) * w;\n"
        "    wsum += 2.0 * w;\n"
        "  }\n"
        "  frag_color = sum / wsum;\n"
        "}\n";
    GLuint v = vesper_compile_shader(GL_VERTEX_SHADER, vs);
    if (!v) return false;
    GLuint f = vesper_compile_shader(GL_FRAGMENT_SHADER, fs);
    if (!f) {
        glDeleteShader(v);
        return false;
    }
    GLuint prog = glCreateProgram();
    glAttachShader(prog, v);
    glAttachShader(prog, f);
    glBindAttribLocation(prog, 0, "a_pos");
    glLinkProgram(prog);
    glDeleteShader(v);
    glDeleteShader(f);
    GLint linked = 0;
    glGetProgramiv(prog, GL_LINK_STATUS, &linked);
    if (!linked) {
        char log[512];
        glGetProgramInfoLog(prog, sizeof(log), NULL, log);
        NSLog(@"Vesper blur program error: %s", log);
        glDeleteProgram(prog);
        return false;
    }
    g_blur_pipe.prog = prog;
    g_blur_pipe.loc_tex = glGetUniformLocation(prog, "u_tex");
    g_blur_pipe.loc_step = glGetUniformLocation(prog, "u_step");
    g_blur_pipe.loc_radius = glGetUniformLocation(prog, "u_radius");

    static const GLfloat verts[] = {
        -1.0f, -1.0f,
         1.0f, -1.0f,
        -1.0f,  1.0f,
         1.0f,  1.0f,
    };
    glGenVertexArrays(1, &g_blur_pipe.vao);
    glBindVertexArray(g_blur_pipe.vao);
    glGenBuffers(1, &g_blur_pipe.vbo);
    glBindBuffer(GL_ARRAY_BUFFER, g_blur_pipe.vbo);
    glBufferData(GL_ARRAY_BUFFER, sizeof(verts), verts, GL_STATIC_DRAW);
    glEnableVertexAttribArray(0);
    glVertexAttribPointer(0, 2, GL_FLOAT, GL_FALSE, 0, (const void *)0);
    glBindVertexArray(0);
    glBindBuffer(GL_ARRAY_BUFFER, 0);
    g_blur_pipe.ready = true;
    return true;
}

static void vesper_blur_release_targets(void) {
    if (g_blur_pipe.src_tex) glDeleteTextures(1, &g_blur_pipe.src_tex);
    if (g_blur_pipe.tmp_tex) glDeleteTextures(1, &g_blur_pipe.tmp_tex);
    if (g_blur_pipe.src_fbo) glDeleteFramebuffers(1, &g_blur_pipe.src_fbo);
    if (g_blur_pipe.tmp_fbo) glDeleteFramebuffers(1, &g_blur_pipe.tmp_fbo);
    g_blur_pipe.src_tex = 0;
    g_blur_pipe.tmp_tex = 0;
    g_blur_pipe.src_fbo = 0;
    g_blur_pipe.tmp_fbo = 0;
    g_blur_pipe.width = 0;
    g_blur_pipe.height = 0;
}

static bool vesper_make_blur_target(GLuint *fbo, GLuint *tex, int w, int h) {
    glGenTextures(1, tex);
    glBindTexture(GL_TEXTURE_2D, *tex);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
    glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA8, w, h, 0, GL_RGBA, GL_UNSIGNED_BYTE, NULL);
    glGenFramebuffers(1, fbo);
    glBindFramebuffer(GL_FRAMEBUFFER, *fbo);
    glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, *tex, 0);
    GLenum status = glCheckFramebufferStatus(GL_FRAMEBUFFER);
    glBindFramebuffer(GL_FRAMEBUFFER, 0);
    glBindTexture(GL_TEXTURE_2D, 0);
    if (status != GL_FRAMEBUFFER_COMPLETE) {
        NSLog(@"Vesper blur FBO incomplete: 0x%x", status);
        return false;
    }
    return true;
}

static bool vesper_blur_ensure_targets(int w, int h) {
    if (g_blur_pipe.width == w && g_blur_pipe.height == h &&
        g_blur_pipe.src_fbo && g_blur_pipe.tmp_fbo) {
        return true;
    }
    vesper_blur_release_targets();
    if (!vesper_make_blur_target(&g_blur_pipe.src_fbo, &g_blur_pipe.src_tex, w, h)) {
        vesper_blur_release_targets();
        return false;
    }
    if (!vesper_make_blur_target(&g_blur_pipe.tmp_fbo, &g_blur_pipe.tmp_tex, w, h)) {
        vesper_blur_release_targets();
        return false;
    }
    g_blur_pipe.width = w;
    g_blur_pipe.height = h;
    return true;
}

static bool vesper_blur_begin_frame(float *out_strength) {
    float strength;
    if (atomic_load(&g_blur_animating)) {
        long long start = atomic_load(&g_blur_start_ns);
        long long duration = atomic_load(&g_blur_duration_ns);
        float from = atomic_load(&g_blur_from);
        float to = atomic_load(&g_blur_to);
        double p = duration > 0 ? (double)(vesper_mono_ns() - start) / (double)duration : 1.0;
        if (p < 0.0) p = 0.0;
        if (p >= 1.0) {
            p = 1.0;
            atomic_store(&g_blur_animating, false);
        }
        double eased = 1.0 - pow(1.0 - p, 2.2);
        strength = from + (to - from) * (float)eased;
        atomic_store(&g_blur_current, strength);
    } else {
        strength = atomic_load(&g_blur_current);
    }
    *out_strength = strength;
    return atomic_load(&g_blur_animating);
}

// Called from Rust (video.rs). duration <= 0 applies immediately.
void vesper_video_set_blur(void *layer_ptr, float strength, double duration) {
    float from = atomic_load(&g_blur_current);
    float to = strength;
    if (to < 0.0f) to = 0.0f;
    if (to > 1.0f) to = 1.0f;
    atomic_store(&g_blur_from, from);
    atomic_store(&g_blur_to, to);
    if (duration <= 0.0) {
        atomic_store(&g_blur_current, to);
        atomic_store(&g_blur_duration_ns, 0);
        atomic_store(&g_blur_animating, false);
    } else {
        atomic_store(&g_blur_start_ns, vesper_mono_ns());
        atomic_store(&g_blur_duration_ns, (long long)(duration * 1000000000.0));
        atomic_store(&g_blur_animating, true);
    }
    if (layer_ptr) {
        VesperVideoLayer *layer = (__bridge VesperVideoLayer *)layer_ptr;
        atomic_store(&layer->_forceDraw, true);
        [layer setNeedsDisplay];
    }
}

@implementation VesperVideoLayer

- (instancetype)init {
    self = [super init];
    if (!self) return nil;
    atomic_init(&_forceDraw, false);
    atomic_init(&_frameRequested, false);
    _pixelFormat = vesper_create_pixel_format();
    if (_pixelFormat) {
        if (CGLCreateContext(_pixelFormat, NULL, &_context) != kCGLNoError) {
            _context = NULL;
        }
    }
    self.backgroundColor = [NSColor blackColor].CGColor;
    self.opaque = YES;
    self.contentsGravity = kCAGravityResize;
    self.needsDisplayOnBoundsChange = YES;
    // Ask Core Animation to redraw the layer on its own render thread at the
    // display refresh rate. With the default (NO) Core Animation calls
    // drawInCGLContext synchronously inside the window's main-thread
    // transaction commit; mpv's render call can block on video timing there
    // and stalls WebKit's rendering updates (rAF drops to the video fps).
    self.asynchronous = YES;
    return self;
}

- (void)dealloc {
    if (_context) {
        CGLReleaseContext(_context);
        _context = NULL;
    }
    if (_pixelFormat) {
        CGLReleasePixelFormat(_pixelFormat);
        _pixelFormat = NULL;
    }
}

- (CGLContextObj)cglContext {
    return _context;
}

- (CGLPixelFormatObj)copyCGLPixelFormatForDisplayMask:(uint32_t)mask {
    (void)mask;
    return _pixelFormat ? CGLRetainPixelFormat(_pixelFormat) : NULL;
}

- (CGLContextObj)copyCGLContextForPixelFormat:(CGLPixelFormatObj)pf {
    (void)pf;
    return _context ? CGLRetainContext(_context) : NULL;
}

- (BOOL)canDrawInCGLContext:(CGLContextObj)ctx
                 pixelFormat:(CGLPixelFormatObj)pf
                forLayerTime:(CFTimeInterval)t
                 displayTime:(const CVTimeStamp *)ts {
    (void)pf;
    (void)t;
    (void)ts;
    CGLSetCurrentContext(ctx);
    if (atomic_exchange(&_forceDraw, false)) {
        return YES;
    }
    return vesper_video_can_draw() != 0;
}

- (void)drawInCGLContext:(CGLContextObj)ctx
             pixelFormat:(CGLPixelFormatObj)pf
            forLayerTime:(CFTimeInterval)t
             displayTime:(const CVTimeStamp *)ts {
    (void)pf;
    (void)t;
    (void)ts;
    CGLSetCurrentContext(ctx);

    GLint target_fbo = 0;
    GLint viewport[4] = {0, 0, 0, 0};
    glGetIntegerv(GL_DRAW_FRAMEBUFFER_BINDING, &target_fbo);
    glGetIntegerv(GL_VIEWPORT, viewport);

    int width = viewport[2];
    int height = viewport[3];
    int rc = 1;
    float strength = 0.0f;
    bool animating = vesper_blur_begin_frame(&strength);
    bool blurred = false;

    if (width > 0 && height > 0) {
        bool can_blur = strength > 0.002f && vesper_blur_init() &&
                        vesper_blur_ensure_targets(width, height);
        if (can_blur) {
            glBindFramebuffer(GL_FRAMEBUFFER, g_blur_pipe.src_fbo);
            glViewport(0, 0, width, height);
            rc = vesper_video_draw((int)g_blur_pipe.src_fbo, width, height);
            if (rc == 0) {
                float scale = (float)(self.contentsScale > 0.0 ? self.contentsScale : 1.0);
                float radius_px = strength * 26.0f * scale;
                glDisable(GL_BLEND);
                glDisable(GL_DEPTH_TEST);
                glDisable(GL_SCISSOR_TEST);
                glColorMask(GL_TRUE, GL_TRUE, GL_TRUE, GL_TRUE);
                glUseProgram(g_blur_pipe.prog);
                glActiveTexture(GL_TEXTURE0);
                glBindVertexArray(g_blur_pipe.vao);
                glUniform1i(g_blur_pipe.loc_tex, 0);

                // Horizontal pass: source frame -> temporary texture.
                glBindFramebuffer(GL_FRAMEBUFFER, g_blur_pipe.tmp_fbo);
                glViewport(0, 0, width, height);
                glBindTexture(GL_TEXTURE_2D, g_blur_pipe.src_tex);
                glUniform2f(g_blur_pipe.loc_step, 1.0f / (float)width, 0.0f);
                glUniform1f(g_blur_pipe.loc_radius, radius_px);
                glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);

                // Vertical pass: temporary texture -> CA layer FBO.
                glBindFramebuffer(GL_FRAMEBUFFER, (GLuint)target_fbo);
                glViewport(0, 0, width, height);
                glBindTexture(GL_TEXTURE_2D, g_blur_pipe.tmp_tex);
                glUniform2f(g_blur_pipe.loc_step, 0.0f, 1.0f / (float)height);
                glDrawArrays(GL_TRIANGLE_STRIP, 0, 4);

                glBindVertexArray(0);
                glUseProgram(0);
                glBindTexture(GL_TEXTURE_2D, 0);
                glBindFramebuffer(GL_FRAMEBUFFER, (GLuint)target_fbo);
                blurred = true;
            }
        }
        if (!blurred) {
            glBindFramebuffer(GL_FRAMEBUFFER, (GLuint)target_fbo);
            glViewport(0, 0, width, height);
            rc = vesper_video_draw((int)target_fbo, width, height);
        }
    }
    if (rc != 0) {
        glBindFramebuffer(GL_FRAMEBUFFER, (GLuint)target_fbo);
        glClearColor(0.0f, 0.0f, 0.0f, 1.0f);
        glClear(GL_COLOR_BUFFER_BIT);
    }
    if (animating) {
        __weak VesperVideoLayer *weak_layer = self;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(8 * NSEC_PER_MSEC)),
                       dispatch_get_main_queue(), ^{
            VesperVideoLayer *layer = weak_layer;
            if (!layer) return;
            atomic_store(&layer->_forceDraw, true);
            [layer setNeedsDisplay];
        });
    }
    // The superclass flushes the context and presents the frame to Core
    // Animation (calling bare glFlush here leaves the layer without a proper
    // presentation handshake).
    [super drawInCGLContext:ctx pixelFormat:pf forLayerTime:t displayTime:ts];
}

- (void)setBounds:(CGRect)bounds {
    CGSize old = self.bounds.size;
    [super setBounds:bounds];
    if (old.width != bounds.size.width || old.height != bounds.size.height) {
        atomic_store(&_forceDraw, true);
        [self setNeedsDisplay];
    }
}

- (void)requestFrame {
    atomic_store(&_frameRequested, false);
    [self setNeedsDisplay];
}

@end

@interface VesperVideoView : NSView
@end

@implementation VesperVideoView

- (instancetype)initWithFrame:(NSRect)frameRect {
    self = [super initWithFrame:frameRect];
    if (!self) return nil;
    self.wantsLayer = YES;
    self.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    return self;
}

- (CALayer *)makeBackingLayer {
    return [[VesperVideoLayer alloc] init];
}

- (BOOL)isOpaque {
    return YES;
}

- (void)viewDidMoveToWindow {
    [super viewDidMoveToWindow];
    [self vesper_updateScale];
}

- (void)viewDidChangeBackingProperties {
    [super viewDidChangeBackingProperties];
    [self vesper_updateScale];
}

- (void)vesper_updateScale {
    CGFloat scale = self.window ? self.window.backingScaleFactor : 2.0;
    if (scale <= 0) scale = 1.0;
    self.layer.contentsScale = scale;
    // Force a redraw so a paused frame is re-rendered at the new pixel size.
    atomic_store(&((VesperVideoLayer *)self.layer)->_forceDraw, true);
    [self.layer setNeedsDisplay];
}

- (void)setFrameSize:(NSSize)newSize {
    [super setFrameSize:newSize];
    [self.layer setNeedsDisplay];
}

@end

// ---------------------------------------------------------------------------
// C interface used by Rust
// ---------------------------------------------------------------------------

// Keeps the native rounded corners and shadow of the titled window while
// hiding the system traffic lights (Vesper renders its own controls aligned
// with the integrated titlebar).
void vesper_window_configure(void *ns_window_ptr) {
    if (!ns_window_ptr) return;
    NSWindow *window = (__bridge NSWindow *)ns_window_ptr;
    window.titleVisibility = NSWindowTitleHidden;
    window.titlebarAppearsTransparent = YES;
    NSWindowButton buttons[] = {
        NSWindowCloseButton,
        NSWindowMiniaturizeButton,
        NSWindowZoomButton,
        NSWindowFullScreenButton,
    };
    for (size_t i = 0; i < sizeof(buttons) / sizeof(buttons[0]); i++) {
        NSButton *button = [window standardWindowButton:buttons[i]];
        if (button) button.hidden = YES;
    }
}

// Attaches the video view below the WKWebView, makes the webview background
// transparent and returns a retained pointer to the view (free with detach).
void *vesper_video_attach(void *ns_window_ptr, void *wk_webview_ptr) {
    if (!ns_window_ptr || !wk_webview_ptr) return NULL;
    NSWindow *window = (__bridge NSWindow *)ns_window_ptr;
    WKWebView *web = (__bridge WKWebView *)wk_webview_ptr;
    NSView *content = window.contentView;
    if (!content) return NULL;

    VesperVideoView *view = [[VesperVideoView alloc] initWithFrame:content.bounds];
    NSView *relative = web;
    if (web.superview) {
        relative = web;
        [web.superview addSubview:view positioned:NSWindowBelow relativeTo:relative];
    } else {
        [content addSubview:view positioned:NSWindowBelow relativeTo:nil];
    }
    view.frame = content.bounds;

    // Make the WKWebView transparent so HTML/CSS can be rendered above the
    // native video layer. `drawsBackground` is the KVC key wry itself uses.
    @try {
        [web setValue:@NO forKey:@"drawsBackground"];
    } @catch (NSException *exception) {
        NSLog(@"Vesper: cannot disable WKWebView drawsBackground: %@", exception);
    }
    if ([web respondsToSelector:@selector(setUnderPageBackgroundColor:)]) {
        web.underPageBackgroundColor = [NSColor clearColor];
    }
    if (web.layer) {
        web.layer.backgroundColor = [NSColor clearColor].CGColor;
    }

    return (__bridge_retained void *)view;
}

void *vesper_video_layer(void *view_ptr) {
    if (!view_ptr) return NULL;
    VesperVideoView *view = (__bridge VesperVideoView *)view_ptr;
    return (__bridge void *)view.layer;
}

void *vesper_video_cgl_context(void *view_ptr) {
    if (!view_ptr) return NULL;
    VesperVideoView *view = (__bridge VesperVideoView *)view_ptr;
    CALayer *layer = view.layer;
    if (![layer isKindOfClass:[VesperVideoLayer class]]) return NULL;
    return (void *)[(VesperVideoLayer *)layer cglContext];
}

void vesper_video_request_frame(void *layer_ptr) {
    if (!layer_ptr) return;
    VesperVideoLayer *layer = (__bridge VesperVideoLayer *)layer_ptr;
    if (atomic_exchange(&layer->_frameRequested, true)) {
        return; // a display request is already pending
    }
    // Set directly: with asynchronous = YES the layer redraws on Core
    // Animation's render thread on the next display update, and `setNeedsDisplay`
    // is thread-safe. Do not route this through the main queue — that made
    // every video frame depend on (and delay) the UI thread's run loop.
    [layer requestFrame];
}

void vesper_video_detach(void *view_ptr) {
    if (!view_ptr) return;
    VesperVideoView *view = (__bridge_transfer VesperVideoView *)view_ptr;
    [view removeFromSuperview];
}
