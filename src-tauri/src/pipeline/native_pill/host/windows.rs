//! The pill's window on Windows: a layered window that takes its picture straight from
//! memory. It has a thread of its own, so nothing else in Verenu can make the pill stutter.
use super::{frame, pointer, read_inbox, send, timer_fired, Message, Pointer, HEIGHT, SCALE, WIDTH};
use crate::pipeline::native_pill::pill::Pill;
use crate::pipeline::native_pill::raster::{Area, Canvas};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WAIT_FAILED, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindowLongPtrW, LoadCursorW, MsgWaitForMultipleObjectsEx, PeekMessageW,
    RegisterClassExW, SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage, UpdateLayeredWindowIndirect,
    GWL_EXSTYLE, HTCLIENT, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT,
    SPI_GETCLIENTAREAANIMATION, SPI_SETWORKAREA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, ULW_ALPHA, UPDATELAYEREDWINDOWINFO, USER_DEFAULT_SCREEN_DPI, WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_NCHITTEST, WM_SETTINGCHANGE, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

#[path = "windows_speech.rs"]
mod speech;

use speech::Speech;

const CLASS: PCWSTR = w!("VerenuPill");
/// For a system that does not say when the screen refreshes.
const USUAL_FRAME: Duration = Duration::from_millis(16);
/// No screen is faster than this.
const SHORTEST_FRAME: Duration = Duration::from_millis(2);

thread_local! {
    static TICKING: Cell<bool> = const { Cell::new(false) };
    static DUE: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The pointer is over the window, and Windows will say when it leaves.
    static OVER: Cell<bool> = const { Cell::new(false) };
}

/* ---------- the thread ---------- */

/// Has `read_inbox` called on the pill's thread, which starts with the first call.
pub(super) fn wake() {
    static BELL: OnceLock<Option<usize>> = OnceLock::new();
    let bell = BELL.get_or_init(|| {
        let bell = unsafe { CreateEventW(None, false, false, None) }.ok()?.0 as usize;
        std::thread::Builder::new().name("pill".into()).spawn(move || live(HANDLE(bell as *mut _))).ok()?;
        Some(bell)
    });
    match bell {
        Some(bell) => unsafe { SetEvent(HANDLE(*bell as *mut _)) }.unwrap_or_else(|error| log::warn!("could not wake the pill: {error}")),
        // Without its thread nobody else would ever look.
        None => super::refuse("the pill has no thread"),
    }
}

fn live(bell: HANDLE) {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // For what screen readers are told.
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    let mut last = Instant::now();
    loop {
        read_inbox();
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if DUE.get().is_some_and(|due| due <= Instant::now()) {
            DUE.set(None);
            timer_fired();
        }
        if TICKING.get() {
            if frame() {
                wait_for_refresh(last);
                last = Instant::now();
            } else {
                TICKING.set(false);
            }
            continue;
        }
        let wait = DUE.get().map_or(u32::MAX, |due| due.saturating_duration_since(Instant::now()).as_millis() as u32 + 1);
        if unsafe { MsgWaitForMultipleObjectsEx(Some(&[bell]), wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE) } == WAIT_FAILED {
            std::thread::sleep(USUAL_FRAME);
        }
    }
}

fn wait_for_refresh(last: Instant) {
    if unsafe { DwmFlush() }.is_err() {
        std::thread::sleep(USUAL_FRAME.saturating_sub(last.elapsed()));
    } else if last.elapsed() < SHORTEST_FRAME {
        // It returns at once while the screen is off.
        std::thread::sleep(USUAL_FRAME);
    }
}

/* ---------- what the system prefers ---------- */

/// "Animation effects", which browsers pass on as `prefers-reduced-motion`.
pub(super) fn is_reduced() -> bool {
    let mut animates = windows::core::BOOL(1);
    let asked = unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut animates).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0))
    };
    asked.is_ok() && !animates.as_bool()
}

