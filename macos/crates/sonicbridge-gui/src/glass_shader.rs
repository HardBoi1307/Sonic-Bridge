use audio_storage::LiquidGlassConfig;
use glow::HasContext;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub struct CapturedBackdrop {
    pub width: u32,
    pub height: u32,
    pub screen_w: f32,
    pub screen_h: f32,
    pub rgba: Vec<u8>,
    pub dirty: bool,
}

impl Default for CapturedBackdrop {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            screen_w: 1920.0,
            screen_h: 1080.0,
            rgba: Vec::new(),
            dirty: false,
        }
    }
}

/// Dual-mode zero-lag PrismVeil backdrop capturer:
/// - Normal mode (`screen_share_safe == false`): captures the full live desktop (open apps + wallpaper)
///   off-thread at half-res while the GPU shader crops via live `GetWindowRect` every frame (0.0 ms drag lag).
/// - Screen-Share Safe mode (`screen_share_safe == true`): clears WDA_EXCLUDEFROMCAPTURE and uses the
///   live desktop wallpaper in GPU VRAM so Discord screen share, OBS, and screenshots always see SonicBridge.
pub struct AsyncBackdropCapturer {
    pub hwnd: AtomicIsize,
    pub active: AtomicBool,
    pub paused: AtomicBool,
    pub screen_share_safe: AtomicBool,
    pub stop: AtomicBool,
}

impl AsyncBackdropCapturer {
    pub fn spawn(gpu: Arc<Mutex<LiquidGlassGpu>>) -> Arc<Self> {
        let state = Arc::new(Self {
            hwnd: AtomicIsize::new(0),
            active: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            screen_share_safe: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        });
        #[cfg(target_os = "windows")]
        {
            let st = Arc::clone(&state);
            thread::spawn(move || {
                let mut exclusion_set = false;
                let mut last_wp_path = String::new();
                while !st.stop.load(Ordering::Relaxed) {
                    let h = st.hwnd.load(Ordering::Relaxed);
                    let is_active = st.active.load(Ordering::Relaxed);
                    let is_paused = st.paused.load(Ordering::Relaxed);
                    let safe_mode = st.screen_share_safe.load(Ordering::Relaxed);

                    if h != 0 && is_active {
                        if safe_mode {
                            if exclusion_set {
                                set_capture_exclusion(h, false);
                                exclusion_set = false;
                            }
                            if let Some(wp_path) = query_windows_wallpaper_path() {
                                if wp_path != last_wp_path {
                                    if load_wallpaper_into_gpu(&wp_path, &gpu) {
                                        last_wp_path = wp_path;
                                    }
                                }
                            } else if last_wp_path.is_empty() {
                                load_fallback_prism_gradient(&gpu);
                                last_wp_path = "<fallback>".to_string();
                            }
                            thread::sleep(Duration::from_millis(250));
                        } else {
                            last_wp_path.clear();
                            if !exclusion_set {
                                set_capture_exclusion(h, true);
                                exclusion_set = true;
                            }
                            if !is_paused {
                                capture_full_desktop_half_res(&gpu);
                            }
                            thread::sleep(Duration::from_millis(28));
                        }
                    } else {
                        if h != 0 && exclusion_set {
                            set_capture_exclusion(h, false);
                            exclusion_set = false;
                        }
                        thread::sleep(Duration::from_millis(80));
                    }
                }
            });
        }
        #[cfg(target_os = "linux")]
        {
            let st = Arc::clone(&state);
            let gpu_cl = Arc::clone(&gpu);
            thread::spawn(move || {
                let mut last_wp_path = String::new();
                while !st.stop.load(Ordering::Relaxed) {
                    let is_active = st.active.load(Ordering::Relaxed);
                    if is_active {
                        if let Some(wp_path) = query_linux_wallpaper_path() {
                            if wp_path != last_wp_path {
                                if load_linux_wallpaper_into_gpu(&wp_path, &gpu_cl) {
                                    last_wp_path = wp_path;
                                }
                            }
                        } else if last_wp_path.is_empty() {
                            load_fallback_prism_gradient(&gpu_cl);
                            last_wp_path = "<fallback>".to_string();
                        }
                        thread::sleep(Duration::from_millis(400));
                    } else {
                        thread::sleep(Duration::from_millis(120));
                    }
                }
            });
        }
        #[cfg(target_os = "macos")]
        {
            // Zero-permission, battery-friendly optical PrismVeil backdrop on macOS
            // (never triggers macOS Screen Recording privacy dialogs on launch).
            let st = Arc::clone(&state);
            let gpu_cl = Arc::clone(&gpu);
            thread::spawn(move || {
                let mut loaded = false;
                while !st.stop.load(Ordering::Relaxed) {
                    if st.active.load(Ordering::Relaxed) && !loaded {
                        load_fallback_prism_gradient(&gpu_cl);
                        loaded = true;
                    }
                    thread::sleep(Duration::from_millis(250));
                }
            });
        }
        let _ = gpu;
        state
    }
}

