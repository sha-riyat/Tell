use crate::audio::dsp::AtomicSpectrum14;
use crate::config::{AppConfig, OverlayAnchor};
use crate::context::window_probe::AppProfile;
use crate::overlay::tx48_state::{CellPixel, MATRIX_COLS, MATRIX_ROWS, Tx48Phase, Tx48State};
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_POINT_2F, D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE, D2D1CreateFactory, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_REGULAR, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetCursorPos, GetForegroundWindow,
    GetWindowRect, HTCLIENT, HTTRANSPARENT, MA_NOACTIVATE, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowPos, ShowWindow, TranslateMessage, WM_DESTROY, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCHITTEST, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{Interface, w};

// Outer canvas DIP dimensions (`148×50` TX-48 chassis + `8px` elevation shadow margin around all sides)
const CHASSIS_W_DIP: f32 = 148.0;
const CHASSIS_H_DIP: f32 = 50.0;
const SHADOW_PAD_DIP: f32 = 8.0;
const CANVAS_W_DIP: f32 = CHASSIS_W_DIP + SHADOW_PAD_DIP * 2.0; // 164.0
const CANVAS_H_DIP: f32 = CHASSIS_H_DIP + SHADOW_PAD_DIP * 2.0; // 66.0

#[derive(Clone)]
pub enum OverlayUiEvent {
    DraggedTo { x: i32, y: i32 },
    AltClickedLanguageBadge,
}

type AnchorConfigState = (OverlayAnchor, Option<i32>, Option<i32>);

#[derive(Clone)]
pub struct OverlayControl {
    shared: Arc<Mutex<Tx48State>>,
    wake_event: isize,
    visible_flag: Arc<AtomicBool>,
    anchor_cfg: Arc<Mutex<AnchorConfigState>>,
    reposition_needed: Arc<AtomicBool>,
}

impl OverlayControl {
    pub fn start_session(&self, lang_badge: &str, profile: AppProfile, locked: bool) {
        if let Ok(mut st) = self.shared.lock() {
            st.start_session(lang_badge, profile, locked);
        }
        self.reposition_needed.store(true, Ordering::Release);
        self.wake();
    }

    pub fn set_phase(&self, phase: Tx48Phase) {
        if let Ok(mut st) = self.shared.lock() {
            st.set_phase(phase);
        }
        self.wake();
    }

    pub fn finish_with_phase(&self, phase: Tx48Phase) {
        if let Ok(mut st) = self.shared.lock() {
            st.set_phase(phase);
        }
        self.wake();
    }

    pub fn set_locked_mode(&self, locked: bool) {
        if let Ok(mut st) = self.shared.lock() {
            st.locked_hands_free = locked;
        }
        self.wake();
    }

    pub fn set_language_badge(&self, badge: &str) {
        if let Ok(mut st) = self.shared.lock() {
            st.lang_badge = badge.to_ascii_uppercase();
        }
        self.wake();
    }

    pub fn flash_language_swap(&self, new_badge: &str) {
        if let Ok(mut st) = self.shared.lock() {
            st.lang_badge = new_badge.to_ascii_uppercase();
            if st.phase == Tx48Phase::Hidden {
                st.phase = Tx48Phase::Committing { word_count: 0 };
                st.phase_elapsed = 0.0;
                self.reposition_needed.store(true, Ordering::Release);
            }
        }
        self.wake();
    }

    pub fn show_downloading(&self, badge: &str, percent: u8) {
        if let Ok(mut st) = self.shared.lock() {
            st.lang_badge = badge.to_ascii_uppercase();
            if st.phase == Tx48Phase::Hidden {
                self.reposition_needed.store(true, Ordering::Release);
            }
            st.phase = Tx48Phase::Downloading { percent };
            st.phase_elapsed = 0.0;
        }
        self.wake();
    }