pub(crate) fn system_is_dark() -> bool {
    let (mut light, mut size) = (1_u32, 4_u32);
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && light == 0
}

/// Windows announces every setting this way, and rarely says which one.
fn settings_changed() {
    static DARK: AtomicBool = AtomicBool::new(false);
    static KNOWN: AtomicBool = AtomicBool::new(false);
    let dark = system_is_dark();
    if DARK.swap(dark, Ordering::Relaxed) != dark || !KNOWN.swap(true, Ordering::Relaxed) {
        send(Message::Theme);
    }
    send(Message::Motion);
}

/* ---------- the window ---------- */

#[derive(Clone, Copy)]
pub(super) struct Shell(HWND);

impl Shell {
    pub(super) fn show(&self) {
        // Another window can have come on top since the last time.
        unsafe {
            let _ = ShowWindow(self.0, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(self.0, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    pub(super) fn hide(&self) {
        let _ = unsafe { ShowWindow(self.0, SW_HIDE) };
    }

    pub(super) fn place(&self, [x, y]: [i32; 2]) {
        let _ = unsafe { SetWindowPos(self.0, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
    }

    pub(super) fn take_clicks(&self, on: bool) {
        unsafe {
            let style = GetWindowLongPtrW(self.0, GWL_EXSTYLE);
            let through = WS_EX_TRANSPARENT.0 as isize;
            SetWindowLongPtrW(self.0, GWL_EXSTYLE, if on { style & !through } else { style | through });
        }
    }
}

pub(super) struct Surface {
    window: HWND,
    speaks: Speech,
    /// Only while the pill is on screen.
    picture: Option<Picture>,
}

impl Surface {
    pub(super) fn open() -> Result<Self, String> {
        let window = unsafe {
            let program = GetModuleHandleW(None).map_err(|error| error.to_string())?.into();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(handle),
                hInstance: program,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: CLASS,
                ..WNDCLASSEXW::default()
            };
            // It is still there if the pill was open before.
            RegisterClassExW(&class);
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                CLASS,
                w!("Verenu Dictation Pill"),
                WS_POPUP,
                0,
                0,
                WIDTH,
                HEIGHT,
                None,
                None,
                Some(program),
                None,
            )
            .map_err(|error| error.to_string())?
        };
        settings_changed();
        Ok(Self { window, speaks: Speech::new(window), picture: None })
    }

    pub(super) fn close(self) {
        TICKING.set(false);
        DUE.set(None);
        drop(self.picture);
        let _ = unsafe { DestroyWindow(self.window) };
    }

    pub(super) fn shell(&self) -> Shell {
        Shell(self.window)
    }

    /// How many pixels one unit of the canvas has. Its place says so, before Windows does.
    pub(super) fn scale(&self) -> f64 {
        f64::from_bits(SCALE.load(Ordering::Relaxed)).max(1.0)
    }

    /// Calls `timer_fired` after this long, instead of whenever it was asked to before.
    pub(super) fn set_timer(&mut self, wait: Option<Duration>) {
        DUE.set(wait.map(|wait| Instant::now() + wait));
    }

    /// Calls `frame` once for every screen refresh for as long as it says so.
    pub(super) fn start_ticking(&mut self) {
        TICKING.set(true);
    }

    /// Shows this part of the canvas, given in pixels.
    pub(super) fn present(&mut self, canvas: &Canvas, changed: Area) {
        let size = SIZE { cx: canvas.width as i32, cy: canvas.height as i32 };
        let known = self.picture.as_ref().is_some_and(|picture| picture.size == size);
        if !known {
            self.picture = Picture::new(size);
        }
        let Some(picture) = &mut self.picture else { return };
        let row = canvas.width * 4;
        let (top, bottom) = if known { (changed.top as usize * row, changed.bottom as usize * row) } else { (0, canvas.pixels.len()) };
        picture.pixels()[top..bottom].copy_from_slice(&canvas.pixels[top..bottom]);
        let Area { left, top, right, bottom } = changed;
        let part = RECT { left, top, right, bottom };
        let (whole, blend) = (POINT::default(), BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..BLENDFUNCTION::default()
        });
        let update = UPDATELAYEREDWINDOWINFO {
            cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
            psize: &size,
            hdcSrc: picture.context,
            pptSrc: &whole,
            crKey: COLORREF(0),
            pblend: &blend,
            dwFlags: ULW_ALPHA,
            prcDirty: if known { &part } else { std::ptr::null() },
            ..UPDATELAYEREDWINDOWINFO::default()
        };
        if let Err(error) = unsafe { UpdateLayeredWindowIndirect(self.window, &update) }.ok() {
            // Windows still has an older picture, so it needs all of the next one.
            self.picture = None;
            // Every frame would say so.
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                log::warn!("Windows did not take the picture of the pill: {error}");
            }
        }
    }

    /// The window is hidden. Its last picture was an empty one.
    pub(super) fn forget_picture(&mut self) {
        self.picture = None;
    }

    pub(super) fn follow(&mut self, pill: &Pill) {
        self.speaks.follow(pill, self.scale());
    }

    pub(super) fn say(&mut self, text: &str) {
        self.speaks.say(text);
    }
}

/// Memory that both the pill and Windows can see.
struct Picture {
    size: SIZE,
    context: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    start: *mut u8,
}

impl Picture {
    fn new(size: SIZE) -> Option<Self> {
        let layout = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                // Negative, because the first row is the top one.
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        unsafe {
            let context = CreateCompatibleDC(None);
            let mut start = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(Some(context), &layout, DIB_RGB_COLORS, &mut start, None, 0) else {
                let _ = DeleteDC(context);
                return None;
            };
            let before = SelectObject(context, bitmap.into());
            Some(Self { size, context, bitmap, before, start: start.cast() })
        }
    }

    fn pixels(&mut self) -> &mut [u8] {
        // Windows made it this large, and only reads it while it is told to.
        unsafe { std::slice::from_raw_parts_mut(self.start, self.size.cx as usize * self.size.cy as usize * 4) }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.context, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.context);
        }
    }
}

