//! Рисование: GDI+ для фигур (сглаживание) + GDI для текста (чёткий ClearType).

use crate::win32::*;
use std::ffi::c_void;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && py >= self.y && px < self.right() && py < self.bottom()
    }
    pub fn inset(&self, d: i32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - d * 2).max(0), (self.h - d * 2).max(0))
    }
}

pub const DT_LEFT: u32 = 0x0000;
pub const DT_CENTER: u32 = 0x0001;
pub const DT_RIGHT: u32 = 0x0002;
pub const DT_VCENTER: u32 = 0x0004;
pub const DT_BOTTOM: u32 = 0x0008;
pub const DT_WORDBREAK: u32 = 0x0010;
pub const DT_SINGLELINE: u32 = 0x0020;
pub const DT_NOPREFIX: u32 = 0x0800;
pub const DT_END_ELLIPSIS: u32 = 0x8000;
pub const DT_PATH_ELLIPSIS: u32 = 0x4000;
pub const DT_CALCRECT: u32 = 0x0400;

pub struct Painter {
    pub hdc: HDC,
    g: *mut c_void,
    /// Текущая область отсечения. GDI+ не видит клип, выставленный на HDC
    /// после создания Graphics, поэтому запоминаем его и применяем к каждому
    /// новому Graphics в `g()`.
    clip_rect: Option<Rect>,
    /// Выбранные в DC шрифт и цвет: GDI-вызовы дорогие, поэтому не повторяем
    /// их, когда значение не меняется (в diff это почти каждый вызов текста).
    cur_font: Option<HFONT>,
    cur_color: Option<u32>,
}

impl Painter {
    pub fn new(hdc: HDC, font: HFONT) -> Painter {
        unsafe {
            SetBkMode(hdc, TRANSPARENT);
            SelectObject(hdc, HGDIOBJ(font.0));
        }
        Painter {
            hdc,
            g: std::ptr::null_mut(),
            clip_rect: None,
            cur_font: Some(font),
            cur_color: None,
        }
    }

    fn use_font(&mut self, font: HFONT) {
        if self.cur_font != Some(font) {
            unsafe {
                SelectObject(self.hdc, HGDIOBJ(font.0));
            }
            self.cur_font = Some(font);
        }
    }

    fn use_color(&mut self, argb: u32) {
        if self.cur_color != Some(argb) {
            unsafe {
                SetTextColor(self.hdc, cref(argb));
            }
            self.cur_color = Some(argb);
        }
    }

    fn g(&mut self) -> *mut c_void {
        unsafe {
            if self.g.is_null() {
                let mut g: *mut c_void = std::ptr::null_mut();
                if GdipCreateFromHDC(self.hdc, &mut g) == 0 {
                    GdipSetSmoothingMode(g, SMOOTHING_ANTIALIAS);
                    GdipSetPixelOffsetMode(g, PIXELOFFSET_HALF);
                    if let Some(r) = self.clip_rect {
                        GdipSetClipRect(
                            g,
                            r.x as f32,
                            r.y as f32,
                            r.w as f32,
                            r.h as f32,
                            0, // CombineModeReplace
                        );
                    }
                }
                self.g = g;
            }
            self.g
        }
    }

    /// Переключаемся на GDI (нужно перед рисованием текста, чтобы он не смазывался).
    fn to_gdi(&mut self) {
        unsafe {
            if !self.g.is_null() {
                GdipFlush(self.g, FLUSH_SYNC);
                GdipDeleteGraphics(self.g);
                self.g = std::ptr::null_mut();
            }
        }
    }

    pub fn fill(&mut self, r: Rect, argb: u32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let g = self.g();
        unsafe {
            let mut br: *mut c_void = std::ptr::null_mut();
            if GdipCreateSolidFill(argb, &mut br) == 0 {
                GdipFillRectangle(g, br, r.x as f32, r.y as f32, r.w as f32, r.h as f32);
                GdipDeleteBrush(br);
            }
        }
    }

    pub fn round(&mut self, r: Rect, radius: f32, argb: u32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let rad = radius.min(r.w as f32 / 2.0).min(r.h as f32 / 2.0).max(0.0);
        let g = self.g();
        unsafe {
            let mut path: *mut c_void = std::ptr::null_mut();
            let mut br: *mut c_void = std::ptr::null_mut();
            if GdipCreatePath(0, &mut path) == 0 {
                let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
                let d = rad * 2.0;
                GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
                GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
                GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
                GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
                GdipClosePathFigure(path);
                if GdipCreateSolidFill(argb, &mut br) == 0 {
                    GdipFillPath(g, br, path);
                    GdipDeleteBrush(br);
                }
                GdipDeletePath(path);
            }
        }
    }

    pub fn round_stroke(&mut self, r: Rect, radius: f32, width: f32, argb: u32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let rad = radius.min(r.w as f32 / 2.0).min(r.h as f32 / 2.0).max(0.0);
        let g = self.g();
        unsafe {
            let mut path: *mut c_void = std::ptr::null_mut();
            let mut pen: *mut c_void = std::ptr::null_mut();
            if GdipCreatePath(0, &mut path) == 0 {
                let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
                let d = rad * 2.0;
                GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
                GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
                GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
                GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
                GdipClosePathFigure(path);
                if GdipCreatePen1(argb, width, UNIT_PIXEL, &mut pen) == 0 {
                    GdipDrawPath(g, pen, path);
                    GdipDeletePen(pen);
                }
                GdipDeletePath(path);
            }
        }
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, argb: u32) {
        let g = self.g();
        unsafe {
            let mut pen: *mut c_void = std::ptr::null_mut();
            if GdipCreatePen1(argb, width, UNIT_PIXEL, &mut pen) == 0 {
                GdipDrawLine(g, pen, x1, y1, x2, y2);
                GdipDeletePen(pen);
            }
        }
    }

