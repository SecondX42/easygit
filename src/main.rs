#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod diffcache;
mod gdi;
mod git;
mod graph;
mod highlight;
mod imagedecode;
mod theme;
mod util;
mod win32;

use app::App;
use gdi::{Painter, Rect};
use std::ffi::c_void;
use theme::ACCENT;
use win32::*;

/// Иконка приложения рисуется в рантайме: 32×32, скруглённый квадрат с графом.
unsafe fn make_icon() -> HICON {
    const S: i32 = 32;
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = S;
    bmi.bmiHeader.biHeight = -S;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;

    let dc = CreateCompatibleDC(HDC::NULL);
    if dc.is_null() {
        return HICON::NULL;
    }
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(dc, &bmi as *const BITMAPINFO as *const c_void, 0, &mut bits, 0, 0);
    if bmp.is_null() || bits.is_null() {
        DeleteDC(dc);
        return HICON::NULL;
    }
    let old = SelectObject(dc, HGDIOBJ(bmp.0));
    {
        let mut p = Painter::new(dc, HFONT::NULL);
        p.round(Rect::new(1, 1, 30, 30), 8.0, ACCENT);
        let white = 0xFFFF_FFFFu32;
        let (x1, y1) = (10.0f32, 10.0f32);
        let (x2, y2) = (10.0f32, 22.0f32);
        let (x3, y3) = (21.0f32, 16.0f32);
        p.line(x1, y1, x2, y2, 2.4, white);
        p.line(x1, y1, x3, y3, 2.4, white);
        p.circle(x1, y1, 2.7, white);
        p.circle(x2, y2, 2.7, white);
        p.circle(x3, y3, 2.7, white);
        p.finish();
    }
    SelectObject(dc, old);

    let px = std::slice::from_raw_parts(bits as *const u32, (S * S) as usize);
    let mut mask = [0u8; (S * S / 8) as usize];
    for y in 0..S {
        for x in 0..S {
            let a = (px[(y * S + x) as usize] >> 24) & 0xFF;
            if a < 128 {
                mask[(y * (S / 8) + x / 8) as usize] |= 1 << (7 - (x % 8));
            }
        }
    }
    let hbm_mask = CreateBitmap(S, S, 1, 1, mask.as_ptr() as *const c_void);
    let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: hbm_mask, hbmColor: bmp };
    let icon = CreateIconIndirect(&info);
    if !hbm_mask.is_null() {
        DeleteObject(HGDIOBJ(hbm_mask.0));
    }
    DeleteObject(HGDIOBJ(bmp.0));
    DeleteDC(dc);
    icon
}

fn get_app(hwnd: HWND) -> Option<&'static mut App> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        if ptr == 0 {
            None
        } else {
            Some(&mut *(ptr as *mut App))
        }
    }
}

fn lo_word(v: LPARAM) -> i32 {
    (v & 0xFFFF) as u16 as i16 as i32
}

fn hi_word(v: LPARAM) -> i32 {
    ((v >> 16) & 0xFFFF) as u16 as i16 as i32
}