pub struct LiquidGlassGpu {
    program: Option<glow::Program>,
    vao: Option<glow::VertexArray>,
    texture: Option<glow::Texture>,
    tex_w: u32,
    tex_h: u32,
    pub backdrop: CapturedBackdrop,
}

impl Default for LiquidGlassGpu {
    fn default() -> Self {
        Self {
            program: None,
            vao: None,
            texture: None,
            tex_w: 0,
            tex_h: 0,
            backdrop: CapturedBackdrop::default(),
        }
    }
}

const VERT_SRC: &str = r#"#version 150
out vec2 v_uv;
void main() {
    vec2 pos = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);
    v_uv = vec2(pos.x * 0.5 + 0.5, 1.0 - (pos.y * 0.5 + 0.5));
    gl_Position = vec4(pos, 0.0, 1.0);
}
"#;

const FRAG_SRC: &str = r#"#version 150
in vec2 v_uv;
out vec4 frag_color;

uniform sampler2D u_tex;
uniform vec2 u_res;
uniform vec4 u_win_rect;     // live window rect on screen px: (left, top, width, height)
uniform vec2 u_screen_res;   // monitor resolution px
uniform float u_frost;       // 0.0 .. 1.0
uniform float u_tint;        // 0.0 .. 1.0
uniform float u_refraction;  // 0.0 .. 1.0
uniform float u_saturation;  // 0.0 .. 1.0
uniform float u_wash;        // 0.0 .. 1.0
uniform vec4 u_lens0;
uniform vec4 u_lens1;

