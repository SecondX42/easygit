//! Минимальные FFI-объявления Win32 / GDI / GDI+.
//! Внешних крейтов нет: всё, что нужно, объявлено здесь вручную.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals, dead_code)]

use std::ffi::c_void;

macro_rules! handle {
    ($name:ident) => {
        #[repr(transparent)]
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
        pub struct $name(pub isize);
        unsafe impl Send for $name {}
        impl $name {
            pub const NULL: $name = $name(0);
            pub fn is_null(self) -> bool {
                self.0 == 0
            }
        }
    };
}

handle!(HWND);
handle!(HDC);
handle!(HINSTANCE);
handle!(HMODULE);
handle!(HMENU);
handle!(HICON);
handle!(HCURSOR);
handle!(HBRUSH);
handle!(HFONT);
handle!(HBITMAP);
handle!(HGDIOBJ);
handle!(HDROP);

pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type UINT = u32;
pub type DWORD = u32;
pub type BOOL = i32;
pub type LONG = i32;
pub type ATOM = u16;
pub type LPCWSTR = *const u16;
pub type LPWSTR = *mut u16;
pub type LPVOID = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct POINT {
    pub x: LONG,
    pub y: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct RECT {
    pub left: LONG,
    pub top: LONG,
    pub right: LONG,
    pub bottom: LONG,
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
}

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: UINT,
    pub style: UINT,
    pub lpfnWndProc: WNDPROC,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: LPCWSTR,
    pub lpszClassName: LPCWSTR,
    pub hIconSm: HICON,
}

pub type WNDPROC = extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT;

#[repr(C)]
#[derive(Default)]
pub struct PAINTSTRUCT {
    pub hdc: HDC,
    pub fErase: BOOL,
    pub rcPaint: RECT,
    pub fRestore: BOOL,
    pub fIncUpdate: BOOL,
    pub rgbReserved: [u8; 32],
}

#[repr(C)]
#[derive(Default)]
pub struct TRACKMOUSEEVENT {
    pub cbSize: DWORD,
    pub dwFlags: DWORD,
    pub hwndTrack: HWND,
    pub dwHoverTime: DWORD,
}

#[repr(C)]
#[derive(Default)]
pub struct MINMAXINFO {
    pub ptReserved: POINT,
    pub ptMaxSize: POINT,
    pub ptMaxPosition: POINT,
    pub ptMinTrackSize: POINT,
    pub ptMaxTrackSize: POINT,
}