extern "system" fn wndproc(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_CREATE => {
                let app = Box::new(App::new(hwnd));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(app) as isize);
                if let Some(a) = get_app(hwnd) {
                    a.startup();
                }
                DragAcceptFiles(hwnd, 1);
                0
            }
            WM_DESTROY => {
                let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
                if ptr != 0 {
                    let mut app = Box::from_raw(ptr as *mut App);
                    app.shutdown();
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                }
                PostQuitMessage(0);
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_PAINT => {
                if let Some(a) = get_app(hwnd) {
                    a.paint();
                    0
                } else {
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
            }
            WM_ERASEBKGND => 1,
            WM_SIZE => {
                if let Some(a) = get_app(hwnd) {
                    a.on_size();
                }
                0
            }
            WM_MOUSEMOVE => {
                if let Some(a) = get_app(hwnd) {
                    a.on_mouse_move(lo_word(lp), hi_word(lp));
                }
                0
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if let Some(a) = get_app(hwnd) {
                    SetFocus(hwnd);
                    a.on_mouse_down(lo_word(lp), hi_word(lp));
                }
                0
            }
            WM_LBUTTONUP => {
                if let Some(a) = get_app(hwnd) {
                    a.on_mouse_up();
                }
                0
            }
            WM_MOUSELEAVE => {
                if let Some(a) = get_app(hwnd) {
                    a.on_mouse_leave();
                }
                0
            }
            WM_MOUSEWHEEL => {
                if let Some(a) = get_app(hwnd) {
                    let delta = hi_word(wp as LPARAM);
                    let shift = (wp & MK_SHIFT) != 0;
                    let mut pt = POINT { x: lo_word(lp), y: hi_word(lp) };
                    ScreenToClient(hwnd, &mut pt);
                    a.on_wheel(pt.x, pt.y, delta, shift);
                }
                0
            }
            WM_MOUSEHWHEEL => {
                if let Some(a) = get_app(hwnd) {
                    let delta = hi_word(wp as LPARAM);
                    let mut pt = POINT { x: lo_word(lp), y: hi_word(lp) };
                    ScreenToClient(hwnd, &mut pt);
                    a.on_hwheel(pt.x, pt.y, delta);
                }
                0
            }
            WM_CONTEXTMENU => {
                // lParam — экранные координаты; при вызове с клавиатуры там -1,-1.
                let mut pt = POINT { x: lo_word(lp), y: hi_word(lp) };
                if pt.x == -1 && pt.y == -1 {
                    GetCursorPos(&mut pt);
                    ScreenToClient(hwnd, &mut pt);
                    let mut rc: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut rc);
                    if pt.x < 0 || pt.y < 0 || pt.x >= rc.right || pt.y >= rc.bottom {
                        pt = POINT { x: rc.right / 2, y: rc.bottom / 2 };
                    }
                } else {
                    ScreenToClient(hwnd, &mut pt);
                }
                if let Some(a) = get_app(hwnd) {
                    if a.on_context_menu(pt.x, pt.y) {
                        0
                    } else {
                        DefWindowProcW(hwnd, msg, wp, lp)
                    }
                } else {
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
            }
            WM_TIMER => {
                if let Some(a) = get_app(hwnd) {
                    a.on_timer(wp);
                }
                0
            }
            WM_KEYDOWN => {
                if let Some(a) = get_app(hwnd) {
                    a.on_key(wp);
                }
                0
            }
            WM_CHAR => {
                if let Some(a) = get_app(hwnd) {
                    a.on_char(wp as u16);
                }
                0
            }
            WM_SETCURSOR => {
                if lo_word(lp) as LRESULT != HTCLIENT {
                    return DefWindowProcW(hwnd, msg, wp, lp);
                }
                if let Some(a) = get_app(hwnd) {
                    let cur = LoadCursorW(HINSTANCE::NULL, ptr_lit(a.cursor_kind()));
                    SetCursor(cur);
                    1
                } else {
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
            }
            WM_GETMINMAXINFO => {
                let mmi = lp as *mut MINMAXINFO;
                if !mmi.is_null() {
                    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                    (*mmi).ptMinTrackSize.x = 900 * dpi / 96;
                    (*mmi).ptMinTrackSize.y = 560 * dpi / 96;
                }
                0
            }
            WM_NCCALCSIZE => {
                let r = lp as *mut RECT;
                if !r.is_null() {
                    let zoomed = IsZoomed(hwnd) != 0;
                    if wp == 0 {
                        // Первый расчёт приходит с wParam=FALSE: растягиваем клиент
                        // на всё окно, иначе остаётся системный заголовок.
                        let mut wr: RECT = std::mem::zeroed();
                        if GetWindowRect(hwnd, &mut wr) != 0 {
                            *r = wr;
                        }
                    }
                    if zoomed {
                        // В максимизированном окне рамка уходит за экран — возвращаем
                        // клиент в видимую область.
                        let dpi = GetDpiForWindow(hwnd).max(96);
                        let mut frame = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi)
                            + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                        if frame <= 0 {
                            frame = 8 * dpi as i32 / 96;
                        }
                        (*r).left += frame;
                        (*r).top += frame;
                        (*r).right -= frame;
                        (*r).bottom -= frame;
                    }
                }
                0
            }
            WM_NCHITTEST => {
                let mut pt = POINT { x: lo_word(lp), y: hi_word(lp) };
                ScreenToClient(hwnd, &mut pt);
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut rc);
                let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                let b = (5 * dpi / 96).max(3);
                let left = pt.x < b;
                let right = pt.x >= rc.right - b;
                let top = pt.y < b;
                let bottom = pt.y >= rc.bottom - b;
                let code = if top && left {
                    HTTOPLEFT
                } else if top && right {
                    HTTOPRIGHT
                } else if bottom && left {
                    HTBOTTOMLEFT
                } else if bottom && right {
                    HTBOTTOMRIGHT
                } else if left {
                    HTLEFT
                } else if right {
                    HTRIGHT
                } else if top {
                    HTTOP
                } else if bottom {
                    HTBOTTOM
                } else if let Some(a) = get_app(hwnd) {
                    if a.header_caption(pt.x, pt.y) {
                        HTCAPTION
                    } else {
                        HTCLIENT
                    }
                } else {
                    HTCLIENT
                };
                code
            }
            WM_DPICHANGED => {
                let dpi = (wp & 0xFFFF) as u32;
                let r = lp as *const RECT;
                if let Some(a) = get_app(hwnd) {
                    a.set_dpi(dpi);
                }
                if !r.is_null() {
                    let rc = *r;
                    SetWindowPos(
                        hwnd,
                        HWND::NULL,
                        rc.left,
                        rc.top,
                        rc.right - rc.left,
                        rc.bottom - rc.top,
                        0x0004 | 0x0010, // SWP_NOZORDER | SWP_NOACTIVATE
                    );
                }
                0
            }
            WM_DROPFILES => {
                if let Some(a) = get_app(hwnd) {
                    a.on_drop(HDROP(wp as isize));
                }
                0
            }
            m if m == WM_APP + 1 => {
                if let Some(a) = get_app(hwnd) {
                    a.on_job();
                }
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn main() {
    // Паника в release-сборке убьёт процесс молча — сохраняем причину в файл.
    std::panic::set_hook(Box::new(|info| {
        let text = format!("{info}\n");
        if let Some(base) = std::env::var_os("APPDATA") {
            let dir = std::path::PathBuf::from(base).join("EasyGit");
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join("crash.log"), text);
        }
    }));
    unsafe {
        // Per-monitor DPI v2; на старых системах просто не сработает.
        if SetProcessDpiAwarenessContext(-4) == 0 {
            SetProcessDPIAware();
        }
        // COM нужен для системного диалога выбора папки.
        OleInitialize(std::ptr::null_mut());

        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: std::ptr::null(),
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let mut token: usize = 0;
        if GdiplusStartup(&mut token, &input, std::ptr::null_mut()) != 0 {
            let t = to_wide("Не удалось запустить GDI+");
            let c = to_wide("EasyGit");
            MessageBoxW(HWND::NULL, t.as_ptr(), c.as_ptr(), 0x10);
            return;
        }

        let inst = GetModuleHandleW(std::ptr::null());
        let class = to_wide("EasyGitWindow");
        let title = to_wide("EasyGit");

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: wndproc,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: HICON::NULL,
            hCursor: LoadCursorW(HINSTANCE::NULL, ptr_lit(IDC_ARROW)),
            hbrBackground: HBRUSH::NULL,
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
            hIconSm: HICON::NULL,
        };
        if RegisterClassExW(&wc) == 0 {
            return;
        }

        let w = 1360;
        let h = 840;
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let x = ((sw - w) / 2).max(0);
        let y = ((sh - h) / 2).max(0);

        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            w,
            h,
            HWND::NULL,
            HMENU::NULL,
            inst,
            std::ptr::null_mut(),
        );
        if hwnd.is_null() {
            GdiplusShutdown(token);
            return;
        }

        // Тёмный заголовок окна (Windows 10 1809+ / Windows 11).
        let dark: i32 = 1;
        DwmSetWindowAttribute(hwnd, 20, &dark as *const i32 as *const c_void, 4);
        // Скругление и тёмная рамка на Windows 11 (на 10 просто игнорируется).
        let corner: i32 = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const i32 as *const c_void,
            4,
        );
        let border: u32 = cref(theme::LINE);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border as *const u32 as *const c_void,
            4,
        );

        let icon = make_icon();
        if !icon.is_null() {
            SendMessageW(hwnd, 0x0080, 1, icon.0);
            SendMessageW(hwnd, 0x0080, 0, icon.0);
        }

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, HWND::NULL, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        GdiplusShutdown(token);
        OleUninitialize();
    }
}