float sd_round_box(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

vec3 sample_desktop_frost(vec2 screen_uv, float lod) {
    vec2 c = clamp(screen_uv, vec2(0.001), vec2(0.999));
    if (lod < 0.2) {
        return textureLod(u_tex, c, 0.0).rgb;
    }
    vec2 step_uv = (exp2(lod) * 0.55) / max(u_screen_res, vec2(1.0));
    vec3 acc = textureLod(u_tex, c, lod).rgb * 0.40;
    acc += textureLod(u_tex, clamp(c + vec2( step_uv.x,  step_uv.y), 0.001, 0.999), lod).rgb * 0.15;
    acc += textureLod(u_tex, clamp(c + vec2(-step_uv.x,  step_uv.y), 0.001, 0.999), lod).rgb * 0.15;
    acc += textureLod(u_tex, clamp(c + vec2( step_uv.x, -step_uv.y), 0.001, 0.999), lod).rgb * 0.15;
    acc += textureLod(u_tex, clamp(c + vec2(-step_uv.x, -step_uv.y), 0.001, 0.999), lod).rgb * 0.15;
    return acc;
}

vec3 apply_lens(vec3 base_col, vec2 frag_px, vec2 base_screen_uv, vec4 lens_rect, float base_lod) {
    if (lens_rect.z <= 1.0 || lens_rect.w <= 1.0) {
        return base_col;
    }
    vec2 center = lens_rect.xy + lens_rect.zw * 0.5;
    vec2 half_sz = lens_rect.zw * 0.5;
    float radius = min(half_sz.x, half_sz.y);
    vec2 p = frag_px - center;
    float d = sd_round_box(p, half_sz, radius);
    if (d > 2.0) {
        return base_col;
    }
    float inside = clamp(-d / max(radius, 1.0), 0.0, 1.0);
    float edge = 1.0 - inside;
    float bevel = pow(edge, 2.2);
    vec2 n = normalize(p + vec2(0.0001));
    vec2 lens_uv = base_screen_uv - (p / max(u_screen_res, vec2(1.0))) * 0.045 - n * (0.012 * bevel * (0.3 + u_refraction));
    float lens_lod = max(0.0, base_lod * 0.5);
    vec3 lc;
    lc.r = sample_desktop_frost(lens_uv - n * 0.0015 * bevel, lens_lod).r;
    lc.g = sample_desktop_frost(lens_uv, lens_lod).g;
    lc.b = sample_desktop_frost(lens_uv + n * 0.0015 * bevel, lens_lod).b;
    float luma = dot(lc, vec3(0.2126, 0.7152, 0.0722));
    lc = mix(vec3(luma), lc, mix(0.6, 1.7, u_saturation));
    lc = mix(lc, vec3(0.88, 0.90, 0.94), 0.10);
    float light_dot = max(0.0, dot(n, normalize(vec2(-0.707, -0.707))));
    float rim = smoothstep(0.75, 1.0, edge) * (0.16 + 0.35 * light_dot);
    lc += vec3(0.95, 0.96, 0.98) * rim;
    float mask = smoothstep(1.5, -1.0, d);
    return mix(base_col, clamp(lc, 0.0, 1.0), mask);
}

void main() {
    vec2 frag_px = v_uv * u_res;
    vec2 screen_px = u_win_rect.xy + v_uv * u_win_rect.zw;
    vec2 base_screen_uv = screen_px / max(u_screen_res, vec2(1.0));

    vec2 half_res = u_res * 0.5;
    vec2 centered = frag_px - half_res;

    float d = sd_round_box(centered, half_res - vec2(1.0), 10.0);
    float rim_w = 34.0;
    float edge_factor = clamp(1.0 - (-d / rim_w), 0.0, 1.0);
    float bevel = pow(edge_factor, 2.6);

    vec2 norm = normalize(centered + vec2(0.0001));
    vec2 bend_uv = norm * (u_refraction * 0.022 * bevel);

    float sigma_px = u_frost * 24.0;
    float base_lod = log2(max(1.0, 1.15 * sigma_px));
    float local_lod = base_lod * mix(1.0, 0.45, bevel);

    vec3 col;
    if (u_refraction > 0.04 && bevel > 0.02) {
        col.r = sample_desktop_frost(base_screen_uv - bend_uv * 1.08, local_lod).r;
        col.g = sample_desktop_frost(base_screen_uv - bend_uv, local_lod).g;
        col.b = sample_desktop_frost(base_screen_uv - bend_uv * 0.92, local_lod).b;
    } else {
        col = sample_desktop_frost(base_screen_uv, local_lod);
    }

    float luma = dot(col, vec3(0.2126, 0.7152, 0.0722));
    col = mix(vec3(luma), col, mix(0.25, 1.85, u_saturation));

    col = mix(col, vec3(0.035, 0.036, 0.042), clamp(u_tint * 0.75, 0.0, 0.88));
    col = mix(col, vec3(0.075, 0.078, 0.086), clamp(u_wash * 0.48, 0.0, 0.65));

    float hairline = smoothstep(-2.0, 0.0, d) * 0.12;
    col += vec3(0.86, 0.88, 0.92) * hairline;

    col = apply_lens(col, frag_px, base_screen_uv, u_lens0, base_lod);
    col = apply_lens(col, frag_px, base_screen_uv, u_lens1, base_lod);

    float a = clamp(u_alpha, 0.15, 1.0);
    frag_color = vec4(clamp(col, 0.0, 1.0) * a, a);
}
"#;

impl LiquidGlassGpu {
    fn ensure_init(&mut self, gl: &glow::Context) {
        if self.program.is_some() {
            return;
        }
        unsafe {
            let program = gl.create_program().expect("create GL program");
            let vs = gl.create_shader(glow::VERTEX_SHADER).expect("create vs");
            gl.shader_source(vs, VERT_SRC);
            gl.compile_shader(vs);
            let fs = gl.create_shader(glow::FRAGMENT_SHADER).expect("create fs");
            gl.shader_source(fs, FRAG_SRC);
            gl.compile_shader(fs);
            gl.attach_shader(program, vs);
            gl.attach_shader(program, fs);
            gl.link_program(program);
            gl.delete_shader(vs);
            gl.delete_shader(fs);

            let vao = gl.create_vertex_array().ok();
            let texture = gl.create_texture().ok();
            if let Some(tex) = texture {
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR_MIPMAP_LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_S,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_T,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
            self.program = Some(program);
            self.vao = vao;
            self.texture = texture;
        }
    }

    pub fn paint(
        &mut self,
        gl: &glow::Context,
        width_px: f32,
        height_px: f32,
        win_rect: [f32; 4],
        cfg: &LiquidGlassConfig,
        lens0: [f32; 4],
        lens1: [f32; 4],
    ) {
        self.ensure_init(gl);
        let (Some(program), Some(tex)) = (self.program, self.texture) else {
            return;
        };

        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            if self.backdrop.dirty && self.backdrop.width > 0 && self.backdrop.height > 0 {
                if self.tex_w != self.backdrop.width || self.tex_h != self.backdrop.height {
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        glow::RGBA as i32,
                        self.backdrop.width as i32,
                        self.backdrop.height as i32,
                        0,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        Some(&self.backdrop.rgba),
                    );
                    self.tex_w = self.backdrop.width;
                    self.tex_h = self.backdrop.height;
                } else {
                    gl.tex_sub_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        0,
                        0,
                        self.backdrop.width as i32,
                        self.backdrop.height as i32,
                        glow::RGBA,
                        glow::UNSIGNED_BYTE,
                        glow::PixelUnpackData::Slice(&self.backdrop.rgba),
                    );
                }
                gl.generate_mipmap(glow::TEXTURE_2D);
                self.backdrop.dirty = false;
            }

            if self.tex_w == 0 || self.tex_h == 0 {
                gl.bind_texture(glow::TEXTURE_2D, None);
                return;
            }

            gl.use_program(Some(program));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));

            if let Some(loc) = gl.get_uniform_location(program, "u_tex") {
                gl.uniform_1_i32(Some(&loc), 0);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_res") {
                gl.uniform_2_f32(Some(&loc), width_px.max(1.0), height_px.max(1.0));
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_win_rect") {
                gl.uniform_4_f32(Some(&loc), win_rect[0], win_rect[1], win_rect[2], win_rect[3]);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_screen_res") {
                gl.uniform_2_f32(
                    Some(&loc),
                    self.backdrop.screen_w.max(1.0),
                    self.backdrop.screen_h.max(1.0),
                );
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_frost") {
                gl.uniform_1_f32(Some(&loc), (cfg.frost / 100.0).clamp(0.0, 1.0));
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_tint") {
                gl.uniform_1_f32(Some(&loc), (cfg.tint / 100.0).clamp(0.0, 1.0));
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_refraction") {
                gl.uniform_1_f32(Some(&loc), (cfg.edge_refraction / 100.0).clamp(0.0, 1.0));
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_saturation") {
                gl.uniform_1_f32(Some(&loc), (cfg.color_saturation / 100.0).clamp(0.0, 1.0));
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_wash") {
                gl.uniform_1_f32(Some(&loc), (cfg.surface_wash / 100.0).clamp(0.0, 1.0));
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_lens0") {
                gl.uniform_4_f32(Some(&loc), lens0[0], lens0[1], lens0[2], lens0[3]);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_lens1") {
                gl.uniform_4_f32(Some(&loc), lens1[0], lens1[1], lens1[2], lens1[3]);
            }

            gl.bind_vertex_array(self.vao);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.use_program(None);
        }
    }
}