    pub fn update_anchor(&self, anchor: OverlayAnchor, x: Option<i32>, y: Option<i32>) {
        if let Ok(mut a) = self.anchor_cfg.lock() {
            *a = (anchor, x, y);
        }
        self.reposition_needed.store(true, Ordering::Release);
        self.wake();
    }

    fn wake(&self) {
        self.visible_flag.store(true, Ordering::Release);
        unsafe {
            let _ = SetEvent(HANDLE(self.wake_event as *mut std::ffi::c_void));
        }
    }
}

struct MouseDragState {
    dragging: bool,
    drag_offset_x: i32,
    drag_offset_y: i32,
    ui_tx: std::sync::mpsc::Sender<OverlayUiEvent>,
    dpi_scale: f32,
}

static OVERLAY_MOUSE: OnceLock<Mutex<MouseDragState>> = OnceLock::new();

pub fn spawn_tx48_overlay(
    cfg: &AppConfig,
    spectrum: Arc<AtomicSpectrum14>,
    ui_tx: std::sync::mpsc::Sender<OverlayUiEvent>,
) -> Result<OverlayControl, String> {
    let shared = Arc::new(Mutex::new(Tx48State::default()));
    let visible_flag = Arc::new(AtomicBool::new(false));
    let reposition_needed = Arc::new(AtomicBool::new(true));
    let anchor_cfg = Arc::new(Mutex::new((
        cfg.overlay_anchor,
        cfg.custom_pos_x,
        cfg.custom_pos_y,
    )));

    let event = unsafe {
        CreateEventW(None, false, false, None).map_err(|e| format!("Overlay event failed: {e}"))?
    };
    let wake_event = event.0 as isize;

    let _ = OVERLAY_MOUSE.set(Mutex::new(MouseDragState {
        dragging: false,
        drag_offset_x: 0,
        drag_offset_y: 0,
        ui_tx,
        dpi_scale: 1.0,
    }));

    let shared_cl = Arc::clone(&shared);
    let vis_cl = Arc::clone(&visible_flag);
    let repos_cl = Arc::clone(&reposition_needed);
    let anchor_cl = Arc::clone(&anchor_cfg);

    thread::Builder::new()
        .name("tell-tx48-d2d".to_string())
        .spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let _ = run_overlay_thread(
                HANDLE(wake_event as *mut std::ffi::c_void),
                shared_cl,
                vis_cl,
                repos_cl,
                anchor_cl,
                spectrum,
            );
            CoUninitialize();
        })
        .map_err(|e| format!("Failed to spawn TX-48 overlay thread: {e}"))?;

    Ok(OverlayControl {
        shared,
        wake_event,
        visible_flag,
        anchor_cfg,
        reposition_needed,
    })
}