#[repr(C)]
#[derive(Default)]
pub struct FILETIME {
    pub dwLowDateTime: DWORD,
    pub dwHighDateTime: DWORD,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct SYSTEMTIME {
    pub wYear: u16,
    pub wMonth: u16,
    pub wDayOfWeek: u16,
    pub wDay: u16,
    pub wHour: u16,
    pub wMinute: u16,
    pub wSecond: u16,
    pub wMilliseconds: u16,
}

#[repr(C)]
pub struct BROWSEINFOW {
    pub hwndOwner: HWND,
    pub pidlRoot: *mut c_void,
    pub pszDisplayName: LPWSTR,
    pub lpszTitle: LPCWSTR,
    pub ulFlags: UINT,
    pub lpfn: *mut c_void,
    pub lParam: LPARAM,
    pub iImage: i32,
}

#[repr(C)]
pub struct ICONINFO {
    pub fIcon: BOOL,
    pub xHotspot: DWORD,
    pub yHotspot: DWORD,
    pub hbmMask: HBITMAP,
    pub hbmColor: HBITMAP,
}

#[repr(C)]
#[derive(Default)]
pub struct BITMAPINFOHEADER {
    pub biSize: u32,
    pub biWidth: i32,
    pub biHeight: i32,
    pub biPlanes: u16,
    pub biBitCount: u16,
    pub biCompression: u32,
    pub biSizeImage: u32,
    pub biXPelsPerMeter: i32,
    pub biYPelsPerMeter: i32,
    pub biClrUsed: u32,
    pub biClrImportant: u32,
}

#[repr(C)]
#[derive(Default)]
pub struct BITMAPINFO {
    pub bmiHeader: BITMAPINFOHEADER,
    pub bmiColors: [u32; 3],
}

// ---- Сообщения ----
pub const WM_NULL: UINT = 0x0000;
pub const WM_CREATE: UINT = 0x0001;
pub const WM_DESTROY: UINT = 0x0002;
pub const WM_SIZE: UINT = 0x0005;
pub const WM_PAINT: UINT = 0x000F;
pub const WM_CLOSE: UINT = 0x0010;
pub const WM_ERASEBKGND: UINT = 0x0014;
pub const WM_SETCURSOR: UINT = 0x0020;
pub const WM_GETMINMAXINFO: UINT = 0x0024;
pub const WM_NCCALCSIZE: UINT = 0x0083;
pub const WM_NCHITTEST: UINT = 0x0084;
pub const WM_KEYDOWN: UINT = 0x0100;
pub const WM_KEYUP: UINT = 0x0101;
pub const WM_CHAR: UINT = 0x0102;
pub const WM_MOUSEMOVE: UINT = 0x0200;
pub const WM_LBUTTONDOWN: UINT = 0x0201;
pub const WM_LBUTTONUP: UINT = 0x0202;
pub const WM_LBUTTONDBLCLK: UINT = 0x0203;
pub const WM_RBUTTONUP: UINT = 0x0205;
pub const WM_MOUSEWHEEL: UINT = 0x020A;
pub const WM_MOUSEHWHEEL: UINT = 0x020E;
pub const WM_CONTEXTMENU: UINT = 0x007B;
pub const WM_TIMER: UINT = 0x0113;
pub const WM_MOUSELEAVE: UINT = 0x02A3;
pub const WM_DPICHANGED: UINT = 0x02E0;
pub const WM_DROPFILES: UINT = 0x0233;
pub const WM_APP: UINT = 0x8000;

// ---- Окно ----
pub const CS_HREDRAW: UINT = 0x0002;
pub const CS_VREDRAW: UINT = 0x0001;
pub const CS_DBLCLKS: UINT = 0x0008;
pub const WS_OVERLAPPEDWINDOW: UINT = 0x00CF_0000;
pub const CW_USEDEFAULT: i32 = 0x8000_0000u32 as i32;
pub const SW_SHOW: i32 = 5;
pub const SW_MINIMIZE: i32 = 6;
pub const SW_MAXIMIZE: i32 = 3;
pub const SW_RESTORE: i32 = 9;
pub const GWLP_USERDATA: i32 = -21;
pub const GWL_STYLE: i32 = -16;
pub const SM_CXSCREEN: i32 = 0;
pub const SM_CYSCREEN: i32 = 1;
pub const SM_CXSIZEFRAME: i32 = 32;
pub const SM_CYSIZEFRAME: i32 = 33;
pub const SM_CXPADDEDBORDER: i32 = 92;
pub const TME_LEAVE: DWORD = 2;

// ---- Попадание в неклиентскую область ----
pub const HTCLIENT: LRESULT = 1;
pub const HTCAPTION: LRESULT = 2;
pub const HTLEFT: LRESULT = 10;
pub const HTRIGHT: LRESULT = 11;
pub const HTTOP: LRESULT = 12;
pub const HTTOPLEFT: LRESULT = 13;
pub const HTTOPRIGHT: LRESULT = 14;
pub const HTBOTTOM: LRESULT = 15;
pub const HTBOTTOMLEFT: LRESULT = 16;
pub const HTBOTTOMRIGHT: LRESULT = 17;

// ---- DWM ----
pub const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
pub const DWMWA_BORDER_COLOR: u32 = 34;
pub const DWMWCP_ROUND: i32 = 2;

// ---- Клавиши ----
pub const VK_SHIFT: usize = 0x10;
pub const VK_CONTROL: usize = 0x11;
pub const VK_RETURN: usize = 0x0D;
pub const VK_A: usize = 0x41;
pub const VK_C: usize = 0x43;
pub const VK_F: usize = 0x46;
pub const VK_V: usize = 0x56;
pub const VK_X: usize = 0x58;
pub const VK_HOME: usize = 0x24;
pub const VK_END: usize = 0x23;
pub const VK_LEFT: usize = 0x25;
pub const VK_RIGHT: usize = 0x27;
pub const VK_DELETE: usize = 0x2E;
pub const VK_UP: usize = 0x26;
pub const VK_DOWN: usize = 0x28;
pub const VK_PRIOR: usize = 0x21;
pub const VK_NEXT: usize = 0x22;
pub const VK_F3: usize = 0x72;
pub const VK_F5: usize = 0x74;
pub const VK_ESCAPE: usize = 0x1B;

// ---- Состояние клавиш в WM_MOUSEWHEEL ----
pub const MK_SHIFT: usize = 0x0004;

// ---- Курсоры ----
pub const IDC_ARROW: usize = 32512;
pub const IDC_HAND: usize = 32649;
pub const IDC_SIZEWE: usize = 32644;
pub const IDC_SIZENS: usize = 32645;

// ---- GDI ----
pub const TRANSPARENT: i32 = 1;
pub const SRCCOPY: u32 = 0x00CC_0020;

// ---- Буфер обмена ----
pub const CF_UNICODETEXT: UINT = 13;
pub const GMEM_MOVEABLE: UINT = 0x0002;

// ---- Контекстное меню ----
pub const MF_STRING: UINT = 0x0000;
pub const MF_GRAYED: UINT = 0x0001;
pub const MF_SEPARATOR: UINT = 0x0800;
pub const TPM_RETURNCMD: UINT = 0x0100;
pub const TPM_RIGHTBUTTON: UINT = 0x0002;

// ---- GDI+ ----
pub const SMOOTHING_ANTIALIAS: i32 = 4;
pub const PIXELOFFSET_HALF: i32 = 4;
pub const FLUSH_SYNC: i32 = 1; // FlushIntentionSync
pub const UNIT_PIXEL: i32 = 2;
pub const PIXELFORMAT_32BPP_ARGB: i32 = 0x0026_200A;
pub const IMAGE_LOCK_READ: u32 = 1; // ImageLockModeRead
pub const INTERPOLATION_HQ_BICUBIC: i32 = 7;

#[repr(C)]
pub struct GdiplusStartupInput {
    pub GdiplusVersion: u32,
    pub DebugEventCallback: *const c_void,
    pub SuppressBackgroundThread: BOOL,
    pub SuppressExternalCodecs: BOOL,
}

/// GDI+ `Rect` (INT x4) — область для `GdipBitmapLockBits`.
#[repr(C)]
#[derive(Default)]
pub struct GpRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// GDI+ `BitmapData` — результат `GdipBitmapLockBits`.
#[repr(C)]
pub struct BitmapData {
    pub width: u32,
    pub height: u32,
    pub stride: i32,
    pub pixel_format: i32,
    pub scan0: *mut u8,
    pub reserved: usize,
}

impl Default for BitmapData {
    fn default() -> BitmapData {
        BitmapData {
            width: 0,
            height: 0,
            stride: 0,
            pixel_format: 0,
            scan0: std::ptr::null_mut(),
            reserved: 0,
        }
    }
}

/// GDI+ `PropertyItem` — метаданные изображения (задержки кадров GIF и т.п.).
#[repr(C)]
pub struct PropertyItem {
    pub id: u32,
    pub length: u32,
    pub type_: u16,
    pub value: *mut c_void,
}

/// PropertyTagFrameDelay: массив задержек кадров в 1/100 секунды.
pub const PROP_TAG_FRAME_DELAY: u32 = 0x5100;

// ---- WIC (Windows Imaging Component) ----

/// GUID в раскладке COM: те же 16 байт, что и у `DEFINE_GUID`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GUID {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

/// Классическая фабрика WIC (доступна начиная с Vista).
pub const CLSID_WICImagingFactory: GUID = GUID {
    data1: 0xCACA_F262,
    data2: 0x9370,
    data3: 0x4615,
    data4: [0xA1, 0x3B, 0x9F, 0x55, 0x39, 0xDA, 0x4C, 0x0A],
};

pub const IID_IWICImagingFactory: GUID = GUID {
    data1: 0xEC5E_C8A9,
    data2: 0xC395,
    data3: 0x4314,
    data4: [0x9C, 0x77, 0x54, 0xD7, 0xA9, 0x35, 0xFF, 0x70],
};

/// 32bpp BGRA — формат, в котором работает `git::scale_bgra`.
pub const GUID_WICPixelFormat32bppBGRA: GUID = GUID {
    data1: 0x6FDD_C324,
    data2: 0x4E03,
    data3: 0x4BFE,
    data4: [0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x0F],
};

pub const WIC_DECODE_METADATA_CACHE_ON_LOAD: u32 = 0x1;
pub const WIC_BITMAP_DITHER_NONE: u32 = 0;
pub const WIC_BITMAP_PALETTE_CUSTOM: u32 = 0;

/// Прямоугольник WIC; `null` вместо него означает всё изображение.
#[repr(C)]
#[derive(Default)]
pub struct WICRect {
    pub X: i32,
    pub Y: i32,
    pub Width: i32,
    pub Height: i32,
}

// ---- COM ----
pub const S_OK: i32 = 0;
pub const S_FALSE: i32 = 1;
pub const CLSCTX_INPROC_SERVER: u32 = 0x1;
pub const COINIT_MULTITHREADED: u32 = 0x0;

#[link(name = "user32")]
extern "system" {
    pub fn RegisterClassExW(lpWndClass: *const WNDCLASSEXW) -> ATOM;
    pub fn CreateWindowExW(
        dwExStyle: DWORD,
        lpClassName: LPCWSTR,
        lpWindowName: LPCWSTR,
        dwStyle: DWORD,
        X: i32,
        Y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: HWND,
        hMenu: HMENU,
        hInstance: HINSTANCE,
        lpParam: LPVOID,
    ) -> HWND;
    pub fn DefWindowProcW(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT;
    pub fn ShowWindow(hwnd: HWND, cmd: i32) -> BOOL;
    pub fn IsZoomed(hwnd: HWND) -> BOOL;
    pub fn UpdateWindow(hwnd: HWND) -> BOOL;
    pub fn GetMessageW(msg: *mut MSG, hwnd: HWND, min: UINT, max: UINT) -> BOOL;
    pub fn TranslateMessage(msg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(msg: *const MSG) -> LRESULT;
    pub fn PostQuitMessage(code: i32);
    pub fn PostMessageW(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> BOOL;
    pub fn DestroyWindow(hwnd: HWND) -> BOOL;
    pub fn BeginPaint(hwnd: HWND, ps: *mut PAINTSTRUCT) -> HDC;
    pub fn EndPaint(hwnd: HWND, ps: *const PAINTSTRUCT) -> BOOL;
    pub fn GetClientRect(hwnd: HWND, r: *mut RECT) -> BOOL;
    pub fn GetWindowRect(hwnd: HWND, r: *mut RECT) -> BOOL;
    pub fn InvalidateRect(hwnd: HWND, r: *const RECT, erase: BOOL) -> BOOL;
    pub fn LoadCursorW(inst: HINSTANCE, name: LPCWSTR) -> HCURSOR;
    pub fn SetCursor(cur: HCURSOR) -> HCURSOR;
    pub fn SetTimer(hwnd: HWND, id: usize, ms: UINT, f: *const c_void) -> usize;
    pub fn KillTimer(hwnd: HWND, id: usize) -> BOOL;
    pub fn MessageBoxW(hwnd: HWND, text: LPCWSTR, caption: LPCWSTR, flags: UINT) -> i32;
    pub fn AdjustWindowRectEx(r: *mut RECT, style: DWORD, menu: BOOL, exstyle: DWORD) -> BOOL;
    pub fn GetSystemMetrics(idx: i32) -> i32;
    pub fn GetSystemMetricsForDpi(idx: i32, dpi: u32) -> i32;
    pub fn SetWindowPos(
        hwnd: HWND,
        after: HWND,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: UINT,
    ) -> BOOL;
    pub fn GetCursorPos(p: *mut POINT) -> BOOL;
    pub fn ScreenToClient(hwnd: HWND, p: *mut POINT) -> BOOL;
    pub fn ClientToScreen(hwnd: HWND, p: *mut POINT) -> BOOL;
    pub fn SetCapture(hwnd: HWND) -> HWND;
    pub fn ReleaseCapture() -> BOOL;
    pub fn GetDpiForWindow(hwnd: HWND) -> u32;
    pub fn SetFocus(hwnd: HWND) -> HWND;
    pub fn SetForegroundWindow(hwnd: HWND) -> BOOL;
    pub fn SetWindowTextW(hwnd: HWND, text: LPCWSTR) -> BOOL;
    pub fn TrackMouseEvent(t: *mut TRACKMOUSEEVENT) -> BOOL;
    pub fn OpenClipboard(hwnd: HWND) -> BOOL;
    pub fn EmptyClipboard() -> BOOL;
    pub fn SetClipboardData(fmt: UINT, mem: isize) -> isize;
    pub fn GetClipboardData(fmt: UINT) -> isize;
    pub fn CloseClipboard() -> BOOL;
    pub fn GetKeyState(vk: i32) -> i16;
    pub fn CreatePopupMenu() -> HMENU;
    pub fn AppendMenuW(menu: HMENU, flags: UINT, id: usize, text: LPCWSTR) -> BOOL;
    pub fn DestroyMenu(menu: HMENU) -> BOOL;
    pub fn TrackPopupMenu(
        menu: HMENU,
        flags: UINT,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: HWND,
        rect: *const RECT,
    ) -> i32;
    pub fn SetProcessDpiAwarenessContext(ctx: isize) -> BOOL;
    pub fn SetProcessDPIAware() -> BOOL;
    pub fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
    pub fn SetWindowLongPtrW(hwnd: HWND, index: i32, value: isize) -> isize;
    pub fn SendMessageW(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT;
    pub fn CreateIconIndirect(info: *const ICONINFO) -> HICON;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(name: LPCWSTR) -> HINSTANCE;
    pub fn GetTickCount64() -> u64;
    pub fn GlobalAlloc(flags: UINT, bytes: usize) -> isize;
    pub fn GlobalLock(mem: isize) -> *mut c_void;
    pub fn GlobalUnlock(mem: isize) -> BOOL;
    pub fn GlobalFree(mem: isize) -> isize;
    pub fn SystemTimeToTzSpecificLocalTime(
        tz: *const c_void,
        utc: *const SYSTEMTIME,
        local: *mut SYSTEMTIME,
    ) -> BOOL;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateCompatibleDC(hdc: HDC) -> HDC;
    pub fn CreateCompatibleBitmap(hdc: HDC, w: i32, h: i32) -> HBITMAP;
    pub fn CreateBitmap(w: i32, h: i32, planes: UINT, bits: UINT, data: *const c_void) -> HBITMAP;
    pub fn CreateDIBSection(
        hdc: HDC,
        bmi: *const c_void,
        usage: UINT,
        bits: *mut *mut c_void,
        section: isize,
        offset: DWORD,
    ) -> HBITMAP;
    pub fn SelectObject(hdc: HDC, obj: HGDIOBJ) -> HGDIOBJ;
    pub fn DeleteObject(obj: HGDIOBJ) -> BOOL;
    pub fn DeleteDC(hdc: HDC) -> BOOL;
    pub fn BitBlt(dst: HDC, x: i32, y: i32, w: i32, h: i32, src: HDC, sx: i32, sy: i32, rop: u32) -> BOOL;
    pub fn FillRect(hdc: HDC, r: *const RECT, brush: HBRUSH) -> i32;
    pub fn CreateSolidBrush(c: u32) -> HBRUSH;
    pub fn SetTextColor(hdc: HDC, c: u32) -> u32;
    pub fn SetBkMode(hdc: HDC, mode: i32) -> i32;
    pub fn CreateFontW(
        height: i32,
        width: i32,
        esc: i32,
        orient: i32,
        weight: i32,
        italic: DWORD,
        underline: DWORD,
        strike: DWORD,
        charset: DWORD,
        outprec: DWORD,
        clipprec: DWORD,
        quality: DWORD,
        pitch: DWORD,
        face: LPCWSTR,
    ) -> HFONT;
    pub fn DrawTextW(hdc: HDC, text: LPCWSTR, len: i32, r: *mut RECT, flags: UINT) -> i32;
    pub fn SaveDC(hdc: HDC) -> i32;
    pub fn RestoreDC(hdc: HDC, saved: i32) -> BOOL;
    pub fn IntersectClipRect(hdc: HDC, l: i32, t: i32, r: i32, b: i32) -> i32;
}

#[link(name = "gdiplus")]
extern "system" {
    pub fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut c_void) -> i32;
    pub fn GdiplusShutdown(token: usize);
    pub fn GdipCreateFromHDC(hdc: HDC, g: *mut *mut c_void) -> i32;
    pub fn GdipDeleteGraphics(g: *mut c_void) -> i32;
    pub fn GdipSetSmoothingMode(g: *mut c_void, mode: i32) -> i32;
    pub fn GdipSetPixelOffsetMode(g: *mut c_void, mode: i32) -> i32;
    pub fn GdipFlush(g: *mut c_void, intention: i32) -> i32;
    pub fn GdipCreateSolidFill(argb: u32, brush: *mut *mut c_void) -> i32;
    pub fn GdipDeleteBrush(b: *mut c_void) -> i32;
    pub fn GdipCreatePen1(argb: u32, width: f32, unit: i32, pen: *mut *mut c_void) -> i32;
    pub fn GdipDeletePen(p: *mut c_void) -> i32;
    pub fn GdipDrawLine(g: *mut c_void, pen: *mut c_void, x1: f32, y1: f32, x2: f32, y2: f32) -> i32;
    pub fn GdipDrawBezier(
        g: *mut c_void,
        pen: *mut c_void,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x3: f32,
        y3: f32,
        x4: f32,
        y4: f32,
    ) -> i32;
    pub fn GdipFillEllipse(g: *mut c_void, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32;
    pub fn GdipFillRectangle(g: *mut c_void, brush: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32;
    pub fn GdipCreatePath(fill: i32, path: *mut *mut c_void) -> i32;
    pub fn GdipAddPathArc(path: *mut c_void, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> i32;
    pub fn GdipClosePathFigure(path: *mut c_void) -> i32;
    pub fn GdipFillPath(g: *mut c_void, brush: *mut c_void, path: *mut c_void) -> i32;
    pub fn GdipDrawPath(g: *mut c_void, pen: *mut c_void, path: *mut c_void) -> i32;
    pub fn GdipDeletePath(path: *mut c_void) -> i32;
    pub fn GdipResetClip(g: *mut c_void) -> i32;
    pub fn GdipSetClipRect(g: *mut c_void, x: f32, y: f32, w: f32, h: f32, mode: i32) -> i32;
    pub fn GdipSetInterpolationMode(g: *mut c_void, mode: i32) -> i32;
    pub fn GdipCreateBitmapFromStream(stream: *mut c_void, bitmap: *mut *mut c_void) -> i32;
    pub fn GdipCreateBitmapFromScan0(
        width: i32,
        height: i32,
        stride: i32,
        format: i32,
        scan0: *mut u8,
        bitmap: *mut *mut c_void,
    ) -> i32;
    pub fn GdipGetImageWidth(image: *mut c_void, width: *mut u32) -> i32;
    pub fn GdipGetImageHeight(image: *mut c_void, height: *mut u32) -> i32;
    pub fn GdipBitmapLockBits(
        bitmap: *mut c_void,
        rect: *const GpRect,
        flags: u32,
        format: i32,
        data: *mut BitmapData,
    ) -> i32;
    pub fn GdipBitmapUnlockBits(bitmap: *mut c_void, data: *mut BitmapData) -> i32;
    pub fn GdipDrawImageRectI(g: *mut c_void, image: *mut c_void, x: i32, y: i32, w: i32, h: i32) -> i32;
    pub fn GdipDisposeImage(image: *mut c_void) -> i32;
    pub fn GdipImageGetFrameCount(image: *mut c_void, dimensionID: *const u8, count: *mut u32) -> i32;
    pub fn GdipImageSelectActiveFrame(image: *mut c_void, dimensionID: *const u8, index: u32) -> i32;
    pub fn GdipGetPropertyItemSize(image: *mut c_void, propID: u32, size: *mut u32) -> i32;
    pub fn GdipGetPropertyItem(image: *mut c_void, propID: u32, size: u32, buffer: *mut u8) -> i32;
}

#[link(name = "dwmapi")]
extern "system" {
    pub fn DwmSetWindowAttribute(hwnd: HWND, attr: u32, value: *const c_void, size: u32) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    pub fn SHBrowseForFolderW(bi: *mut BROWSEINFOW) -> *mut c_void;
    pub fn SHGetPathFromIDListW(pidl: *const c_void, path: LPWSTR) -> BOOL;
    pub fn DragAcceptFiles(hwnd: HWND, accept: BOOL);
    pub fn DragQueryFileW(drop: HDROP, index: UINT, file: LPWSTR, len: UINT) -> UINT;
    pub fn DragFinish(drop: HDROP);
}

#[link(name = "shlwapi")]
extern "system" {
    /// IStream поверх блока памяти — для `GdipCreateBitmapFromStream`.
    pub fn SHCreateMemStream(data: *const u8, size: UINT) -> *mut c_void;
}

#[link(name = "ole32")]
extern "system" {
    pub fn CoTaskMemFree(p: *mut c_void);
    pub fn OleInitialize(reserved: *mut c_void) -> i32;
    pub fn OleUninitialize();
    pub fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> i32;
    pub fn CoUninitialize();
    pub fn CoCreateInstance(
        rclsid: *const GUID,
        punkouter: *mut c_void,
        clsctx: u32,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> i32;
}

// ---- Утилиты ----

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn ptr_lit(id: usize) -> LPCWSTR {
    id as LPCWSTR
}

/// COLORREF (0x00BBGGRR) из ARGB (0xAARRGGBB)
pub fn cref(argb: u32) -> u32 {
    // В COLORREF порядок байт обратный: 0x00BBGGRR.
    ((argb & 0x0000_00FF) << 16) | (argb & 0x0000_FF00) | ((argb >> 16) & 0x0000_00FF)
}

/// Положить текст в буфер обмена (UTF-16 с завершающим NUL). Ошибки
/// игнорируются: буфер обмена — не критичная часть интерфейса.
pub fn copy_text(text: &str) {
    unsafe {
        if OpenClipboard(HWND::NULL) == 0 {
            return;
        }
        if EmptyClipboard() != 0 {
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = wide.len() * std::mem::size_of::<u16>();
            let mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if mem != 0 {
                let dst = GlobalLock(mem);
                if dst.is_null() {
                    GlobalFree(mem);
                } else {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), dst as *mut u16, wide.len());
                    GlobalUnlock(mem);
                    // После успешного SetClipboardData память принадлежит системе.
                    if SetClipboardData(CF_UNICODETEXT, mem) == 0 {
                        GlobalFree(mem);
                    }
                }
            }
        }
        CloseClipboard();
    }
}

/// Прочитать текст из буфера обмена (UTF-16). Только для однострочного
/// поиска: переводы строк заменяются пробелами вызывающей стороной.
pub fn clipboard_text() -> Option<String> {
    unsafe {
        if OpenClipboard(HWND::NULL) == 0 {
            return None;
        }
        let mem = GetClipboardData(CF_UNICODETEXT);
        if mem == 0 {
            CloseClipboard();
            return None;
        }
        let src = GlobalLock(mem);
        if src.is_null() {
            CloseClipboard();
            return None;
        }
        let ptr = src as *const u16;
        let mut len = 0usize;
        while len < 1_000_000 && *ptr.add(len) != 0 {
            len += 1;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
        GlobalUnlock(mem);
        CloseClipboard();
        Some(text)
    }
}