#[cfg(target_os = "windows")]
pub fn get_live_window_rect(hwnd_raw: isize) -> [f32; 4] {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    if hwnd_raw == 0 {
        return [0.0, 0.0, 1160.0, 740.0];
    }
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_ok() {
            return [
                r.left as f32,
                r.top as f32,
                (r.right - r.left).max(1) as f32,
                (r.bottom - r.top).max(1) as f32,
            ];
        }
    }
    [0.0, 0.0, 1160.0, 740.0]
}

#[cfg(target_os = "windows")]
fn set_capture_exclusion(hwnd_raw: isize, exclude: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WINDOW_DISPLAY_AFFINITY,
    };
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
        let flag = if exclude { 0x0000_0011 } else { 0 };
        let _ = SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(flag));
    }
}

#[cfg(target_os = "windows")]
fn capture_full_desktop_half_res(gpu: &Arc<Mutex<LiquidGlassGpu>>) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
        ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS, HALFTONE, SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN).max(640);
        let sh = GetSystemMetrics(SM_CYSCREEN).max(480);
        let dw = (sw / 2).max(320);
        let dh = (sh / 2).max(240);

        let screen_dc = GetDC(HWND(std::ptr::null_mut()));
        if screen_dc.is_invalid() {
            return;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        let bmp = CreateCompatibleBitmap(screen_dc, dw, dh);
        let old = SelectObject(mem_dc, bmp);
        SetStretchBltMode(mem_dc, HALFTONE);

        let ok = StretchBlt(mem_dc, 0, 0, dw, dh, screen_dc, 0, 0, sw, sh, SRCCOPY).as_bool();
        if ok {
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: dw,
                    biHeight: -dh,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut buf = vec![0u8; (dw as usize) * (dh as usize) * 4];
            let lines = GetDIBits(
                mem_dc,
                bmp,
                0,
                dh as u32,
                Some(buf.as_mut_ptr() as *mut _),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            if lines > 0 {
                for px in buf.chunks_exact_mut(4) {
                    px.swap(0, 2);
                    px[3] = 255;
                }
                let mut g = gpu.lock();
                g.backdrop.width = dw as u32;
                g.backdrop.height = dh as u32;
                g.backdrop.screen_w = sw as f32;
                g.backdrop.screen_h = sh as f32;
                g.backdrop.rgba = buf;
                g.backdrop.dirty = true;
            }
        }

        SelectObject(mem_dc, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mem_dc);
        ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
    }
}