    pub fn bezier(&mut self, p: [f32; 8], width: f32, argb: u32) {
        let g = self.g();
        unsafe {
            let mut pen: *mut c_void = std::ptr::null_mut();
            if GdipCreatePen1(argb, width, UNIT_PIXEL, &mut pen) == 0 {
                GdipDrawBezier(g, pen, p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]);
                GdipDeletePen(pen);
            }
        }
    }

    pub fn circle(&mut self, cx: f32, cy: f32, radius: f32, argb: u32) {
        let g = self.g();
        unsafe {
            let mut br: *mut c_void = std::ptr::null_mut();
            if GdipCreateSolidFill(argb, &mut br) == 0 {
                GdipFillEllipse(g, br, cx - radius, cy - radius, radius * 2.0, radius * 2.0);
                GdipDeleteBrush(br);
            }
        }
    }

    /// Нарисовать GDI+ Bitmap, вписанный в прямоугольник (с сохранением пропорций
    /// размер уже вычислен вызывающим). Bitmap создаётся из BGRA-буфера.
    pub fn image(&mut self, r: Rect, bmp: *mut c_void) {
        if r.w <= 0 || r.h <= 0 || bmp.is_null() {
            return;
        }
        let g = self.g();
        unsafe {
            GdipSetInterpolationMode(g, INTERPOLATION_HQ_BICUBIC);
            GdipDrawImageRectI(g, bmp, r.x, r.y, r.w, r.h);
        }
    }

    /// Возвращает высоту нарисованного/измеренного текста.
    pub fn text(&mut self, s: &str, r: Rect, argb: u32, font: HFONT, flags: u32) -> i32 {
        self.to_gdi();
        let mut wide: Vec<u16> = s.encode_utf16().collect();
        if wide.is_empty() {
            wide.push(0);
        }
        let len = if s.is_empty() { 0 } else { wide.len() as i32 };
        unsafe {
            self.use_font(font);
            self.use_color(argb);
            let mut rc = RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() };
            DrawTextW(self.hdc, wide.as_ptr(), len, &mut rc, flags)
        }
    }

    /// Фрагмент текста в точной позиции, без переноса и вертикального
    /// выравнивания. Ширина обрезает фрагмент по доступной области.
    pub fn text_at(
        &mut self,
        s: &str,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        argb: u32,
        font: HFONT,
    ) {
        if s.is_empty() || w <= 0 || h <= 0 {
            return;
        }
        self.to_gdi();
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.use_font(font);
            self.use_color(argb);
            let mut rc = RECT { left: x, top: y, right: x + w, bottom: y + h };
            DrawTextW(
                self.hdc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut rc,
                DT_LEFT | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }

    /// Ширина текста в пикселях (без «+1», как в `text_width`).
    pub fn measure(&mut self, s: &str, font: HFONT) -> i32 {
        self.to_gdi();
        let wide: Vec<u16> = s.encode_utf16().collect();
        if wide.is_empty() {
            return 0;
        }
        unsafe {
            self.use_font(font);
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            DrawTextW(
                self.hdc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut rc,
                DT_SINGLELINE | DT_CALCRECT | DT_NOPREFIX,
            );
            rc.right - rc.left
        }
    }

    pub fn text_width(&mut self, s: &str, font: HFONT) -> i32 {
        self.to_gdi();
        let wide: Vec<u16> = s.encode_utf16().collect();
        if wide.is_empty() {
            return 0;
        }
        unsafe {
            self.use_font(font);
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            DrawTextW(
                self.hdc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut rc,
                DT_SINGLELINE | DT_CALCRECT | DT_NOPREFIX,
            );
            rc.right - rc.left + 1
        }
    }

    /// Высота многострочного текста при заданной ширине.
    pub fn text_height(&mut self, s: &str, font: HFONT, width: i32, flags: u32) -> i32 {
        self.to_gdi();
        let wide: Vec<u16> = s.encode_utf16().collect();
        if wide.is_empty() {
            return 0;
        }
        unsafe {
            self.use_font(font);
            let mut rc = RECT { left: 0, top: 0, right: width, bottom: 0 };
            DrawTextW(
                self.hdc,
                wide.as_ptr(),
                wide.len() as i32,
                &mut rc,
                flags | DT_CALCRECT | DT_NOPREFIX,
            );
            rc.bottom - rc.top
        }
    }

    pub fn clip(&mut self, r: Rect) -> i32 {
        // Живой Graphics держит собственный SaveDC на этом HDC: его удаление
        // позже «отмотало» бы наш клип. Поэтому сначала доводим GDI+ до GDI.
        self.to_gdi();
        self.clip_rect = Some(r);
        unsafe {
            let saved = SaveDC(self.hdc);
            IntersectClipRect(self.hdc, r.x, r.y, r.right(), r.bottom());
            saved
        }
    }

    pub fn unclip(&mut self, saved: i32) {
        self.to_gdi();
        self.clip_rect = None;
        unsafe {
            RestoreDC(self.hdc, saved);
        }
        // RestoreDC вернул шрифт и цвет, которые были до SaveDC.
        self.cur_font = None;
        self.cur_color = None;
    }

    pub fn finish(&mut self) {
        self.to_gdi();
    }
}