unsafe fn run_overlay_thread(
    wake_event: HANDLE,
    shared: Arc<Mutex<Tx48State>>,
    visible_flag: Arc<AtomicBool>,
    reposition_needed: Arc<AtomicBool>,
    anchor_cfg: Arc<Mutex<AnchorConfigState>>,
    spectrum: Arc<AtomicSpectrum14>,
) -> Result<(), String> {
    unsafe {
        let hinstance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let class_name = w!("TellTx48ObsidianOverlay");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class_name,
            w!("Tell TX-48"),
            WS_POPUP,
            100,
            100,
            CANVAS_W_DIP as i32,
            CANVAS_H_DIP as i32,
            None,
            None,
            hinstance,
            None,
        )
        .map_err(|e| format!("CreateWindowExW TX-48 failed: {e}"))?;

        let dpi = GetDpiForWindow(hwnd).max(96) as f32;
        let scale = dpi / 96.0;
        if let Some(m) = OVERLAY_MOUSE.get()
            && let Ok(mut ms) = m.lock()
        {
            ms.dpi_scale = scale;
        }

        let phys_w = (CANVAS_W_DIP * scale).ceil() as u32;
        let phys_h = (CANVAS_H_DIP * scale).ceil() as u32;
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            phys_w as i32,
            phys_h as i32,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );

        let gpu = Direct2dPipeline::new(hwnd, phys_w, phys_h, dpi)?;
        crate::asr::engine::trim_process_working_set();
        let mut window_shown = false;
        let mut last_tick = Instant::now();

        loop {
            // Drain Win32 window messages (`WM_NCHITTEST`, `Alt+Drag`, `Alt+Click`)
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if !visible_flag.load(Ordering::Acquire) {
                if window_shown {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    window_shown = false;
                    crate::asr::engine::trim_process_working_set();
                }
                // Zero-CPU / Zero-GPU kernel sleep until next dictation hotkey event!
                let _ = WaitForSingleObject(wake_event, u32::MAX);
                last_tick = Instant::now();
                continue;
            }

            if reposition_needed.swap(false, Ordering::AcqRel) {
                position_desk_module(hwnd, phys_w as i32, phys_h as i32, &anchor_cfg);
            }

            if !window_shown {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                window_shown = true;
                last_tick = Instant::now();
            }

            let now = Instant::now();
            let dt = now.saturating_duration_since(last_tick).as_secs_f32();
            last_tick = now;

            let bands = spectrum.load();
            let snapshot = {
                let Ok(mut st) = shared.lock() else {
                    thread::sleep(Duration::from_millis(8));
                    continue;
                };
                let keep_visible = st.step(dt, &bands);
                if !keep_visible {
                    visible_flag.store(false, Ordering::Release);
                    continue;
                }
                st.clone()
            };

            gpu.draw_tx48_frame(&snapshot);
            // Present synchronized to monitor VSync (60 / 120 / 144 Hz silky motion, < 0.3% GPU)
            let _ = gpu.swap_chain.Present(1, DXGI_PRESENT(0));
        }
    }
}

unsafe fn position_desk_module(
    hwnd: HWND,
    phys_w: i32,
    phys_h: i32,
    anchor_cfg: &Mutex<AnchorConfigState>,
) {
    unsafe {
        let (anchor, cx, cy) =
            anchor_cfg
                .lock()
                .map(|g| *g)
                .unwrap_or((OverlayAnchor::BottomRight, None, None));

        let fg = GetForegroundWindow();
        let hmon = MonitorFromWindow(
            if fg.0.is_null() { hwnd } else { fg },
            MONITOR_DEFAULTTONEAREST,
        );
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            }
        };

        let (x, y) = match (anchor, cx, cy) {
            (OverlayAnchor::Custom, Some(px), Some(py)) => (
                px.clamp(work.left, (work.right - phys_w).max(work.left)),
                py.clamp(work.top, (work.bottom - phys_h).max(work.top)),
            ),
            (OverlayAnchor::BottomCenter, _, _) => (
                work.left + (work.right - work.left - phys_w) / 2,
                work.bottom - phys_h - 24,
            ),
            _ => (work.right - phys_w - 28, work.bottom - phys_h - 24),
        };

        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
        );
    }
}

struct Direct2dPipeline {
    swap_chain: IDXGISwapChain1,
    ctx: ID2D1DeviceContext,
    _dcomp_device: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    font_bold: IDWriteTextFormat,
    font_small: IDWriteTextFormat,
    font_timer: IDWriteTextFormat,
    brush: ID2D1SolidColorBrush,
}