#[cfg(target_os = "windows")]
fn query_windows_wallpaper_path() -> Option<String> {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut buf = [0u16; 520];
    unsafe {
        if SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            let path = String::from_utf16_lossy(&buf[..len]);
            if !path.is_empty() && std::path::Path::new(&path).exists() {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn load_wallpaper_into_gpu(path: &str, gpu: &Arc<Mutex<LiquidGlassGpu>>) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    let Ok(img) = image::open(path) else {
        return false;
    };
    let (sw, sh) = unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN).max(640) as u32,
            GetSystemMetrics(SM_CYSCREEN).max(480) as u32,
        )
    };
    let resized = img.resize_to_fill((sw / 2).max(640), (sh / 2).max(360), image::imageops::FilterType::Triangle);
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut g = gpu.lock();
    g.backdrop.width = w;
    g.backdrop.height = h;
    g.backdrop.screen_w = sw as f32;
    g.backdrop.screen_h = sh as f32;
    g.backdrop.rgba = rgba.into_raw();
    g.backdrop.dirty = true;
    true
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn load_fallback_prism_gradient(gpu: &Arc<Mutex<LiquidGlassGpu>>) {
    let (w, h) = (640u32, 360u32);
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            // Rich multi-bloom optical backdrop so PrismVeil frost & bevel refraction are visibly vivid
            let d1 = ((fx - 0.25).powi(2) + (fy - 0.30).powi(2)).sqrt();
            let d2 = ((fx - 0.78).powi(2) + (fy - 0.68).powi(2)).sqrt();
            let b1 = (1.0 - (d1 * 2.2).min(1.0)).powi(2);
            let b2 = (1.0 - (d2 * 2.0).min(1.0)).powi(2);
            let r = (22.0 + fx * 30.0 + b2 * 115.0 + b1 * 24.0).clamp(0.0, 255.0);
            let g = (30.0 + fy * 34.0 + b1 * 135.0 + b2 * 52.0).clamp(0.0, 255.0);
            let b = (58.0 + (1.0 - fx) * 45.0 + b1 * 175.0 + b2 * 155.0).clamp(0.0, 255.0);
            rgba[idx] = r as u8;
            rgba[idx + 1] = g as u8;
            rgba[idx + 2] = b as u8;
            rgba[idx + 3] = 255;
        }
    }
    let mut g = gpu.lock();
    g.backdrop.width = w;
    g.backdrop.height = h;
    g.backdrop.screen_w = 1920.0;
    g.backdrop.screen_h = 1080.0;
    g.backdrop.rgba = rgba;
    g.backdrop.dirty = true;
}