/// Where the pointer is, in units of the canvas.
fn spot(at: LPARAM) -> [f64; 2] {
    let scale = f64::from_bits(SCALE.load(Ordering::Relaxed)).max(1.0);
    [at.0 as i16, (at.0 >> 16) as i16].map(|at| f64::from(at) / scale)
}

unsafe extern "system" fn handle(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    match message {
        // A click must not take the keyboard from the app that is typed in.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        // Closing it from outside would leave Verenu without a pill, and its place says how large it is.
        WM_CLOSE => return LRESULT(0),
        WM_DPICHANGED => {
            // Verenu brought it to this monitor and knows, unless the monitor itself changed.
            let scale = f64::from(wide.0 as u16) / f64::from(USER_DEFAULT_SCREEN_DPI);
            if scale.to_bits() != SCALE.load(Ordering::Relaxed) {
                send(Message::Screens);
            }
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => send(Message::Screens),
        // The taskbar moved or changed its size.
        WM_SETTINGCHANGE if wide.0 as u32 == SPI_SETWORKAREA.0 => send(Message::Screens),
        WM_MOUSEMOVE => {
            if OVER.replace(true) {
                pointer(Pointer::Moved(spot(long)));
            } else {
                let mut wish = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut wish);
                pointer(Pointer::Entered(spot(long)));
            }
        }
        WM_MOUSELEAVE => {
            OVER.set(false);
            pointer(Pointer::Left);
        }
        WM_LBUTTONDOWN => {
            SetCapture(window);
            pointer(Pointer::Pressed(spot(long)));
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            pointer(Pointer::Released(spot(long)));
        }
        WM_SETTINGCHANGE => settings_changed(),
        _ => {}
    }
    DefWindowProcW(window, message, wide, long)
}