impl Direct2dPipeline {
    unsafe fn new(hwnd: HWND, phys_w: u32, phys_h: u32, dpi: f32) -> Result<Self, String> {
        unsafe {
            let mut d3d_dev: Option<ID3D11Device> = None;
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let feature_levels = [D3D_FEATURE_LEVEL_11_0];
            if D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                None,
                flags,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut d3d_dev),
                None,
                None,
            )
            .is_err()
            {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    None,
                    flags,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_dev),
                    None,
                    None,
                )
                .map_err(|e| format!("D3D11CreateDevice WARP failed: {e}"))?;
            }
            let d3d_dev = d3d_dev.ok_or("No D3D11 device")?;
            let dxgi_dev: IDXGIDevice = d3d_dev.cast().map_err(|e| format!("IDXGIDevice: {e}"))?;

            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory: {e}"))?;
            let d2d_dev = d2d_factory
                .CreateDevice(&dxgi_dev)
                .map_err(|e| format!("CreateDevice D2D: {e}"))?;
            let ctx = d2d_dev
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .map_err(|e| format!("CreateDeviceContext: {e}"))?;

            let adapter = dxgi_dev
                .GetAdapter()
                .map_err(|e| format!("GetAdapter: {e}"))?;
            let dxgi_factory: IDXGIFactory2 = adapter
                .GetParent()
                .map_err(|e| format!("IDXGIFactory2: {e}"))?;

            let sc_desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: phys_w,
                Height: phys_h,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: 0,
            };

            let swap_chain = dxgi_factory
                .CreateSwapChainForComposition(&dxgi_dev, &sc_desc, None)
                .map_err(|e| format!("CreateSwapChainForComposition: {e}"))?;

            let dcomp_device: IDCompositionDevice =
                DCompositionCreateDevice(&dxgi_dev).map_err(|e| format!("DComp device: {e}"))?;
            let dcomp_target = dcomp_device
                .CreateTargetForHwnd(hwnd, true)
                .map_err(|e| format!("CreateTargetForHwnd: {e}"))?;
            let dcomp_visual = dcomp_device
                .CreateVisual()
                .map_err(|e| format!("CreateVisual: {e}"))?;
            dcomp_visual
                .SetContent(&swap_chain)
                .map_err(|e| format!("SetContent: {e}"))?;
            dcomp_target
                .SetRoot(&dcomp_visual)
                .map_err(|e| format!("SetRoot: {e}"))?;
            dcomp_device
                .Commit()
                .map_err(|e| format!("DComp Commit: {e}"))?;

            let surface: IDXGISurface = swap_chain
                .GetBuffer(0)
                .map_err(|e| format!("SwapChain GetBuffer(0): {e}"))?;
            let bmp_props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi,
                dpiY: dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: ManuallyDrop::new(None),
            };
            let target_bmp = ctx
                .CreateBitmapFromDxgiSurface(&surface, Some(&bmp_props))
                .map_err(|e| format!("CreateBitmapFromDxgiSurface: {e}"))?;
            ctx.SetTarget(&target_bmp);
            ctx.SetDpi(dpi, dpi);
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);

            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory: {e}"))?;

            let font_bold = create_mono_format(&dwrite, 9.5, true)?;
            let font_small = create_mono_format(&dwrite, 8.5, false)?;
            let font_timer = create_mono_format(&dwrite, 11.0, true)?;

            let brush = ctx
                .CreateSolidColorBrush(&rgba(1.0, 1.0, 1.0, 1.0), None)
                .map_err(|e| format!("CreateSolidColorBrush: {e}"))?;

            Ok(Self {
                swap_chain,
                ctx,
                _dcomp_device: dcomp_device,
                _dcomp_target: dcomp_target,
                _dcomp_visual: dcomp_visual,
                font_bold,
                font_small,
                font_timer,
                brush,
            })
        }
    }

    unsafe fn draw_tx48_frame(&self, st: &Tx48State) {
        unsafe {
            self.ctx.BeginDraw();
            self.ctx.Clear(Some(&rgba(0.0, 0.0, 0.0, 0.0)));

            let x0 = SHADOW_PAD_DIP;
            let y0 = SHADOW_PAD_DIP;
            let w = CHASSIS_W_DIP;
            let h = CHASSIS_H_DIP;

            // 1. Soft layered ambient drop shadow (ensures floating physical depth on white Word/Docs pages)
            self.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            for i in (1..=4).rev() {
                let spread = i as f32 * 1.4;
                let alpha = 0.055 * (5 - i) as f32;
                self.brush.SetColor(&rgba(0.0, 0.0, 0.0, alpha));
                self.ctx.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect_f(
                            x0 - spread,
                            y0 - spread * 0.5 + 2.5,
                            x0 + w + spread,
                            y0 + h + spread + 2.5,
                        ),
                        radiusX: 5.0 + spread * 0.5,
                        radiusY: 5.0 + spread * 0.5,
                    },
                    &self.brush,
                );
            }

            // 2. Outer 1px Dark Ink Perimeter (`#050506`) + Main Obsidian CNC Body (`#131416`)
            self.brush.SetColor(&hex_rgb(0x050506, 1.0));
            self.ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect_f(x0 - 1.0, y0 - 1.0, x0 + w + 1.0, y0 + h + 1.0),
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                &self.brush,
            );

            self.brush.SetColor(&hex_rgb(0x131416, 1.0));
            self.ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect_f(x0, y0, x0 + w, y0 + h),
                    radiusX: 4.0,
                    radiusY: 4.0,
                },
                &self.brush,
            );

            // 3. Inner 1px Specular Anodized Chamfer (`rgba(255,255,255,0.14)`) — pops against #000000 dark IDEs!
            self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.14));
            self.ctx.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect_f(x0 + 0.5, y0 + 0.5, x0 + w - 0.5, y0 + h - 0.5),
                    radiusX: 3.5,
                    radiusY: 3.5,
                },
                &self.brush,
                1.0,
                None,
            );

            // Switch to razor-sharp ALIASED integer pixel snapping for the OLED well, matrix cells, and 1px rules!
            self.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);

            // 4. Recessed Smoked-Glass OLED Well (`74×42 px`)
            let well_x = x0 + 4.0;
            let well_y = y0 + 4.0;
            let well_w = 74.0;
            let well_h = 42.0;

            self.brush.SetColor(&hex_rgb(0x050608, 1.0));
            self.ctx.FillRectangle(
                &rect_f(well_x, well_y, well_x + well_w, well_y + well_h),
                &self.brush,
            );

            self.brush.SetColor(&hex_rgb(0x000000, 0.9));
            self.ctx.DrawRectangle(
                &rect_f(
                    well_x + 0.5,
                    well_y + 0.5,
                    well_x + well_w - 0.5,
                    well_y + well_h - 0.5,
                ),
                &self.brush,
                1.0,
                None,
            );
            // Bottom 1px smoked-glass rim catchlight
            self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.09));
            self.ctx.FillRectangle(
                &rect_f(
                    well_x + 1.0,
                    well_y + well_h - 1.0,
                    well_x + well_w - 1.0,
                    well_y + well_h,
                ),
                &self.brush,
            );

            // 5. Render `14×9` OLED Pixel Grid inside the Recessed Well
            let cell_pitch_x = 4.6_f32;
            let cell_pitch_y = 4.1_f32;
            let mx = well_x + 5.0;
            let my = well_y + 3.0;

            if st.sample_cell(0, 0) == CellPixel::EmeraldInvertBg {
                self.brush.SetColor(&hex_rgb(0x00E070, 1.0));
                self.ctx.FillRectangle(
                    &rect_f(
                        well_x + 1.0,
                        well_y + 1.0,
                        well_x + well_w - 1.0,
                        well_y + well_h - 1.0,
                    ),
                    &self.brush,
                );
            } else {
                for r in 0..MATRIX_ROWS {
                    for c in 0..MATRIX_COLS {
                        let px = (mx + c as f32 * cell_pitch_x).round();
                        let py = (my + r as f32 * cell_pitch_y).round();
                        match st.sample_cell(c, r) {
                            CellPixel::DimGrid => {
                                self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.07));
                                self.ctx.FillRectangle(
                                    &rect_f(px + 1.0, py + 1.0, px + 2.0, py + 2.0),
                                    &self.brush,
                                );
                            }
                            CellPixel::CoolWhite => {
                                self.brush.SetColor(&hex_rgb(0xF4F3EF, 1.0));
                                self.ctx.FillRectangle(
                                    &rect_f(px, py, px + 3.0, py + 3.0),
                                    &self.brush,
                                );
                            }
                            CellPixel::DitherWhite => {
                                self.brush.SetColor(&rgba(0.95, 0.95, 0.93, 0.48));
                                self.ctx.FillRectangle(
                                    &rect_f(px, py, px + 3.0, py + 3.0),
                                    &self.brush,
                                );
                            }
                            CellPixel::SignalVermilion => {
                                self.brush.SetColor(&hex_rgb(0xFF3B00, 1.0));
                                self.ctx.FillRectangle(
                                    &rect_f(px, py, px + 3.0, py + 3.0),
                                    &self.brush,
                                );
                            }
                            CellPixel::AmberVad => {
                                self.brush.SetColor(&hex_rgb(0xFFB800, 1.0));
                                self.ctx.FillRectangle(
                                    &rect_f(px, py, px + 3.0, py + 3.0),
                                    &self.brush,
                                );
                            }
                            CellPixel::DecodeCyan => {
                                self.brush.SetColor(&hex_rgb(0x00A8FF, 1.0));
                                self.ctx.FillRectangle(
                                    &rect_f(px, py, px + 3.0, py + 3.0),
                                    &self.brush,
                                );
                            }
                            CellPixel::EmeraldCommit | CellPixel::EmeraldInvertBg => {
                                self.brush.SetColor(&hex_rgb(0x00E070, 1.0));
                                self.ctx.FillRectangle(
                                    &rect_f(px, py, px + 3.0, py + 3.0),
                                    &self.brush,
                                );
                            }
                        }
                    }
                }
            }

            // 6. Vertical 1px Anodized Structural Divider + Right 3-Row Telemetry Compartment
            let div_x = well_x + well_w + 3.0;
            self.brush.SetColor(&hex_rgb(0x25272C, 1.0));
            self.ctx.FillRectangle(
                &rect_f(div_x, y0 + 4.0, div_x + 1.0, y0 + h - 4.0),
                &self.brush,
            );

            let tx_x = div_x + 5.0;

            // Row 1: Pin-hole Status LED + Status Label + [PTT / LCK] Mode Block
            let led_hex = match st.phase {
                Tx48Phase::Committing { .. } => 0x00E070,
                Tx48Phase::DecodingB4 | Tx48Phase::Downloading { .. } => 0x00A8FF,
                Tx48Phase::VadArmed => 0xFFB800,
                _ => 0xFF3B00,
            };
            self.brush.SetColor(&hex_rgb(led_hex, 1.0));
            self.ctx
                .FillRectangle(&rect_f(tx_x, y0 + 8.0, tx_x + 5.0, y0 + 13.0), &self.brush);

            self.draw_text(
                st.status_label(),
                &self.font_bold,
                rect_f(tx_x + 8.0, y0 + 4.0, x0 + w - 26.0, y0 + 17.0),
                hex_rgb(0xF4F5F7, 1.0),
            );

            // [PTT] Outlined vs [LCK] Solid #FF3B00 Inverted Hardware Block
            let badge_x = x0 + w - 25.0;
            let badge_y = y0 + 5.0;
            if st.locked_hands_free {
                self.brush.SetColor(&hex_rgb(0xFF3B00, 1.0));
                self.ctx.FillRectangle(
                    &rect_f(badge_x, badge_y, badge_x + 21.0, badge_y + 11.0),
                    &self.brush,
                );
                self.draw_text(
                    "LCK",
                    &self.font_small,
                    rect_f(badge_x + 2.5, badge_y - 0.5, badge_x + 22.0, badge_y + 12.0),
                    hex_rgb(0xFFFFFF, 1.0),
                );
            } else {
                self.brush.SetColor(&hex_rgb(0x3A3D45, 1.0));
                self.ctx.DrawRectangle(
                    &rect_f(badge_x + 0.5, badge_y + 0.5, badge_x + 20.5, badge_y + 10.5),
                    &self.brush,
                    1.0,
                    None,
                );
                self.draw_text(
                    "PTT",
                    &self.font_small,
                    rect_f(badge_x + 2.5, badge_y - 0.5, badge_x + 22.0, badge_y + 12.0),
                    hex_rgb(0x8A8F98, 1.0),
                );
            }

            // Horizontal 1px compartment rule
            self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.07));
            self.ctx.FillRectangle(
                &rect_f(tx_x - 2.0, y0 + 18.0, x0 + w - 4.0, y0 + 19.0),
                &self.brush,
            );

            // Row 2: Tabular Timecode (`00:06.4`) OR Emerald `+14W` Commit Word-Count Badge
            match st.phase {
                Tx48Phase::Committing { word_count } if word_count > 0 => {
                    let label = format!("+{word_count}W");
                    self.brush.SetColor(&hex_rgb(0x00E070, 1.0));
                    self.ctx.FillRectangle(
                        &rect_f(tx_x, y0 + 21.0, tx_x + 42.0, y0 + 33.0),
                        &self.brush,
                    );
                    self.draw_text(
                        &label,
                        &self.font_bold,
                        rect_f(tx_x + 4.0, y0 + 20.5, x0 + w - 4.0, y0 + 34.0),
                        hex_rgb(0x06140D, 1.0),
                    );
                }
                Tx48Phase::Downloading { percent } => {
                    let label = format!("{percent:3}%");
                    self.draw_text(
                        &label,
                        &self.font_timer,
                        rect_f(tx_x, y0 + 19.5, x0 + w - 4.0, y0 + 34.0),
                        hex_rgb(0x00A8FF, 1.0),
                    );
                }
                _ => {
                    let timer_str = st.formatted_timer();
                    let col = if st.phase == Tx48Phase::DecodingB4 {
                        hex_rgb(0x8A8F98, 1.0)
                    } else {
                        hex_rgb(0xF4F5F7, 1.0)
                    };
                    self.draw_text(
                        &timer_str,
                        &self.font_timer,
                        rect_f(tx_x, y0 + 19.5, x0 + w - 4.0, y0 + 34.0),
                        col,
                    );
                }
            }

            // Row 3: Language + Live Application Profile (`FR · CODE` in #00E070 vs `FR · TXT`)
            let lang_prefix = format!("{}·", st.lang_badge);
            self.draw_text(
                &lang_prefix,
                &self.font_small,
                rect_f(tx_x, y0 + 34.5, tx_x + 24.0, y0 + 47.0),
                hex_rgb(0x8A8F98, 1.0),
            );
            let prof_color = if st.app_profile == AppProfile::Code {
                hex_rgb(0x00E070, 1.0)
            } else {
                hex_rgb(0x8A8F98, 1.0)
            };
            let offset_x = tx_x + (lang_prefix.chars().count() as f32 * 5.3);
            self.draw_text(
                st.app_profile.telemetry_tag(),
                &self.font_small,
                rect_f(offset_x, y0 + 34.5, x0 + w - 3.0, y0 + 47.0),
                prof_color,
            );

            let _ = self.ctx.EndDraw(None, None);
        }
    }

    unsafe fn draw_text(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        bounds: D2D_RECT_F,
        color: D2D1_COLOR_F,
    ) {
        unsafe {
            let wide: Vec<u16> = text.encode_utf16().collect();
            self.brush.SetColor(&color);
            self.ctx.DrawText(
                &wide,
                format,
                &bounds,
                &self.brush,
                Default::default(),
                Default::default(),
            );
        }
    }
}