#[cfg(target_os = "linux")]
fn decode_file_uri(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('\'').trim_matches('"');
    let path_str = trimmed.strip_prefix("file://").unwrap_or(trimmed);
    // Minimal percent-decoding for spaces (%20) and common chars
    let mut out = String::with_capacity(path_str.len());
    let bytes = path_str.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val as char);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    let p = std::path::Path::new(&out);
    if !out.is_empty() && p.is_file() {
        return Some(out);
    }
    // KDE Plasma wallpaper themes often point to a directory containing contents/images/<res>.png|jpg
    if !out.is_empty() && p.is_dir() {
        let img_dir = p.join("contents").join("images");
        let search_dir = if img_dir.is_dir() { img_dir } else { p.to_path_buf() };
        if let Ok(entries) = std::fs::read_dir(search_dir) {
            let mut best: Option<(u64, String)> = None;
            for e in entries.flatten() {
                let ep = e.path();
                if let Some(ext) = ep.extension().and_then(|x| x.to_str()).map(|x| x.to_lowercase()) {
                    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp") {
                        let sz = e.metadata().map(|m| m.len()).unwrap_or(0);
                        if best.as_ref().map(|(bsz, _)| sz > *bsz).unwrap_or(true) {
                            best = Some((sz, ep.to_string_lossy().into_owned()));
                        }
                    }
                }
            }
            if let Some((_, path)) = best {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn query_linux_wallpaper_path() -> Option<String> {
    use std::process::Command;
    // 1. GNOME / Ubuntu / Pop!_OS (dark then light)
    for key in ["picture-uri-dark", "picture-uri"] {
        if let Ok(o) = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.background", key])
            .output()
        {
            if o.status.success() {
                if let Some(p) = decode_file_uri(&String::from_utf8_lossy(&o.stdout)) {
                    return Some(p);
                }
            }
        }
    }
    // 2. Cinnamon / MATE
    for (schema, key) in [
        ("org.cinnamon.desktop.background", "picture-uri"),
        ("org.mate.background", "picture-filename"),
    ] {
        if let Ok(o) = Command::new("gsettings").args(["get", schema, key]).output() {
            if o.status.success() {
                if let Some(p) = decode_file_uri(&String::from_utf8_lossy(&o.stdout)) {
                    return Some(p);
                }
            }
        }
    }
    // 3. KDE Plasma 5/6
    if let Ok(home) = std::env::var("HOME") {
        let kde_cfg = std::path::PathBuf::from(&home)
            .join(".config/plasma-org.kde.plasma.desktop-appletsrc");
        if let Ok(text) = std::fs::read_to_string(kde_cfg) {
            for line in text.lines() {
                if let Some(val) = line.strip_prefix("Image=") {
                    if let Some(p) = decode_file_uri(val) {
                        return Some(p);
                    }
                }
            }
        }
        // 4. Nitrogen
        let nitro_cfg = std::path::PathBuf::from(&home).join(".config/nitrogen/bg-saved.cfg");
        if let Ok(text) = std::fs::read_to_string(nitro_cfg) {
            for line in text.lines() {
                if let Some(val) = line.strip_prefix("file=") {
                    if let Some(p) = decode_file_uri(val) {
                        return Some(p);
                    }
                }
            }
        }
        // 5. feh (~/.fehbg)
        let feh_cfg = std::path::PathBuf::from(&home).join(".fehbg");
        if let Ok(text) = std::fs::read_to_string(feh_cfg) {
            for tok in text.split('\'') {
                if tok.starts_with('/') {
                    if let Some(p) = decode_file_uri(tok) {
                        return Some(p);
                    }
                }
            }
        }
    }
    // 6. XFCE
    if let Ok(o) = Command::new("xfconf-query").args(["-c", "xfce4-desktop", "-l"]).output() {
        if o.status.success() {
            for prop in String::from_utf8_lossy(&o.stdout).lines() {
                if prop.ends_with("/last-image") {
                    if let Ok(vo) = Command::new("xfconf-query")
                        .args(["-c", "xfce4-desktop", "-p", prop.trim()])
                        .output()
                    {
                        if vo.status.success() {
                            if let Some(p) = decode_file_uri(&String::from_utf8_lossy(&vo.stdout)) {
                                return Some(p);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn query_linux_screen_res() -> (u32, u32) {
    use std::process::Command;
    if let Ok(o) = Command::new("xrandr").arg("--current").output() {
        if o.status.success() {
            let txt = String::from_utf8_lossy(&o.stdout);
            for line in txt.lines() {
                if let Some(idx) = line.find("current ") {
                    let rest = &line[idx + 8..];
                    let parts: Vec<&str> = rest.split_whitespace().collect();
                    if parts.len() >= 3 && parts[1] == "x" {
                        let w = parts[0].parse::<u32>().unwrap_or(1920);
                        let h = parts[2].trim_end_matches(',').parse::<u32>().unwrap_or(1080);
                        if w >= 640 && h >= 480 {
                            return (w, h);
                        }
                    }
                }
            }
        }
    }
    (1920, 1080)
}

#[cfg(target_os = "linux")]
fn load_linux_wallpaper_into_gpu(path: &str, gpu: &Arc<Mutex<LiquidGlassGpu>>) -> bool {
    let Ok(img) = image::open(path) else {
        return false;
    };
    let (sw, sh) = query_linux_screen_res();
    let resized = img.resize_to_fill(
        (sw / 2).max(640),
        (sh / 2).max(360),
        image::imageops::FilterType::Triangle,
    );
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut g = gpu.lock();
    g.backdrop.width = w;
    g.backdrop.height = h;
    g.backdrop.screen_w = sw as f32;
    g.backdrop.screen_h = sh as f32;
    g.backdrop.rgba = rgba.into_raw();
    g.backdrop.dirty = true;
    true
}


/// Lightweight hardware-accelerated monochrome studio backdrop renderer (GLSL #version 150).
/// Renders deep matte obsidian surfaces, centered architectural radial lighting, restrained
/// pointer-reactive specular reflection, anisotropic brushed-metal sheen, and anti-banding micro-grain.
pub struct StudioBackdropGpu {
    program: Option<glow::Program>,
    vao: Option<glow::VertexArray>,
}

impl Default for StudioBackdropGpu {
    fn default() -> Self {
        Self {
            program: None,
            vao: None,
        }
    }
}

const STUDIO_BACKDROP_FRAG_SRC: &str = r#"#version 150
in vec2 v_uv;
out vec4 frag_color;

uniform vec2 u_res;
uniform vec2 u_pointer;     // smoothed normalized pointer (0..1)
uniform float u_time;       // subtle ambient motion phase
uniform float u_mode;       // 0.0 = Obsidian Dark, 1.0 = OLED Matte, 2.0 = Alabaster Light
uniform float u_stage_x;    // normalized x center of main content stage
uniform vec3 u_accent;      // active theme accent RGB (0..1)
uniform float u_alpha;      // 1.0 opaque, <1.0 translucent for Linux/Windows Transparency Effect

// High-frequency interleaved gradient noise (eliminates 8-bit gradient banding & adds fine matte tooth)
float ign(vec2 p) {
    vec3 magic = vec3(0.06711056, 0.00583715, 52.9829189);
    return fract(magic.z * fract(dot(p, magic.xy)));
}

void main() {
    vec2 uv = v_uv;
    vec2 px = uv * u_res;
    float aspect = u_res.x / max(u_res.y, 1.0);

    // Subtle slow breathing drift for studio dome light (imperceptible jitter, organic depth)
    vec2 drift = vec2(sin(u_time * 0.18) * 0.015, cos(u_time * 0.14) * 0.012);
    vec2 stage_center = vec2(u_stage_x, 0.34) + drift;

    // Aspect-corrected distances
    vec2 d_stage = (uv - stage_center) * vec2(aspect, 1.0);
    float dist_stage = length(d_stage);

    vec2 d_ptr = (uv - u_pointer) * vec2(aspect, 1.0);
    float dist_ptr = length(d_ptr);

    // Anisotropic diagonal brushed-metal micro-sheen (very subtle)
    float diag = uv.x * 0.72 + uv.y * 0.45;
    float sheen_band = exp(-pow((diag - 0.58) * 3.8, 2.0));
    float brush_wave = sin((px.x * 0.35 + px.y * 0.18) * 0.55) * 0.5 + 0.5;

    // Architectural top-edge soft overhead light falloff
    float top_falloff = exp(-uv.y * 3.6);
    // Subtle corner vignette for framed studio depth (echoes reference stage framing)
    vec2 vig_p = (uv - vec2(0.5)) * vec2(1.15, 1.05);
    float vignette = clamp(1.0 - dot(vig_p, vig_p) * 0.92, 0.0, 1.0);

    // Fine matte film/anodized micro-grain
    float grain = (ign(px) - 0.5);

    vec3 col;
    if (u_mode > 1.5) {
        // Alabaster Light: architectural off-white with subtle silver-graphite depth
        vec3 base = vec3(0.945, 0.948, 0.956);
        vec3 dome = vec3(0.985, 0.988, 0.994);
        float radial = exp(-dist_stage * dist_stage * 2.4);
        float ptr_glow = exp(-dist_ptr * dist_ptr * 4.5) * 0.045;
        col = mix(base, dome, radial * 0.75);
        col += vec3(0.016) * top_falloff;
        col += vec3(0.012) * sheen_band;
        col += (u_accent - vec3(0.45)) * ptr_glow * 2.4;
        col = mix(vec3(0.90, 0.905, 0.916), col, 0.45 + 0.55 * vignette);
        col += vec3(grain * 0.008);
    } else if (u_mode > 0.5) {
        // OLED Matte: deep obsidian black perimeter with whisper-subtle lunar studio core
        vec3 base = vec3(0.006, 0.008, 0.014);
        vec3 core = vec3(0.034, 0.046, 0.072);
        float radial = exp(-dist_stage * dist_stage * 2.2);
        float ptr_glow = exp(-dist_ptr * dist_ptr * 4.2) * 0.068;
        col = mix(base, core, radial * 0.85);
        col += vec3(0.014, 0.020, 0.034) * top_falloff * 0.75;
        col += vec3(0.010, 0.014, 0.024) * sheen_band * (0.75 + 0.25 * brush_wave);
        col += mix(vec3(0.55), u_accent, 0.85) * ptr_glow * 1.15;
        col *= mix(0.62, 1.0, vignette);
        col += vec3(grain * 0.0075);
    } else {
        // Obsidian Dark Studio (Default): deep matte black perimeter -> charcoal-graphite dome -> soft metallic highlights
        vec3 perimeter = vec3(0.036, 0.040, 0.052);
        vec3 dome = vec3(0.082, 0.096, 0.132);
        float radial = exp(-dist_stage * dist_stage * 1.95);
        float secondary_bloom = exp(-pow(length((uv - vec2(u_stage_x + 0.16, 0.78)) * vec2(aspect, 1.0)), 2.0) * 2.8);
        float ptr_glow = exp(-dist_ptr * dist_ptr * 3.8) * 0.075;

        col = mix(perimeter, dome, radial * 0.92);
        col += (vec3(0.014) + u_accent * 0.050) * secondary_bloom;
        col += vec3(0.024, 0.032, 0.050) * top_falloff;
        col += vec3(0.016, 0.022, 0.034) * sheen_band * (0.72 + 0.28 * brush_wave);
        col += mix(vec3(0.55), u_accent, 0.85) * ptr_glow * 1.20;
        col *= mix(0.68, 1.0, vignette);

        // Whisper-subtle architectural hairline grid sheen near dome core (barely visible, ultra-refined)
        vec2 grid = abs(fract(px / 72.0 - 0.5) - 0.5) / (1.0 / 72.0);
        float grid_line = 1.0 - smoothstep(0.0, 1.1, min(grid.x, grid.y));
        col += vec3(0.012) * grid_line * radial * 0.55;

        col += vec3(grain * 0.010);
    }

    frag_color = vec4(clamp(col, 0.0, 1.0), 1.0);
}
"#;

impl StudioBackdropGpu {
    fn ensure_init(&mut self, gl: &glow::Context) {
        if self.program.is_some() {
            return;
        }
        unsafe {
            let program = gl.create_program().expect("create studio backdrop GL program");
            let vs = gl.create_shader(glow::VERTEX_SHADER).expect("create vs");
            gl.shader_source(vs, VERT_SRC);
            gl.compile_shader(vs);
            let fs = gl.create_shader(glow::FRAGMENT_SHADER).expect("create fs");
            gl.shader_source(fs, STUDIO_BACKDROP_FRAG_SRC);
            gl.compile_shader(fs);
            gl.attach_shader(program, vs);
            gl.attach_shader(program, fs);
            gl.link_program(program);
            gl.delete_shader(vs);
            gl.delete_shader(fs);

            let vao = gl.create_vertex_array().ok();
            self.program = Some(program);
            self.vao = vao;
        }
    }

    pub fn paint(
        &mut self,
        gl: &glow::Context,
        width_px: f32,
        height_px: f32,
        pointer_uv: [f32; 2],
        time_sec: f32,
        mode: f32,
        stage_x: f32,
        accent_rgb: [f32; 3],
        alpha: f32,
    ) {
        self.ensure_init(gl);
        let Some(program) = self.program else {
            return;
        };
        unsafe {
            gl.use_program(Some(program));
            if let Some(loc) = gl.get_uniform_location(program, "u_res") {
                gl.uniform_2_f32(Some(&loc), width_px.max(1.0), height_px.max(1.0));
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_pointer") {
                gl.uniform_2_f32(Some(&loc), pointer_uv[0], pointer_uv[1]);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_time") {
                gl.uniform_1_f32(Some(&loc), time_sec);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_mode") {
                gl.uniform_1_f32(Some(&loc), mode);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_stage_x") {
                gl.uniform_1_f32(Some(&loc), stage_x);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_accent") {
                gl.uniform_3_f32(Some(&loc), accent_rgb[0], accent_rgb[1], accent_rgb[2]);
            }
            if let Some(loc) = gl.get_uniform_location(program, "u_alpha") {
                gl.uniform_1_f32(Some(&loc), alpha);
            }
            gl.bind_vertex_array(self.vao);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
    }
}