unsafe fn create_mono_format(
    dwrite: &IDWriteFactory,
    size: f32,
    bold: bool,
) -> Result<IDWriteTextFormat, String> {
    let weight = if bold {
        DWRITE_FONT_WEIGHT_BOLD
    } else {
        DWRITE_FONT_WEIGHT_REGULAR
    };
    unsafe {
        dwrite
            .CreateTextFormat(
                w!("Cascadia Mono"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("fr-FR"),
            )
            .or_else(|_| {
                dwrite.CreateTextFormat(
                    w!("Consolas"),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("fr-FR"),
                )
            })
            .map_err(|e| format!("CreateTextFormat failed: {e}"))
    }
}

#[inline]
const fn rect_f(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

#[inline]
const fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

#[inline]
fn hex_rgb(hex: u32, a: f32) -> D2D1_COLOR_F {
    let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
    let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
    let b = (hex & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r, g, b, a }
}

#[allow(dead_code)]
const fn pt_f(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            // NEVER steal keyboard focus from the active editor, even during Alt+Drag or Alt+Click!
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_NCHITTEST => {
                // Click-through (`HTTRANSPARENT`) by default; interactive (`HTCLIENT`) ONLY while `Alt` is held!
                let alt_held = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
                let dragging = OVERLAY_MOUSE
                    .get()
                    .and_then(|m| m.lock().ok().map(|s| s.dragging))
                    .unwrap_or(false);
                if alt_held || dragging {
                    LRESULT(HTCLIENT as isize)
                } else {
                    LRESULT(HTTRANSPARENT as isize)
                }
            }
            WM_LBUTTONDOWN => {
                if let Some(mutex) = OVERLAY_MOUSE.get()
                    && let Ok(mut st) = mutex.lock()
                {
                    let mut cursor = POINT::default();
                    let mut rect = RECT::default();
                    let _ = GetCursorPos(&mut cursor);
                    let _ = GetWindowRect(hwnd, &mut rect);

                    let local_x = (cursor.x - rect.left) as f32 / st.dpi_scale.max(1.0);
                    let local_y = (cursor.y - rect.top) as f32 / st.dpi_scale.max(1.0);

                    // Check if user Alt+Clicked the bottom-right `FR · CODE/TXT` row to hot-swap language!
                    if local_x >= SHADOW_PAD_DIP + 80.0 && local_y >= SHADOW_PAD_DIP + 33.0 {
                        let _ = st.ui_tx.send(OverlayUiEvent::AltClickedLanguageBadge);
                        return LRESULT(0);
                    }

                    st.dragging = true;
                    st.drag_offset_x = cursor.x - rect.left;
                    st.drag_offset_y = cursor.y - rect.top;
                    let _ = SetCapture(hwnd);
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                if let Some(mutex) = OVERLAY_MOUSE.get()
                    && let Ok(st) = mutex.lock()
                    && st.dragging
                {
                    let mut cursor = POINT::default();
                    if GetCursorPos(&mut cursor).is_ok() {
                        let nx = cursor.x - st.drag_offset_x;
                        let ny = cursor.y - st.drag_offset_y;
                        let _ = SetWindowPos(
                            hwnd,
                            None,
                            nx,
                            ny,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                        );
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                if let Some(mutex) = OVERLAY_MOUSE.get()
                    && let Ok(mut st) = mutex.lock()
                    && st.dragging
                {
                    st.dragging = false;
                    let _ = ReleaseCapture();
                    let mut rect = RECT::default();
                    if GetWindowRect(hwnd, &mut rect).is_ok() {
                        let _ = st.ui_tx.send(OverlayUiEvent::DraggedTo {
                            x: rect.left,
                            y: rect.top,
                        });
                    }
                }
                LRESULT(0)
            }
            WM_DESTROY => LRESULT(0),
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}
