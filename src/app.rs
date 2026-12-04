//! Приложение: состояние, отрисовка, ввод.

use crate::diffcache::DiffCache;
use crate::gdi::*;
use crate::git::{self, ChipKind, Commit, DiffKind, RefKind};
use crate::graph;
use crate::highlight::{self, Lang, Syn};
use crate::theme::*;
use crate::util;
use crate::win32::*;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant, SystemTime};

const LIMIT: usize = 4000;
const WM_JOB: UINT = WM_APP + 1;
const TIMER_TOOLTIP: usize = 1;
const TIMER_ANIM: usize = 2;
const TIMER_CACHE: usize = 3;
const TIMER_CARET: usize = 4;
const TIMER_SCROLL: usize = 5;
/// Задержка перед показом тела коммита (мс).
const TOOLTIP_DELAY: UINT = 700;
/// Период анимации GIF: кадры обычно 50–100 мс, 25 мс достаточно точно.
const ANIM_TICK: UINT = 25;
/// Как часто подчищать просроченный кеш diff (мс).
const CACHE_TICK: UINT = 10_000;
/// Мигание каретки поиска (мс).
const CARET_TICK: UINT = 530;
/// Период плавной прокрутки (~60 кадров/с).
const SCROLL_TICK: UINT = 15;
/// Доля оставшегося расстояния, которую прокрутка проходит за один такт.
const SCROLL_EASE: f32 = 0.35;
/// Ближе этого (логические px) прокрутка считается завершённой.
const SCROLL_SNAP: f32 = 0.6;
/// Предел зума в просмотре картинок (1.0 — вписать в область).
const IMG_ZOOM_MAX: f32 = 8.0;
/// Шаг зума на одно деление колеса.
const IMG_ZOOM_STEP: f32 = 1.2;
/// Двойной клик по картинке распознаём сами: сюда приходит и WM_LBUTTONDBLCLK.
const IMG_DBL_CLICK: Duration = Duration::from_millis(400);

// Клавиши, которых нет в `win32.rs`, но нужны приложению.
const VK_TAB: usize = 0x09;
const VK_SPACE: usize = 0x20;
const VK_0: usize = 0x30;
const VK_NUMPAD0: usize = 0x60;
const VK_ADD: usize = 0x6B;
const VK_SUBTRACT: usize = 0x6D;
const VK_OEM_PLUS: usize = 0xBB;
const VK_OEM_MINUS: usize = 0xBD;
const VK_OEM_COMMA: usize = 0xBC;
const VK_OEM_PERIOD: usize = 0xBE;
const VK_OEM_4: usize = 0xDB;
const VK_OEM_6: usize = 0xDD;

/// Команды контекстного меню.
const CTX_COPY: u32 = 1;
const CTX_SELECT_ALL: u32 = 4;
const CTX_COMMIT_ID: u32 = 5;
const CTX_COMMIT_MSG: u32 = 6;
const CTX_FILE_PATH: u32 = 7;
/// Пункт меню настроек: анимации интерфейса.
const CTX_SET_ANIMATIONS: u32 = 24;
/// Пункт меню настроек (шестерёнка в шапке).
const CTX_SET_DEFAULTS: u32 = 25;

const FW_NORMAL: i32 = 400;
const FW_SEMIBOLD: i32 = 600;
const CLEARTYPE: u32 = 5;

// ---------------------------------------------------------------------------
// Служебные типы
// ---------------------------------------------------------------------------

#[derive(Default, Clone, Copy)]
struct Fonts {
    ui: HFONT,
    small: HFONT,
    bold: HFONT,
    title: HFONT,
    h1: HFONT,
    mono_small: HFONT,
}

struct LogOk {
    repo: git::Repo,
    refs: Vec<git::RefInfo>,
    commits: Vec<Commit>,
    lanes: usize,
}

enum JobResult {
    Log { gen: u64, res: Result<LogOk, String> },
    Details { hash: String, res: Result<git::Detail, String> },
    Diff { gen: u64, hash: String, path: String, old_path: Option<String>, res: Result<git::Diff, String> },
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hover {
    None,
    Row(usize),
    FileRow(usize),
    BtnOpen,
    BtnRefresh,
    BtnSettings,
    BtnMin,
    BtnMax,
    BtnClose,
    BtnDiffClose,
    BtnDiffWrap,
    BtnImgZoomOut,
    BtnImgZoomIn,
    BtnImgReset,
    BtnImgPrev,
    BtnImgPlay,
    BtnImgNext,
    ImgPan,
    BtnFindClose,
    FindPrev,
    FindNext,
    SplitDiff,
    ThumbMain,
    ThumbDiff,
    ThumbDiffH,
    MiniDiff,
    EmptyOpen,
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    SplitDiff,
    ThumbMain { grab_y: i32, scroll0: f32, thumb_h: i32 },
    ThumbDiff { grab_y: i32, scroll0: f32, thumb_h: i32 },
    ThumbDiffH { grab_x: i32, scroll0: i32, thumb_w: i32 },
    MiniDiff,
    /// Панорама картинки: сдвиг в базовых (fit) пикселях.
    ImagePan { grab_x: i32, grab_y: i32, pan_x: f32, pan_y: f32 },
    /// Выделение строк diff протяжкой; якорь лежит в `diff_anchor`.
    SelectDiff,
    /// Выделение текста в поле поиска мышью.
    FindSelect,
}

/// Один окрашенный фрагмент diff-строки в координатах текстовой области.
#[derive(Clone, Copy)]
struct DiffRun {
    start: u32,
    end: u32,
    syn: Syn,
    x: i32,
    y: i32,
}

/// Позиция в тексте diff: индекс строки и байтовое смещение в ней.
type DiffPos = (usize, usize);

struct MenuItem {
    id: u32,
    label: String,
    enabled: bool,
}

/// Собственное контекстное меню в стиле приложения (нативное светлое
/// выбивается из тёмной темы).
struct MenuState {
    x: i32,
    y: i32,
    items: Vec<MenuItem>,
    /// Прямоугольник меню и строк; у разделителей высота нулевая.
    rect: Rect,
    rows: Vec<Rect>,
    hot: Option<usize>,
    /// Цель команд: строка истории или файл раскрытого коммита.
    row: Option<usize>,
    file: Option<usize>,
    /// Открыто меню настроек (шестерёнка остаётся подсвеченной).
    settings: bool,
}

/// Один кадр: GDI+ Bitmap поверх собственного BGRA-буфера.
struct ImageFrame {
    bmp: *mut c_void,
    delay_ms: u32,
    /// Буфер, на который смотрит Bitmap: живёт ровно столько же.
    _pixels: Vec<u8>,
}

impl Drop for ImageFrame {
    fn drop(&mut self) {
        unsafe {
            if !self.bmp.is_null() {
                GdipDisposeImage(self.bmp);
            }
        }
    }
}

/// Готовая к рисованию картинка: один кадр или анимированный GIF.
struct ImageView {
    frames: Vec<ImageFrame>,
    current: usize,
    next_at: Instant,
    w: u32,
    h: u32,
    src_w: u32,
    src_h: u32,
    bytes: u64,
}

impl ImageView {
    fn new(p: git::ImagePreview) -> Result<ImageView, String> {
        let (w, h) = (p.w, p.h);
        let mut frames: Vec<ImageFrame> = Vec::with_capacity(p.frames.len());
        for mut f in p.frames {
            let mut bmp: *mut c_void = std::ptr::null_mut();
            let st = unsafe {
                GdipCreateBitmapFromScan0(
                    w as i32,
                    h as i32,
                    (w * 4) as i32,
                    PIXELFORMAT_32BPP_ARGB,
                    f.pixels.as_mut_ptr(),
                    &mut bmp,
                )
            };
            if st != 0 || bmp.is_null() {
                return Err("Не удалось подготовить изображение".into());
            }
            frames.push(ImageFrame { bmp, delay_ms: f.delay_ms.max(20), _pixels: f.pixels });
        }
        if frames.is_empty() {
            return Err("Нет кадров изображения".into());
        }
        let delay = frames[0].delay_ms as u64;
        Ok(ImageView {
            frames,
            current: 0,
            next_at: Instant::now() + Duration::from_millis(delay),
            w,
            h,
            src_w: p.src_w,
            src_h: p.src_h,
            bytes: p.bytes,
        })
    }

    fn bmp(&self) -> *mut c_void {
        self.frames[self.current].bmp
    }

    fn animated(&self) -> bool {
        self.frames.len() > 1
    }

    /// Переключить кадр, если подошло время. Возвращает true, если кадр сменился.
    fn tick(&mut self, now: Instant) -> bool {
        if self.frames.len() < 2 || now < self.next_at {
            return false;
        }
        self.current = (self.current + 1) % self.frames.len();
        self.next_at = now + Duration::from_millis(self.frames[self.current].delay_ms as u64);
        true
    }

    /// Начать показ текущего кадра заново: после паузы он должен провисеть
    /// свою задержку, а не перескочить сразу.
    fn resume(&mut self, now: Instant) {
        let delay = self.frames[self.current].delay_ms as u64;
        self.next_at = now + Duration::from_millis(delay);
    }
}

/// Превью «до/после» для выбранного файла-картинки.
struct ImageDiffView {
    old: Option<ImageView>,
    new: Option<ImageView>,
    old_error: Option<String>,
    new_error: Option<String>,
    unchanged: bool,
    /// Общий для обеих версий зум: 1.0 — вписать в область.
    zoom: f32,
    /// Панорама в базовых (fit) пикселях: экранный сдвиг = pan * zoom.
    pan_x: f32,
    pan_y: f32,
    /// Анимация на паузе: кадры не листаются таймером.
    paused: bool,
}

impl ImageDiffView {
    fn new(img: git::ImageDiff) -> ImageDiffView {
        let mut view = ImageDiffView {
            old: None,
            new: None,
            old_error: img.old_error,
            new_error: img.new_error,
            unchanged: img.unchanged,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            paused: false,
        };
        if let Some(p) = img.old {
            match ImageView::new(p) {
                Ok(v) => view.old = Some(v),
                Err(e) => view.old_error = Some(e),
            }
        }
        if let Some(p) = img.new {
            match ImageView::new(p) {
                Ok(v) => view.new = Some(v),
                Err(e) => view.new_error = Some(e),
            }
        }
        view
    }

    fn animated(&self) -> bool {
        self.old.as_ref().is_some_and(ImageView::animated)
            || self.new.as_ref().is_some_and(ImageView::animated)
    }

    /// Анимация реально идёт: кадры есть и пауза не нажата.
    fn playing(&self) -> bool {
        self.animated() && !self.paused
    }

    /// Кадр для подписи в шапке: предпочитаем новую версию.
    fn frame_info(&self) -> Option<(usize, usize)> {
        self.new
            .as_ref()
            .filter(|v| v.animated())
            .or_else(|| self.old.as_ref().filter(|v| v.animated()))
            .map(|v| (v.current + 1, v.frames.len()))
    }

    /// Сдвинуть анимацию на `delta` кадров и поставить на паузу.
    fn step(&mut self, delta: i64, now: Instant) -> bool {
        let mut changed = false;
        for v in [self.old.as_mut(), self.new.as_mut()].into_iter().flatten() {
            if !v.animated() {
                continue;
            }
            let n = v.frames.len() as i64;
            v.current = (v.current as i64 + delta).rem_euclid(n) as usize;
            v.resume(now);
            changed = true;
        }
        if changed {
            self.paused = true;
        }
        changed
    }

    /// Снять с паузы с текущего кадра.
    fn play(&mut self, now: Instant) {
        self.paused = false;
        for v in [self.old.as_mut(), self.new.as_mut()].into_iter().flatten() {
            v.resume(now);
        }
    }

    fn tick(&mut self, now: Instant) -> bool {
        if self.paused {
            return false;
        }
        let mut changed = false;
        if let Some(v) = &mut self.old {
            changed |= v.tick(now);
        }
        if let Some(v) = &mut self.new {
            changed |= v.tick(now);
        }
        changed
    }
}

/// Одна сторона превью: подпись, картинка и возможная ошибка.
struct ImageSide<'a> {
    label: &'static str,
    view: Option<&'a ImageView>,
    err: Option<&'a str>,
}

/// Стороны превью в порядке отрисовки. У неизменённой картинки — одна.
fn image_sides(img: &ImageDiffView) -> Vec<ImageSide<'_>> {
    let mut items = Vec::new();
    if img.unchanged && img.new.is_some() {
        items.push(ImageSide { label: "без изменений", view: img.new.as_ref(), err: None });
        return items;
    }
    if img.old.is_some() || img.old_error.is_some() {
        items.push(ImageSide { label: "было", view: img.old.as_ref(), err: img.old_error.as_deref() });
    }
    if img.new.is_some() || img.new_error.is_some() {
        items.push(ImageSide { label: "стало", view: img.new.as_ref(), err: img.new_error.as_deref() });
    }
    items
}

struct Geom {
    header: Rect,
    footer: Rect,
    center: Rect,
    center_head: Rect,
    list: Rect,
    diff: Rect,
    diff_head: Rect,
    /// Панель поиска по diff; нулевой высоты, когда закрыта.
    diff_find: Rect,
    diff_find_close: Rect,
    find_prev: Rect,
    find_next: Rect,
    diff_body: Rect,
    split_diff: Rect,
    btn_diff_close: Rect,
    btn_diff_wrap: Rect,
    /// Управление картинкой в шапке diff (нулевые, когда открыт текст).
    img_zoom_label: Rect,
    img_zoom_out: Rect,
    img_zoom_in: Rect,
    img_zoom_reset: Rect,
    /// Покадровое управление анимированной картинкой.
    img_frame_label: Rect,
    img_prev: Rect,
    img_play: Rect,
    img_next: Rect,
    btn_open: Rect,
    btn_refresh: Rect,
    btn_settings: Rect,
    btn_min: Rect,
    btn_max: Rect,
    btn_close: Rect,
    empty_open: Rect,
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
}

fn minimap_color(m: u8) -> u32 {
    if m & 1 != 0 {
        GREEN
    } else if m & 2 != 0 {
        RED
    } else {
        mix(ACCENT, PANEL_2, 0.5)
    }
}

// ---------------------------------------------------------------------------

pub struct App {
    hwnd: HWND,
    repo: Option<git::Repo>,
    refs: Vec<git::RefInfo>,
    commits: Vec<Commit>,
    lanes: usize,

    sel: usize,
    sel_hash: Option<String>,
    /// Файл раскрытого коммита под клавиатурным фокусом (не путать с
    /// `diff_path` — открытым файлом).
    file_sel: Option<usize>,
    detail: Option<git::Detail>,
    detail_cache: HashMap<String, git::Detail>,
    loading_log: bool,
    loading_detail: bool,
    gen: u64,
    error: Option<String>,

    scroll: f32,
    /// Куда прокрутка едет: колесо и клавиши меняют цель, таймер — текущую.
    scroll_target: f32,
    file_rects: Vec<Rect>,
    /// Полная высота выбранной строки вместе с раскрытым блоком (файлы и тело).
    expanded_h: f32,

    diff: Option<git::Diff>,
    /// Успешно открытые diff-ы: повторный клик по файлу не ходит в git.
    diff_cache: DiffCache,
    /// Превью картинок для текущего diff (пусто для текстовых файлов).
    diff_img: Option<ImageDiffView>,
    /// Работает ли таймер анимации GIF.
    anim_on: bool,
    diff_error: Option<String>,
    diff_path: Option<String>,
    diff_loading: bool,
    diff_scroll: f32,
    /// Цель плавной прокрутки diff (см. `scroll_target`).
    diff_scroll_target: f32,
    /// Перенос длинных строк в diff. false — горизонтальная прокрутка.
    wrap: bool,
    /// Подсветка синтаксиса в diff (настройка).
    syntax: bool,
    /// Показывать миникарту справа от текста diff (настройка).
    minimap: bool,
    /// Показывать описания коммитов при длительном наведении (настройка).
    show_tooltips: bool,
    /// Анимации интерфейса: плавная прокрутка и мигание каретки (настройка).
    animations: bool,
    /// Горизонтальный сдвиг текста diff, логические px.
    diff_hscroll: i32,
    /// Ширина клетки моноширинного шрифта (для попадания мышью в символ).
    diff_cw: i32,
    /// Ширина самой длинной строки diff (px) для границы прокрутки.
    diff_content_w: i32,
    /// 0 — ширина по умолчанию (доля окна), иначе — выбранная пользователем.
    diff_w: f32,
    diff_heights: Vec<i32>,
    diff_heights_w: i32,
    /// Префиксные суммы высот: `diff_offsets[i]` — начало строки i в px.
    diff_offsets: Vec<i32>,
    /// Кеш полос миникарты: перестраивается при смене раскладки или высоты.
    mini_marks: Vec<u8>,
    mini_marks_rows: usize,
    /// Готовая картинка миникарты (полосы), чтобы не рисовать сотни
    /// однопиксельных прямоугольников каждый кадр.
    mini_bmp: *mut c_void,
    mini_bmp_w: i32,
    mini_pixels: Vec<u8>,
    /// Раскладка подсвеченных фрагментов: плоский список + диапазоны по строкам.
    diff_runs: Vec<DiffRun>,
    diff_line_runs: Vec<(u32, u32)>,
    diff_layout_gen: u64,
    diff_layout_dpi: u32,
    /// Режим переноса, для которого посчитана текущая раскладка.
    diff_layout_wrap: bool,
    /// Состояние подсветки, для которого посчитана раскладка.
    diff_layout_syn: bool,
    /// Изменённые фрагменты внутри пар удалённая/добавленная строка.
    diff_marks: Vec<(u32, u32)>,
    diff_mark_lines: Vec<(u32, u32)>,
    diff_gen: u64,
    /// Прокрутить к первой правке после загрузки diff (файл показан целиком).
    diff_jump: bool,
    /// Выделение текста diff: (начало, конец) в байтовых позициях.
    diff_sel: Option<(DiffPos, DiffPos)>,
    /// Позиция, с которой начали выделение (Shift+клик и протяжка).
    diff_anchor: Option<DiffPos>,

    /// Inline-поиск по тексту открытого diff.
    find_open: bool,
    find_query: String,
    /// Совпадения: (строка diff, байтовое начало, байтовый конец).
    find_matches: Vec<(usize, usize, usize)>,
    find_cur: usize,
    /// Видима ли каретка в поле поиска (мигает по таймеру).
    find_caret: bool,
    caret_timer_on: bool,
    /// Позиция каретки (байт в запросе) и якорь выделения текста.
    find_caret_pos: usize,
    find_anchor: Option<usize>,
    /// Текстовая область поля поиска и её горизонтальный сдвиг (для мыши).
    find_inner: Rect,
    find_scroll: i32,

    dpi: u32,
    scale: f32,
    cw: i32,
    ch: i32,

    fonts: Fonts,
    bb_dc: HDC,
    bb_bmp: HBITMAP,
    bb_old: HGDIOBJ,
    bb_w: i32,
    bb_h: i32,

    hover: Hover,
    drag: Option<Drag>,
    /// Последний клик по картинке: время и точка (для своего двойного клика).
    img_click: Option<(Instant, i32, i32)>,
    tracking: bool,
    /// Открытое собственное контекстное меню.
    menu: Option<MenuState>,
    /// Включён ли таймер подчистки кеша diff.
    cache_timer_on: bool,

    tx: Sender<JobResult>,
    rx: Receiver<JobResult>,

    status: String,
    opened_at: Option<SystemTime>,

    /// Длительное наведение на коммит показывает его тело как подсказку.
    tooltip: Option<String>,
    tooltip_row: Option<usize>,
    tooltip_pt: (i32, i32),
    /// Хеш, для которого подсказка ждёт загрузки деталей.
    hover_pending: Option<String>,
}

impl App {
    pub fn new(hwnd: HWND) -> App {
        let (tx, rx) = std::sync::mpsc::channel();
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let dpi = if dpi == 0 { 96 } else { dpi };
        let settings = util::load_settings();
        let mut app = App {
            hwnd,
            repo: None,
            refs: Vec::new(),
            commits: Vec::new(),
            lanes: 0,
            sel: 0,
            sel_hash: None,
            file_sel: None,
            detail: None,
            detail_cache: HashMap::new(),
            loading_log: false,
            loading_detail: false,
            gen: 0,
            error: None,
            scroll: 0.0,
            scroll_target: 0.0,
            file_rects: Vec::new(),
            expanded_h: 0.0,
            diff: None,
            diff_cache: DiffCache::new(),
            diff_img: None,
            anim_on: false,
            diff_error: None,
            diff_path: None,
            diff_loading: false,
            diff_scroll: 0.0,
            diff_scroll_target: 0.0,
            wrap: settings.wrap,
            syntax: settings.syntax,
            minimap: settings.minimap,
            show_tooltips: settings.tooltips,
            animations: settings.animations,
            diff_hscroll: 0,
            diff_cw: 0,
            diff_content_w: 0,
            diff_w: 0.0,
            diff_heights: Vec::new(),
            diff_heights_w: 0,
            diff_offsets: Vec::new(),
            mini_marks: Vec::new(),
            mini_marks_rows: 0,
            mini_bmp: std::ptr::null_mut(),
            mini_bmp_w: 0,
            mini_pixels: Vec::new(),
            diff_runs: Vec::new(),
            diff_line_runs: Vec::new(),
            diff_layout_gen: 0,
            diff_layout_dpi: 0,
            diff_layout_wrap: true,
            diff_layout_syn: true,
            diff_marks: Vec::new(),
            diff_mark_lines: Vec::new(),
            diff_gen: 0,
            diff_jump: false,
            diff_sel: None,
            diff_anchor: None,
            find_open: false,
            find_query: String::new(),
            find_matches: Vec::new(),
            find_cur: 0,
            find_caret: true,
            caret_timer_on: false,
            find_caret_pos: 0,
            find_anchor: None,
            find_inner: Rect::new(0, 0, 0, 0),
            find_scroll: 0,
            dpi,
            scale: dpi as f32 / 96.0,
            cw: 0,
            ch: 0,
            fonts: Fonts::default(),
            bb_dc: HDC::NULL,
            bb_bmp: HBITMAP::NULL,
            bb_old: HGDIOBJ::NULL,
            bb_w: 0,
            bb_h: 0,
            hover: Hover::None,
            drag: None,
            img_click: None,
            tracking: false,
            menu: None,
            cache_timer_on: false,
            tx,
            rx,
            status: String::new(),
            opened_at: None,
            tooltip: None,
            tooltip_row: None,
            tooltip_pt: (0, 0),
            hover_pending: None,
        };
        app.ensure_fonts();
        app.update_size();
        app
    }

    // ---- масштаб и шрифты -------------------------------------------------

    fn s(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    fn ensure_fonts(&mut self) {
        self.destroy_backbuffer();
        unsafe {
            for f in [
                self.fonts.ui,
                self.fonts.small,
                self.fonts.bold,
                self.fonts.title,
                self.fonts.h1,
                self.fonts.mono_small,
            ] {
                if !f.is_null() {
                    DeleteObject(HGDIOBJ(f.0));
                }
            }
        }
        let dpi = self.dpi as f32;
        let mk = |pt: f32, weight: i32, face: &str| -> HFONT {
            let h = -((pt * dpi / 72.0).round() as i32);
            let mut w = to_wide(face);
            unsafe {
                CreateFontW(h, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, CLEARTYPE, 0, w.as_mut_ptr())
            }
        };
        self.fonts.ui = mk(10.0, FW_NORMAL, "Segoe UI");
        self.fonts.small = mk(8.5, FW_NORMAL, "Segoe UI");
        self.fonts.bold = mk(10.0, FW_SEMIBOLD, "Segoe UI");
        self.fonts.title = mk(12.0, FW_SEMIBOLD, "Segoe UI");
        self.fonts.h1 = mk(15.0, FW_SEMIBOLD, "Segoe UI");
        self.fonts.mono_small = mk(8.5, FW_NORMAL, "Consolas");
    }

    pub fn set_dpi(&mut self, dpi: u32) {
        if dpi == 0 || dpi == self.dpi {
            return;
        }
        self.dpi = dpi;
        self.scale = dpi as f32 / 96.0;
        self.ensure_fonts();
        self.update_size();
        self.invalidate();
    }

    fn update_size(&mut self) {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut r);
        }
        self.cw = r.right - r.left;
        self.ch = r.bottom - r.top;
    }

    fn invalidate(&self) {
        unsafe {
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }

    /// Перерисовать только прямоугольник — используется анимацией прокрутки.
    fn invalidate_rect(&self, r: Rect) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        let rc = RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() };
        unsafe {
            InvalidateRect(self.hwnd, &rc, 0);
        }
    }

    // ---- загрузка данных --------------------------------------------------

    fn spawn_job<F>(&self, f: F)
    where
        F: FnOnce() -> JobResult + Send + 'static,
    {
        let tx = self.tx.clone();
        let hwnd = self.hwnd;
        std::thread::spawn(move || {
            let res = f();
            let _ = tx.send(res);
            unsafe {
                PostMessageW(hwnd, WM_JOB, 0, 0);
            }
        });
    }

    pub fn open_repo(&mut self, path: String) {
        let root = path.clone();
        self.gen += 1;
        let gen = self.gen;
        self.loading_log = true;
        self.loading_detail = false;
        self.detail = None;
        self.sel_hash = None;
        self.detail_cache.clear();
        self.clear_diff();
        self.scroll = 0.0;
        self.scroll_target = 0.0;
        self.spawn_job(move || match git::open(&root) {
            Ok(repo) => {
                let refs = git::refs(&repo.root).unwrap_or_default();
                match git::log(&repo.root, None, &refs, LIMIT) {
                    Ok(mut commits) => {
                        let lanes = graph::layout(&mut commits);
                        JobResult::Log {
                            gen,
                            res: Ok(LogOk { repo, refs, commits, lanes }),
                        }
                    }
                    Err(e) => JobResult::Log { gen, res: Err(e) },
                }
            }
            Err(e) => JobResult::Log { gen, res: Err(e) },
        });
    }

    pub fn reload(&mut self) {
        let Some(repo) = &self.repo else { return };
        let root = repo.root.clone();
        self.gen += 1;
        let gen = self.gen;
        self.loading_log = true;
        let keep = self.sel_hash.clone();
        self.clear_diff();
        self.spawn_job(move || {
            let refs = git::refs(&root).unwrap_or_default();
            match git::log(&root, None, &refs, LIMIT) {
                Ok(mut commits) => {
                    let lanes = graph::layout(&mut commits);
                    let repo = git::Repo {
                        root: root.clone(),
                        name: root
                            .trim_end_matches('\\')
                            .rsplit('\\')
                            .next()
                            .unwrap_or("")
                            .to_string(),
                        branch: String::new(),
                    };
                    let _ = keep;
                    JobResult::Log { gen, res: Ok(LogOk { repo, refs, commits, lanes }) }
                }
                Err(e) => JobResult::Log { gen, res: Err(e) },
            }
        });
    }

    fn load_detail(&mut self) {
        self.file_rects.clear();        let Some(hash) = self.sel_hash.clone() else { return };
        if let Some(d) = self.detail_cache.get(&hash) {
            self.detail = Some(d.clone());
            self.loading_detail = false;
            self.expanded_h = self.expanded_height();
            self.clamp_scroll();
            return;
        }
        let Some(repo) = &self.repo else { return };
        let root = repo.root.clone();
        let merge = self
            .commits
            .get(self.sel)
            .map(|c| c.parents.len() > 1)
            .unwrap_or(false);
        self.loading_detail = true;
        self.detail = None;
        self.spawn_job(move || JobResult::Details {
            res: git::details(&root, &hash, merge),
            hash,
        });
    }

    /// Открыть diff файла выбранного коммита. Панель diff видна всегда.
    fn open_diff(&mut self, path: String, old_path: Option<String>) {
        let Some(hash) = self.sel_hash.clone() else { return };
        if self.diff_path.as_deref() == Some(path.as_str())
            && (self.diff.is_some() || self.diff_loading)
        {
            return;
        }
        let Some(repo) = &self.repo else { return };
        let root = repo.root.clone();
        let merge = self
            .commits
            .get(self.sel)
            .map(|c| c.parents.len() > 1)
            .unwrap_or(false);
        self.diff_path = Some(path.clone());
        // Сразу отсекаем возможный ответ по предыдущему файлу.
        self.diff_gen += 1;
        let gen = self.diff_gen;
        // Уже смотренный файл показываем мгновенно, без «Загрузки…».
        if let Some(d) = self.diff_cache.get(&hash, &path, old_path.as_deref()) {
            self.apply_diff(Ok(d));
            return;
        }
        self.diff = None;
        self.diff_img = None;
        self.img_click = None;
        self.set_anim(false);
        self.diff_error = None;
        self.diff_loading = true;
        self.diff_scroll = 0.0;
        self.diff_scroll_target = 0.0;
        self.diff_hscroll = 0;
        self.diff_content_w = 0;
        self.diff_jump = false;
        self.diff_heights.clear();
        self.diff_offsets.clear();
        self.clear_minimap_cache();
        self.diff_heights_w = 0;
        self.diff_runs.clear();
        self.diff_line_runs.clear();
        self.diff_marks.clear();
        self.diff_mark_lines.clear();
        self.diff_sel = None;
        self.diff_anchor = None;
        self.find_reset();
        self.spawn_job(move || {
            let res = git::diff(&root, &hash, &path, old_path.as_deref(), merge);
            JobResult::Diff { gen, hash, path, old_path, res }
        });
    }

    /// Применить готовый diff к панели. Общий путь для кеша и ответа git,
    /// чтобы сброс раскладки и подсветки не дублировался.
    fn apply_diff(&mut self, res: Result<git::Diff, String>) {
        self.diff_loading = false;
        self.img_click = None;
        self.diff_heights.clear();
        self.diff_offsets.clear();
        self.clear_minimap_cache();
        self.diff_heights_w = 0;
        self.diff_content_w = 0;
        self.diff_runs.clear();
        self.diff_line_runs.clear();
        self.diff_marks.clear();
        self.diff_mark_lines.clear();
        self.diff_sel = None;
        self.diff_anchor = None;
        self.find_reset();
        match res {
            Ok(mut d) => {
                self.diff_error = None;
                self.diff_img = d.image.take().map(ImageDiffView::new);
                let (marks, mark_lines) = inline_marks(&d.lines);
                self.diff_marks = marks;
                self.diff_mark_lines = mark_lines;
                self.diff = Some(d);
            }
            Err(e) => {
                self.diff = None;
                self.diff_img = None;
                self.diff_error = Some(e);
            }
        }
        self.sync_anim();
        self.diff_scroll = 0.0;
        self.diff_scroll_target = 0.0;
        self.diff_hscroll = 0;
        self.diff_jump = self.diff_img.is_none() && self.diff.is_some();
        self.invalidate();
    }

    /// Очистить содержимое diff. Сама панель остаётся на месте — интерфейс не
    /// прыгает, когда файл ещё не выбран.
    fn clear_diff(&mut self) {
        self.diff_sel = None;
        self.diff_anchor = None;
        self.img_click = None;
        self.file_sel = None;
        self.find_reset();
        if self.diff.is_none()
            && self.diff_img.is_none()
            && self.diff_path.is_none()
            && self.diff_error.is_none()
            && !self.diff_loading
        {
            return;
        }
        self.diff = None;
        self.diff_img = None;
        self.set_anim(false);
        self.diff_error = None;
        self.diff_path = None;
        self.diff_loading = false;
        self.diff_scroll = 0.0;
        self.diff_scroll_target = 0.0;
        self.diff_hscroll = 0;
        self.diff_content_w = 0;
        self.diff_jump = false;
        self.diff_heights.clear();
        self.diff_offsets.clear();
        self.clear_minimap_cache();
        self.diff_heights_w = 0;
        self.diff_runs.clear();
        self.diff_line_runs.clear();
        self.diff_marks.clear();
        self.diff_mark_lines.clear();
        self.diff_gen += 1;
        self.invalidate();
    }

    /// Переключить перенос строк в diff. Картинки режим не используют.
    fn toggle_diff_wrap(&mut self) {
        if self.diff_img.is_some() {
            return;
        }
        self.wrap = !self.wrap;
        self.diff_hscroll = 0;
        self.save_settings();
        self.invalidate();
    }

    fn settings(&self) -> util::Settings {
        util::Settings {
            wrap: self.wrap,
            syntax: self.syntax,
            minimap: self.minimap,
            tooltips: self.show_tooltips,
            animations: self.animations,
        }
    }

    fn save_settings(&self) {
        util::save_settings(&self.settings());
    }

    /// Включить/выключить таймер анимации GIF.
    fn set_anim(&mut self, on: bool) {
        if self.anim_on == on {
            return;
        }
        self.anim_on = on;
        unsafe {
            if on {
                SetTimer(self.hwnd, TIMER_ANIM, ANIM_TICK, std::ptr::null());
            } else {
                KillTimer(self.hwnd, TIMER_ANIM);
            }
        }
    }

    fn sync_anim(&mut self) {
        // На паузе таймер не нужен: кадры листаются вручную.
        let on = self.diff_img.as_ref().is_some_and(ImageDiffView::playing);
        self.set_anim(on);
    }

    /// Анимации интерфейса: плавная прокрутка и мигание каретки. При
    /// выключении всё рисуется сразу, без таймеров.
    fn set_caret_timer(&mut self, on: bool) {
        let on = on && self.animations;
        if self.caret_timer_on == on {
            return;
        }
        self.caret_timer_on = on;
        self.find_caret = true;
        unsafe {
            if on {
                SetTimer(self.hwnd, TIMER_CARET, CARET_TICK, std::ptr::null());
            } else {
                KillTimer(self.hwnd, TIMER_CARET);
            }
        }
    }

    /// Кеш diff чистится по таймеру: иначе картинки висят в памяти, пока
    /// приложение открыто, даже если им давно никто не пользуется.
    fn ensure_cache_timer(&mut self) {
        if self.cache_timer_on {
            return;
        }
        self.cache_timer_on = true;
        unsafe {
            SetTimer(self.hwnd, TIMER_CACHE, CACHE_TICK, std::ptr::null());
        }
    }

    pub fn on_job(&mut self) {
        while let Ok(res) = self.rx.try_recv() {
            match res {
                JobResult::Log { gen, res } => {
                    if gen != self.gen {
                        continue;
                    }
                    self.loading_log = false;
                    match res {
                        Ok(ok) => {
                            if let Some(old) = &self.repo {
                                if old.root != ok.repo.root {
                                    self.detail_cache.clear();
                                    self.diff_cache.clear();
                                }
                            }
                            // сохраняем ветку HEAD
                            let branch = self.repo.as_ref().map(|r| r.branch.clone()).unwrap_or_default();
                            let mut repo = ok.repo;
                            if repo.branch.is_empty() {
                                repo.branch = branch;
                            }
                            self.repo = Some(repo);
                            self.refs = ok.refs;
                            self.commits = ok.commits;
                            self.lanes = ok.lanes;
                            self.file_sel = None;

                            // сохраняем выбор, если коммит остался в списке
                            let mut idx = 0;
                            if let Some(h) = &self.sel_hash {
                                if let Some(p) = self.commits.iter().position(|c| &c.hash == h) {
                                    idx = p;
                                }
                            }
                            self.sel = idx;
                            self.sel_hash = self.commits.get(idx).map(|c| c.hash.clone());
                            self.detail = None;
                            self.expanded_h = self.row_h() + self.s(30.0) as f32;
                            self.clear_tooltip();
                            self.clamp_scroll();
                            self.ensure_visible();
                            self.load_detail();
                            self.opened_at = Some(SystemTime::now());
                            if let Some(r) = &self.repo {
                                self.status = format!("{} · {}", r.name, r.root);
                                let title = to_wide(&format!("{} — EasyGit", r.name));
                                unsafe {
                                    SetWindowTextW(self.hwnd, title.as_ptr());
                                }
                                util::save_last_repo(&r.root);
                            }
                        }
                        Err(e) => {
                            self.error = Some(e);
                            self.commits.clear();
                            self.refs.clear();
                            self.repo = None;
                            self.opened_at = None;
                            let title = to_wide("EasyGit");
                            unsafe {
                                SetWindowTextW(self.hwnd, title.as_ptr());
                            }
                        }
                    }
                    self.invalidate();
                }
                JobResult::Details { hash, res } => {
                    // Детали кешируем всегда: они нужны и раскрытому коммиту, и
                    // всплывающей подсказке при наведении на другой коммит.
                    if let Ok(d) = &res {
                        if self.detail_cache.len() > 400 {
                            self.detail_cache.clear();
                        }
                        self.detail_cache.insert(hash.clone(), d.clone());
                    }
                    if Some(&hash) == self.sel_hash.as_ref() {
                        self.loading_detail = false;
                        match res {
                            Ok(d) => {
                                self.detail = Some(d);
                                self.expanded_h = self.expanded_height();
                                self.clamp_scroll();
                                if self.file_sel.is_some_and(|i| i >= self.files_len()) {
                                    self.file_sel = None;
                                }
                            }
                            Err(_) => self.detail = None,
                        }
                    }
                    if self.hover_pending.as_deref() == Some(hash.as_str()) {
                        self.hover_pending = None;
                    }
                    // Если курсор всё ещё на строке этого коммита — самое время
                    // показать подсказку: детали уже в кеше.
                    self.show_tooltip_if_hovered(&hash);
                    self.invalidate();
                }
                JobResult::Diff { gen, hash, path, old_path, res } => {
                    if gen != self.diff_gen
                        || Some(&hash) != self.sel_hash.as_ref()
                        || self.diff_path.as_deref() != Some(path.as_str())
                    {
                        continue;
                    }
                    if let Ok(d) = &res {
                        self.diff_cache.insert(&hash, &path, old_path.as_deref(), d.clone());
                        self.ensure_cache_timer();
                    }
                    self.apply_diff(res);
                }
            }
        }
    }

    // ---- прокрутка --------------------------------------------------------

    fn row_h(&self) -> f32 {
        self.s(ROW_H) as f32
    }

    fn max_scroll(&self, view_h: i32) -> f32 {
        if self.commits.is_empty() {
            return 0.0;
        }
        let extra = (self.expanded_h - self.row_h()).max(0.0);
        let content = self.commits.len() as f32 * self.row_h() + extra;
        (content - view_h as f32).max(0.0)
    }

    fn clamp_scroll(&mut self) {
        let view_h = self.geom().list.h;
        let m = self.max_scroll(view_h.max(0));
        self.scroll = self.scroll.clamp(0.0, m);
        self.scroll_target = self.scroll_target.clamp(0.0, m);
    }

    /// Плавно подвести текущую прокрутку к цели. Вызывается таймером, пока
    /// позиции не совпадут, — колесо и клавиши только двигают цель.
    fn animate_scroll(&mut self) {
        let before = (self.scroll.round() as i32, self.diff_scroll.round() as i32);
        let ds = self.scroll_target - self.scroll;
        let dd = self.diff_scroll_target - self.diff_scroll;
        let mut moving = false;
        if ds.abs() > SCROLL_SNAP {
            self.scroll += ds * SCROLL_EASE;
            moving = true;
        } else {
            self.scroll = self.scroll_target;
        }
        if dd.abs() > SCROLL_SNAP {
            self.diff_scroll += dd * SCROLL_EASE;
            moving = true;
        } else {
            self.diff_scroll = self.diff_scroll_target;
        }
        if !moving {
            unsafe {
                KillTimer(self.hwnd, TIMER_SCROLL);
            }
        }
        // На экране позиции округляются до пикселя: если сдвиг ещё не дал
        // нового пикселя, кадр рисовать незачем. Перерисовываем только ту
        // панель, которая сдвинулась, — вторая остаётся как была.
        let after = (self.scroll.round() as i32, self.diff_scroll.round() as i32);
        if after != before || !moving {
            let g = self.geom();
            let list_moved = after.0 != before.0;
            let diff_moved = after.1 != before.1;
            // Подсказка и меню рисуются поверх панелей — частичный кадр
            // затёр бы их, поэтому в этом случае перерисовываем всё окно.
            if self.tooltip.is_some() || self.menu.is_some() {
                self.invalidate();
            } else if list_moved && diff_moved {
                self.invalidate();
            } else if list_moved {
                self.invalidate_rect(g.list);
            } else if diff_moved {
                self.invalidate_rect(g.diff_body);
            }
        }
    }

    fn start_scroll_anim(&mut self) {
        if !self.animations {
            self.scroll = self.scroll_target;
            self.diff_scroll = self.diff_scroll_target;
            return;
        }
        if (self.scroll - self.scroll_target).abs() > SCROLL_SNAP
            || (self.diff_scroll - self.diff_scroll_target).abs() > SCROLL_SNAP
        {
            unsafe {
                SetTimer(self.hwnd, TIMER_SCROLL, SCROLL_TICK, std::ptr::null());
            }
        }
    }

    /// Остановить плавную прокрутку там, где она сейчас: перетаскивание
    /// бегунка и выделение текста не должны воевать с анимацией.
    fn stop_scroll_anim(&mut self) {
        self.scroll_target = self.scroll;
        self.diff_scroll_target = self.diff_scroll;
        unsafe {
            KillTimer(self.hwnd, TIMER_SCROLL);
        }
    }

    fn ensure_visible(&mut self) {
        let view_h = self.geom().list.h.max(0);
        let top = self.sel as f32 * self.row_h();
        let bottom = top + self.row_h();
        let mut target = self.scroll_target;
        if top < target {
            target = top;
        } else if bottom > target + view_h as f32 {
            target = bottom - view_h as f32;
        }
        self.scroll_target = target;
        self.clamp_scroll();
        self.start_scroll_anim();
    }

    /// Сколько файлов у выбранного коммита (0, пока детали не загрузились).
    fn files_len(&self) -> usize {
        self.detail.as_ref().map(|d| d.files.len()).unwrap_or(0)
    }

    /// Высота раскрытого блока по известным данным. Совпадает с `draw_expanded`
    /// и позволяет прокручивать фокус по файлам до первой отрисовки.
    fn expanded_height(&self) -> f32 {
        let n = self.files_len();
        let files_h = if n == 0 { self.s(18.0) } else { n as i32 * self.s(22.0) };
        self.row_h() + (self.s(6.0) + files_h + self.s(8.0)) as f32
    }

    /// Прокрутить список так, чтобы строка файла `i` была видна. Позиция
    /// считается по геометрии раскрытого блока, а не по `file_rects`: те
    /// заполняются только во время отрисовки.
    fn ensure_file_visible(&mut self, i: usize) {
        self.expanded_h = self.expanded_height();
        let g = self.geom();
        let view = g.list.h as f32;
        if view <= 0.0 {
            return;
        }
        let row_h = self.row_h();
        let file_row_h = self.s(22.0) as f32;
        let top = self.sel as f32 * row_h + row_h + self.s(6.0) as f32 + i as f32 * file_row_h;
        let bottom = top + file_row_h;
        let mut target = self.scroll_target;
        if top < target {
            target = top;
        } else if bottom > target + view {
            target = bottom - view;
        }
        let max = self.max_scroll(g.list.h);
        self.scroll_target = target.clamp(0.0, max);
        self.start_scroll_anim();
        self.invalidate();
    }

    fn set_file_focus(&mut self, i: usize) {
        self.file_sel = Some(i);
        self.ensure_file_visible(i);
    }

    /// ↓: файлы текущего коммита, с последнего — к следующему коммиту.
    fn nav_down(&mut self) {
        let n = self.files_len();
        if n == 0 {
            if !self.commits.is_empty() {
                self.select((self.sel + 1).min(self.commits.len() - 1));
            }
            return;
        }
        match self.file_sel {
            Some(i) if i + 1 < n => self.set_file_focus(i + 1),
            Some(_) => {
                if self.sel + 1 < self.commits.len() {
                    self.select(self.sel + 1);
                }
            }
            None => self.set_file_focus(0),
        }
    }

    /// ↑: файлы текущего коммита, с первого — к предыдущему коммиту.
    fn nav_up(&mut self) {
        let n = self.files_len();
        if n == 0 {
            if self.sel > 0 {
                self.select(self.sel - 1);
            }
            return;
        }
        match self.file_sel {
            Some(i) if i > 0 => self.set_file_focus(i - 1),
            _ => {
                if self.sel > 0 {
                    self.select(self.sel - 1);
                }
            }
        }
    }

    /// Tab / Shift+Tab: циклический переход по файлам текущего коммита.
    fn nav_tab(&mut self, back: bool) {
        let n = self.files_len();
        if n == 0 {
            return;
        }
        let next = match self.file_sel {
            None => {
                if back {
                    n - 1
                } else {
                    0
                }
            }
            Some(i) => {
                if back {
                    (i + n - 1) % n
                } else {
                    (i + 1) % n
                }
            }
        };
        self.set_file_focus(next);
    }

    /// Enter: открыть diff файла под фокусом (или первый файл коммита).
    fn open_focused_file(&mut self) {
        let n = self.files_len();
        if n == 0 {
            return;
        }
        let i = self.file_sel.unwrap_or(0).min(n - 1);
        self.set_file_focus(i);
        let Some(f) = self.detail.as_ref().and_then(|d| d.files.get(i)) else { return };
        let path = f.path.clone();
        let old = f.old_path.clone();
        self.open_diff(path, old);
    }

    fn select(&mut self, i: usize) {
        if i >= self.commits.len() || i == self.sel && self.detail.is_some() {
            return;
        }
        self.clear_tooltip();
        if i != self.sel {
            self.clear_diff();
        }
        self.sel = i;
        self.file_sel = None;
        self.file_rects.clear();
        // Пока детали не загрузились, резервируем место под строку «загрузка».
        self.expanded_h = self.row_h() + self.s(30.0) as f32;
        self.sel_hash = self.commits.get(i).map(|c| c.hash.clone());
        self.ensure_visible();
        self.load_detail();
        self.expanded_h = self.expanded_height();
        self.clamp_scroll();
        self.invalidate();
    }
}

// ---------------------------------------------------------------------------
// Геометрия
// ---------------------------------------------------------------------------

impl App {
    fn geom(&self) -> Geom {
        let hh = self.s(HEADER_H);
        let fh = self.s(FOOTER_H);
        let top = hh;
        let body_h = (self.ch - hh - fh).max(0);

        let diff_min = self.s(DIFF_MIN_W);
        let left_min = self.s(LEFT_MIN_W);
        let max = (self.cw - left_min).max(diff_min);
        let want = if self.diff_w > 0.0 {
            self.s(self.diff_w)
        } else {
            (self.cw as f32 * DIFF_W_RATIO).round() as i32
        };
        let diff_w = want
            .clamp(diff_min.min(max), max.max(diff_min))
            .min(self.cw);
        let center = Rect::new(0, top, (self.cw - diff_w).max(0), body_h);

        let btn_h = self.s(28.0);
        let btn_open_w = self.s(128.0);
        let btn_ref_w = self.s(96.0);
        let btn_y = self.s(9.0);
        let ctrl_w = self.s(46.0);
        let ctrl_x = self.cw - ctrl_w * 3;
        let btn_settings = Rect::new(ctrl_x - ctrl_w, 0, ctrl_w, hh);
        let btn_open = Rect::new(
            btn_settings.x - self.s(10.0) - btn_open_w,
            btn_y,
            btn_open_w,
            btn_h,
        );
        let btn_refresh = Rect::new(btn_open.x - self.s(8.0) - btn_ref_w, btn_y, btn_ref_w, btn_h);
        let btn_min = Rect::new(ctrl_x, 0, ctrl_w, hh);
        let btn_max = Rect::new(ctrl_x + ctrl_w, 0, ctrl_w, hh);
        let btn_close = Rect::new(ctrl_x + ctrl_w * 2, 0, ctrl_w, hh);

        let head_h = self.s(30.0);
        let center_head = Rect::new(center.x, center.y, center.w, head_h);
        let list = Rect::new(
            center.x,
            center.y + head_h,
            center.w,
            (center.h - head_h).max(0),
        );

        let diff = Rect::new(center.right(), top, diff_w, body_h);
        let split_diff = Rect::new(diff.x - self.s(3.0), diff.y, self.s(6.0), diff.h);
        let diff_head_h = self.s(44.0).min(diff.h);
        let diff_head = Rect::new(diff.x, diff.y, diff.w, diff_head_h);
        // Панель поиска живёт между шапкой diff и телом и сдвигает тело вниз.
        let find_h = if self.find_open && self.diff_path.is_some() {
            self.s(28.0).min((diff.h - diff_head_h).max(0))
        } else {
            0
        };
        let diff_find = Rect::new(diff.x, diff.y + diff_head_h, diff.w, find_h);
        let diff_find_close = Rect::new(
            diff.right() - self.s(30.0),
            diff_find.y + (find_h - self.s(18.0)).max(0) / 2,
            self.s(20.0),
            self.s(18.0),
        );
        let find_next = Rect::new(
            diff_find_close.x - self.s(21.0),
            diff_find_close.y,
            self.s(19.0),
            self.s(18.0),
        );
        let find_prev = Rect::new(find_next.x - self.s(21.0), find_next.y, self.s(19.0), self.s(18.0));
        let diff_body = Rect::new(
            diff.x,
            diff.y + diff_head_h + find_h,
            diff.w,
            (diff.h - diff_head_h - find_h).max(0),
        );
        let btn_diff_close = Rect::new(
            diff.right() - self.s(34.0),
            diff.y + self.s(4.0),
            self.s(26.0),
            self.s(20.0),
        );
        let btn_diff_wrap = Rect::new(
            btn_diff_close.x - self.s(28.0),
            btn_diff_close.y,
            self.s(26.0),
            self.s(20.0),
        );

        // Управление картинкой занимает место кнопки переноса и тянется влево.
        // Для анимированного GIF справа добавляется покадровая группа.
        let image_open = self.diff_img.is_some();
        let img_anim = self.diff_img.as_ref().is_some_and(|i| i.animated());
        let img_y = btn_diff_close.y;
        let img_h = self.s(20.0);
        let img_right = btn_diff_close.x - self.s(6.0);
        let mut img_frame_label = Rect::new(0, 0, 0, 0);
        let mut img_prev = Rect::new(0, 0, 0, 0);
        let mut img_play = Rect::new(0, 0, 0, 0);
        let mut img_next = Rect::new(0, 0, 0, 0);
        let mut zoom_anchor = img_right;
        if image_open && img_anim {
            img_next = Rect::new(img_right - self.s(20.0), img_y, self.s(20.0), img_h);
            img_play = Rect::new(img_next.x - self.s(2.0) - self.s(24.0), img_y, self.s(24.0), img_h);
            img_prev = Rect::new(img_play.x - self.s(2.0) - self.s(20.0), img_y, self.s(20.0), img_h);
            img_frame_label =
                Rect::new(img_prev.x - self.s(4.0) - self.s(66.0), img_y, self.s(66.0), img_h);
            zoom_anchor = img_frame_label.x - self.s(4.0);
        }
        let img_zoom_reset = Rect::new(zoom_anchor - self.s(46.0), img_y, self.s(46.0), img_h);
        let img_zoom_in =
            Rect::new(img_zoom_reset.x - self.s(2.0) - self.s(20.0), img_y, self.s(20.0), img_h);
        let img_zoom_out =
            Rect::new(img_zoom_in.x - self.s(2.0) - self.s(20.0), img_y, self.s(20.0), img_h);
        let img_zoom_label =
            Rect::new(img_zoom_out.x - self.s(4.0) - self.s(36.0), img_y, self.s(36.0), img_h);

        let empty_open = Rect::new(
            self.cw / 2 - self.s(80.0),
            self.ch / 2 - self.s(70.0) + self.s(114.0),
            self.s(160.0),
            self.s(34.0),
        );

        Geom {
            header: Rect::new(0, 0, self.cw, hh),
            footer: Rect::new(0, self.ch - fh, self.cw, fh),
            center,
            center_head,
            list,
            diff,
            diff_head,
            diff_find,
            diff_find_close,
            find_prev,
            find_next,
            diff_body,
            split_diff,
            btn_diff_close,
            btn_diff_wrap,
            img_zoom_label,
            img_zoom_out,
            img_zoom_in,
            img_zoom_reset,
            img_frame_label,
            img_prev,
            img_play,
            img_next,
            btn_open,
            btn_refresh,
            btn_settings,
            btn_min,
            btn_max,
            btn_close,
            empty_open,
        }
    }

    fn diff_content_h(&self) -> f32 {
        self.diff_offsets.last().copied().unwrap_or(0) as f32 + self.s(8.0) as f32
    }

    /// Строка diff, в которую попадает вертикальная координата содержимого.
    fn diff_line_at(&self, y: f32) -> usize {
        let n = self.diff_heights.len();
        if n == 0 {
            return 0;
        }
        let idx = self.diff_offsets.partition_point(|&o| (o as f32) <= y);
        idx.saturating_sub(1).min(n - 1)
    }

    /// Ширина текстовой области diff (без номеров, миникарты и скроллбара).
    fn diff_text_w(&self, body: Rect) -> i32 {
        let text_x = body.x + self.s(82.0);
        let reserve = self.minimap && self.diff.is_some() && body.h >= self.s(80.0);
        (body.right() - if reserve { self.s(34.0) } else { self.s(18.0) } - text_x).max(0)
    }

    /// Насколько текст шире области — предел горизонтальной прокрутки.
    /// Значение в логических px, как и сам сдвиг.
    fn diff_hscroll_max(&self, body: Rect) -> i32 {
        if self.wrap || self.diff_img.is_some() {
            return 0;
        }
        let phys = (self.diff_content_w - self.diff_text_w(body)).max(0);
        (phys as f32 / self.scale).round() as i32
    }

    /// Тонкий горизонтальный скроллбар у нижнего края diff_body.
    fn hscrollbar(&self, body: Rect) -> Option<(Rect, Rect)> {
        let max = self.diff_hscroll_max(body);
        if max <= 0 || body.h < self.s(40.0) {
            return None;
        }
        let left = body.x + self.s(82.0);
        let track = Rect::new(
            left,
            body.bottom() - self.s(7.0),
            (body.right() - self.s(24.0) - left).max(0),
            self.s(4.0),
        );
        if track.w < self.s(30.0) {
            return None;
        }
        let view = (self.diff_text_w(body) as f32 / self.scale).round().max(1.0) as i32;
        let ratio = view as f32 / (view + max) as f32;
        let tw = (track.w as f32 * ratio)
            .max(self.s(24.0) as f32)
            .min(track.w as f32) as i32;
        let range = (track.w - tw).max(1) as f32;
        let pos = (self.diff_hscroll as f32 / max as f32).clamp(0.0, 1.0);
        let tx = track.x + (range * pos).round() as i32;
        Some((track, Rect::new(tx, track.y, tw, track.h)))
    }

    fn hscroll_to(&mut self, x: i32, body: Rect) {
        let max = self.diff_hscroll_max(body);
        if max <= 0 {
            return;
        }
        let Some((track, thumb)) = self.hscrollbar(body) else { return };
        let range = (track.w - thumb.w).max(1) as f32;
        let ratio = ((x - track.x) as f32 - thumb.w as f32 / 2.0) / range;
        self.diff_hscroll = (ratio.clamp(0.0, 1.0) * max as f32).round() as i32;
    }

    /// Сдвиг текста по горизонтали в физических px (с ограничением).
    fn diff_hx(&self, body: Rect) -> i32 {
        self.s(self.diff_hscroll as f32)
            .min((self.diff_content_w - self.diff_text_w(body)).max(0))
    }

    /// Выделение, приведённое к границам текущего diff.
    fn diff_sel_ordered(&self) -> Option<(DiffPos, DiffPos)> {
        let (p, q) = self.diff_sel?;
        let n = self.diff.as_ref().map(|d| d.lines.len()).unwrap_or(0);
        if n == 0 {
            return None;
        }
        let clamp = |pos: DiffPos| -> DiffPos {
            let line = pos.0.min(n - 1);
            let len = self.diff.as_ref().map(|d| d.lines[line].text.len()).unwrap_or(0);
            (line, pos.1.min(len))
        };
        let p = clamp(p);
        let q = clamp(q);
        Some(if p <= q { (p, q) } else { (q, p) })
    }

    fn diff_sel_nonempty(&self) -> bool {
        self.diff_sel_ordered().is_some_and(|(a, b)| a != b)
    }

    /// Байтовый диапазон выделения внутри строки `i` (если она выделена).
    fn diff_sel_parts(&self, i: usize) -> Option<(usize, usize)> {
        let ((sl, sb), (el, eb)) = self.diff_sel_ordered()?;
        if i < sl || i > el {
            return None;
        }
        let len = self.diff.as_ref()?.lines.get(i)?.text.len();
        let a = if i == sl { sb } else { 0 };
        let b = if i == el { eb } else { len };
        Some((a.min(len), b.min(len)))
    }

    /// Верх строки diff в клиентских координатах.
    fn diff_line_top(&self, i: usize) -> i32 {
        let body = self.geom().diff_body;
        let mut top = body.y + self.s(4.0) - self.diff_scroll.round() as i32;
        let n = i.min(self.diff_heights.len());
        for &h in &self.diff_heights[..n] {
            top += h;
        }
        top
    }

    /// Позиция текста под точкой: строка и байтовое смещение, с учётом
    /// переноса, горизонтальной прокрутки и раскладки фрагментов.
    fn diff_pos_at(&self, x: i32, y: i32) -> Option<DiffPos> {
        let body = self.geom().diff_body;
        if !body.contains(x, y) {
            return None;
        }
        let d = self.diff.as_ref()?;
        let i = self.diff_line_at_y(y)?;
        let line = d.lines.get(i)?;
        let line_h = self.s(16.0).max(1);
        let top = self.diff_line_top(i);
        let sub = ((y - top).max(0) / line_h) as i32;
        let cw = self.diff_cw.max(1);
        let (rs, rn) = self.diff_line_runs.get(i).copied().unwrap_or((0, 0));
        let runs = &self.diff_runs[rs as usize..(rs + rn) as usize];
        let text_x = body.x + self.s(82.0);
        let local = x - text_x + self.diff_hx(body);
        let row_y = sub * line_h;
        let mut last_end: Option<usize> = None;
        for run in runs.iter().filter(|r| r.y == row_y) {
            let sx = run.x;
            let ex = sx + cells_width(&line.text[run.start as usize..run.end as usize], cw);
            if local < sx {
                return Some((i, run.start as usize));
            }
            if local < ex {
                let cells = ((local - sx) / cw).max(0);
                let off = byte_at_cells(&line.text, run.start as usize, run.end as usize, cells);
                return Some((i, off));
            }
            last_end = Some(run.end as usize);
        }
        if let Some(end) = last_end {
            return Some((i, end));
        }
        Some((i, if sub == 0 { 0 } else { line.text.len() }))
    }

    /// Экранный X начала фрагмента строки с учётом горизонтальной прокрутки.
    fn diff_run_screen_x(&self, text_x: i32, run: &DiffRun, hx: i32) -> i32 {
        text_x + run.x - hx
    }

    /// Индекс строки diff по Y с учётом прокрутки. Ниже последней строки — None.
    fn diff_line_at_y(&self, y: i32) -> Option<usize> {
        if self.diff.is_none() || self.diff_heights.is_empty() {
            return None;
        }
        let body = self.geom().diff_body;
        let mut top = body.y + self.s(4.0) - self.diff_scroll.round() as i32;
        for (i, &h) in self.diff_heights.iter().enumerate() {
            if y < top + h {
                return Some(i);
            }
            top += h;
        }
        None
    }

    /// Строка diff под точкой. Миникарта и полоса прокрутки справа не в счёт.
    fn scrollbar(&self, area: Rect, content: f32, scroll: f32) -> Option<(Rect, Rect)> {
        if content <= area.h as f32 || area.h <= 0 {
            return None;
        }
        let track = Rect::new(area.right() - self.s(10.0), area.y + self.s(4.0), self.s(6.0), area.h - self.s(8.0));
        let ratio = area.h as f32 / content;
        let th = (track.h as f32 * ratio).max(self.s(30.0) as f32);
        let maxs = (content - area.h as f32).max(1.0);
        let pos = (scroll / maxs).clamp(0.0, 1.0);
        let ty = track.y as f32 + (track.h as f32 - th) * pos;
        Some((track, Rect::new(track.x, ty as i32, track.w, th as i32)))
    }

    /// Миникарта diff: узкая полоса слева от скроллбара. Видна, только когда
    /// содержимое длиннее области и высоты строк уже измерены.
    fn mini_rect(&self, body: Rect) -> Option<Rect> {
        if !self.minimap || self.diff.is_none() || body.h < self.s(80.0) {
            return None;
        }
        if self.diff_content_h() <= body.h as f32 {
            return None;
        }
        Some(Rect::new(
            body.right() - self.s(22.0),
            body.y + self.s(4.0),
            self.s(12.0),
            (body.h - self.s(8.0)).max(1),
        ))
    }

    fn mini_scroll_to(&mut self, y: i32, g: &Geom) {
        let Some(mm) = self.mini_rect(g.diff_body) else { return };
        let content = self.diff_content_h();
        let maxs = (content - g.diff_body.h as f32).max(0.0);
        let ratio = ((y - mm.y) as f32 / mm.h.max(1) as f32).clamp(0.0, 1.0);
        let target = (ratio * content - g.diff_body.h as f32 * 0.5).clamp(0.0, maxs);
        // Миникарту таскают мышью — здесь важнее отзывчивость, чем плавность.
        self.diff_scroll = target;
        self.diff_scroll_target = target;
    }

    /// Область самого рисунка внутри стороны превью (над ней — подпись).
    fn image_pic_area(&self, area: Rect) -> Rect {
        let label_h = self.s(22.0);
        Rect::new(area.x, area.y + label_h, area.w, (area.h - label_h).max(0))
    }

    /// Прямоугольники сторон превью: рядом, если панель широкая, иначе
    /// друг под другом. Общая раскладка для отрисовки и попаданий мыши.
    fn image_areas(&self, inner: Rect, n: usize) -> Vec<Rect> {
        let gap = self.s(14.0);
        if n == 2 {
            if inner.w >= self.s(460.0) {
                let cw = (inner.w - gap) / 2;
                vec![
                    Rect::new(inner.x, inner.y, cw, inner.h),
                    Rect::new(inner.x + cw + gap, inner.y, (inner.w - cw - gap).max(0), inner.h),
                ]
            } else {
                let ch = (inner.h - gap) / 2;
                vec![
                    Rect::new(inner.x, inner.y, inner.w, ch),
                    Rect::new(inner.x, inner.y + ch + gap, inner.w, (inner.h - ch - gap).max(0)),
                ]
            }
        } else {
            vec![inner]
        }
    }

    /// Общий масштаб «вписать»: относительные размеры версий сохраняются.
    fn image_fit(&self, sides: &[ImageSide], areas: &[Rect]) -> f32 {
        let mut fit = f32::INFINITY;
        for (side, area) in sides.iter().zip(areas) {
            if let Some(v) = side.view {
                let ia = self.image_pic_area(*area);
                if ia.w > 0 && ia.h > 0 && v.w > 0 && v.h > 0 {
                    fit = fit
                        .min(ia.w as f32 / v.w as f32)
                        .min(ia.h as f32 / v.h as f32);
                }
            }
        }
        if !fit.is_finite() || fit <= 0.0 {
            return 1.0;
        }
        // Крошечные иконки не раздуваем до мыла.
        fit.min(3.0)
    }

    /// Предел панорамы в базовых пикселях: обе версии должны оставаться в
    /// своих областях (по более тесной оси).
    fn image_pan_limit(
        &self,
        sides: &[ImageSide],
        areas: &[Rect],
        fit: f32,
        zoom: f32,
    ) -> (f32, f32) {
        let z = zoom.max(0.01);
        let mut lx = f32::INFINITY;
        let mut ly = f32::INFINITY;
        for (side, area) in sides.iter().zip(areas) {
            let Some(v) = side.view else { continue };
            let ia = self.image_pic_area(*area);
            let sw = v.w as f32 * fit * z;
            let sh = v.h as f32 * fit * z;
            lx = lx.min(((sw - ia.w as f32) / 2.0).max(0.0) / z);
            ly = ly.min(((sh - ia.h as f32) / 2.0).max(0.0) / z);
        }
        if !lx.is_finite() {
            lx = 0.0;
        }
        if !ly.is_finite() {
            ly = 0.0;
        }
        (lx, ly)
    }

    /// Раскладка картинки для текущего тела diff: стороны, области и «вписать».
    fn image_layout(&self, body: Rect) -> Option<(Vec<ImageSide<'_>>, Vec<Rect>, f32)> {
        let img = self.diff_img.as_ref()?;
        let inner = body.inset(self.s(14.0));
        if inner.w <= 0 || inner.h <= 0 {
            return None;
        }
        let sides = image_sides(img);
        if sides.is_empty() {
            return None;
        }
        let areas = self.image_areas(inner, sides.len());
        let fit = self.image_fit(&sides, &areas);
        Some((sides, areas, fit))
    }

    /// Подогнать сохранённые зум/панораму под текущую раскладку.
    fn image_clamp_state(&mut self, body: Rect) {
        let fit;
        let zoom;
        let pan_x;
        let pan_y;
        let lx;
        let ly;
        {
            let Some(img) = self.diff_img.as_ref() else { return };
            let inner = body.inset(self.s(14.0));
            if inner.w <= 0 || inner.h <= 0 {
                return;
            }
            let sides = image_sides(img);
            if sides.is_empty() {
                return;
            }
            let areas = self.image_areas(inner, sides.len());
            fit = self.image_fit(&sides, &areas);
            zoom = img.zoom.clamp(1.0, IMG_ZOOM_MAX);
            pan_x = img.pan_x;
            pan_y = img.pan_y;
            let (a, b) = self.image_pan_limit(&sides, &areas, fit, zoom);
            lx = a;
            ly = b;
        }
        if let Some(v) = self.diff_img.as_mut() {
            v.zoom = zoom;
            if zoom <= 1.0001 {
                v.pan_x = 0.0;
                v.pan_y = 0.0;
            } else {
                v.pan_x = pan_x.clamp(-lx, lx);
                v.pan_y = pan_y.clamp(-ly, ly);
            }
        }
    }

    /// Зум вокруг курсора: точка под мышью остаётся на месте.
    fn image_zoom_at(&mut self, x: i32, y: i32, factor: f32) {
        let g = self.geom();
        if self.diff_img.is_none() {
            return;
        }
        let zoom;
        let pan_x;
        let pan_y;
        let lx;
        let ly;
        let qx;
        let qy;
        {
            let Some((sides, areas, fit)) = self.image_layout(g.diff_body) else { return };
            let Some(area) = areas
                .iter()
                .find(|a| self.image_pic_area(**a).contains(x, y))
                .copied()
            else {
                return;
            };
            let ia = self.image_pic_area(area);
            qx = (x - (ia.x + ia.w / 2)) as f32;
            qy = (y - (ia.y + ia.h / 2)) as f32;
            let Some(img) = self.diff_img.as_ref() else { return };
            zoom = (img.zoom * factor).clamp(1.0, IMG_ZOOM_MAX);
            pan_x = img.pan_x;
            pan_y = img.pan_y;
            let (a, b) = self.image_pan_limit(&sides, &areas, fit, zoom);
            lx = a;
            ly = b;
        }
        let old = self.diff_img.as_ref().map(|v| v.zoom).unwrap_or(1.0).max(0.01);
        let mut npx = qx / zoom - qx / old + pan_x;
        let mut npy = qy / zoom - qy / old + pan_y;
        if zoom <= 1.0001 {
            npx = 0.0;
            npy = 0.0;
        } else {
            npx = npx.clamp(-lx, lx);
            npy = npy.clamp(-ly, ly);
        }
        if let Some(v) = self.diff_img.as_mut() {
            v.zoom = zoom;
            v.pan_x = npx;
            v.pan_y = npy;
        }
        self.invalidate();
    }

    /// Клавиатурный зум — вокруг центра первой картинки.
    fn image_zoom_step(&mut self, factor: f32) {
        let g = self.geom();
        let Some((_, areas, _)) = self.image_layout(g.diff_body) else { return };
        let Some(area) = areas.first().copied() else { return };
        let ia = self.image_pic_area(area);
        self.image_zoom_at(ia.x + ia.w / 2, ia.y + ia.h / 2, factor);
    }

    fn image_zoom_reset(&mut self) {
        if let Some(v) = self.diff_img.as_mut() {
            v.zoom = 1.0;
            v.pan_x = 0.0;
            v.pan_y = 0.0;
        }
        self.invalidate();
    }

    /// Пауза/плей анимации GIF с текущего кадра.
    fn image_toggle_pause(&mut self) {
        let now = Instant::now();
        let Some(img) = self.diff_img.as_mut() else { return };
        if !img.animated() {
            return;
        }
        if img.paused {
            img.play(now);
        } else {
            img.paused = true;
        }
        self.sync_anim();
        self.invalidate();
    }

    /// Ручной шаг по кадрам: ставит анимацию на паузу.
    fn image_step_frame(&mut self, delta: i64) {
        let now = Instant::now();
        let changed = self.diff_img.as_mut().is_some_and(|img| img.step(delta, now));
        if changed {
            self.sync_anim();
            self.invalidate();
        }
    }

    fn hit_test(&self, x: i32, y: i32) -> Hover {
        let g = self.geom();
        if g.btn_close.contains(x, y) {
            return Hover::BtnClose;
        }
        if g.btn_max.contains(x, y) {
            return Hover::BtnMax;
        }
        if g.btn_min.contains(x, y) {
            return Hover::BtnMin;
        }
        if g.btn_settings.contains(x, y) {
            return Hover::BtnSettings;
        }
        if self.repo.is_none() {
            if g.empty_open.contains(x, y) {
                return Hover::EmptyOpen;
            }
            if g.btn_open.contains(x, y) {
                return Hover::BtnOpen;
            }
            return Hover::None;
        }
        if g.btn_open.contains(x, y) {
            return Hover::BtnOpen;
        }
        if g.btn_refresh.contains(x, y) {
            return Hover::BtnRefresh;
        }
        if g.diff.h > 0 && g.split_diff.contains(x, y) {
            return Hover::SplitDiff;
        }
        // панель diff
        if g.diff.h > 0 {
            if self.diff_path.is_some() && g.btn_diff_close.contains(x, y) {
                return Hover::BtnDiffClose;
            }
            if self.diff_path.is_some()
                && self.diff_img.is_none()
                && g.btn_diff_wrap.contains(x, y)
            {
                return Hover::BtnDiffWrap;
            }
            if self.diff_path.is_some() && self.diff_img.is_some() {
                if g.img_zoom_out.contains(x, y) {
                    return Hover::BtnImgZoomOut;
                }
                if g.img_zoom_in.contains(x, y) {
                    return Hover::BtnImgZoomIn;
                }
                if g.img_zoom_reset.contains(x, y) {
                    return Hover::BtnImgReset;
                }
                if g.img_prev.contains(x, y) {
                    return Hover::BtnImgPrev;
                }
                if g.img_play.contains(x, y) {
                    return Hover::BtnImgPlay;
                }
                if g.img_next.contains(x, y) {
                    return Hover::BtnImgNext;
                }
            }
            if g.diff_find.h > 0 && g.diff_find_close.contains(x, y) {
                return Hover::BtnFindClose;
            }
            if g.diff_find.h > 0 && g.find_prev.contains(x, y) {
                return Hover::FindPrev;
            }
            if g.diff_find.h > 0 && g.find_next.contains(x, y) {
                return Hover::FindNext;
            }
            if g.diff.contains(x, y) {
                if let Some((track, _)) = self.hscrollbar(g.diff_body) {
                    let zone = Rect::new(
                        track.x,
                        track.y - self.s(3.0),
                        track.w,
                        track.h + self.s(6.0),
                    );
                    if zone.contains(x, y) {
                        return Hover::ThumbDiffH;
                    }
                }
                if let Some(mm) = self.mini_rect(g.diff_body) {
                    if mm.contains(x, y) {
                        return Hover::MiniDiff;
                    }
                }
                let content = self.diff_content_h();
                if let Some((_, thumb)) = self.scrollbar(g.diff_body, content, self.diff_scroll) {
                    let zone = Rect::new(
                        g.diff_body.right() - self.s(14.0),
                        thumb.y,
                        self.s(14.0),
                        thumb.h,
                    );
                    if zone.contains(x, y) {
                        return Hover::ThumbDiff;
                    }
                }
                // По увеличенной картинке таскаем панораму.
                if self.diff_img.as_ref().is_some_and(|v| v.zoom > 1.0001) {
                    if let Some((_, areas, _)) = self.image_layout(g.diff_body) {
                        if areas.iter().any(|a| self.image_pic_area(*a).contains(x, y)) {
                            return Hover::ImgPan;
                        }
                    }
                }
                return Hover::None;
            }
        }
        // история: раскрытый блок выбранного коммита и сами коммиты
        if g.list.contains(x, y) {
            if let Some(i) = self.file_rects.iter().position(|r| r.contains(x, y)) {
                return Hover::FileRow(i);
            }
            let extra = (self.expanded_h - self.row_h()).max(0.0);
            let content = self.commits.len() as f32 * self.row_h() + extra;
            if let Some((_, thumb)) = self.scrollbar(g.list, content, self.scroll) {
                let zone = Rect::new(g.list.right() - self.s(14.0), thumb.y, self.s(14.0), thumb.h);
                if zone.contains(x, y) {
                    return Hover::ThumbMain;
                }
            }
            let cy = (y - g.list.y) as f32 + self.scroll;
            let row_h = self.row_h();
            let sel_top = self.sel as f32 * row_h;
            let sel_end = sel_top + self.expanded_h.max(row_h);
            let idx: i32 = if cy < sel_top {
                (cy / row_h).floor() as i32
            } else if cy < sel_end {
                if cy < sel_top + row_h {
                    self.sel as i32
                } else {
                    -1
                }
            } else {
                self.sel as i32 + 1 + ((cy - sel_end) / row_h).floor() as i32
            };
            if idx >= 0 && (idx as usize) < self.commits.len() {
                return Hover::Row(idx as usize);
            }
            return Hover::None;
        }
        Hover::None
    }
}

// ---------------------------------------------------------------------------
// Отрисовка
// ---------------------------------------------------------------------------

impl App {
    pub fn paint(&mut self) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(self.hwnd, &mut ps);
            if hdc.is_null() {
                return;
            }
            let had_buffer = !self.bb_bmp.is_null()
                && self.bb_w == self.cw
                && self.bb_h == self.ch;
            self.ensure_backbuffer(hdc);
            if !self.bb_dc.is_null() {
                // При анимации прокрутки перерисовывается только её панель:
                // остальное в буфере уже актуально. Новый буфер требует
                // полной отрисовки, иначе на нём останутся чёрные области.
                let mut dirty = Rect::new(
                    ps.rcPaint.left,
                    ps.rcPaint.top,
                    ps.rcPaint.right - ps.rcPaint.left,
                    ps.rcPaint.bottom - ps.rcPaint.top,
                );
                if !had_buffer {
                    dirty = Rect::new(0, 0, self.cw, self.ch);
                }
                let mut p = Painter::new(self.bb_dc, self.fonts.ui);
                self.draw(&mut p, dirty);
                p.finish();
                BitBlt(
                    hdc,
                    dirty.x,
                    dirty.y,
                    dirty.w,
                    dirty.h,
                    self.bb_dc,
                    dirty.x,
                    dirty.y,
                    SRCCOPY,
                );
            }
            EndPaint(self.hwnd, &ps);
        }
    }

    fn destroy_backbuffer(&mut self) {
        if self.bb_dc.is_null() {
            return;
        }
        unsafe {
            if !self.bb_bmp.is_null() {
                SelectObject(self.bb_dc, self.bb_old);
                DeleteObject(HGDIOBJ(self.bb_bmp.0));
            }
            DeleteDC(self.bb_dc);
        }
        self.bb_dc = HDC::NULL;
        self.bb_bmp = HBITMAP::NULL;
        self.bb_old = HGDIOBJ::NULL;
        self.bb_w = 0;
        self.bb_h = 0;
    }

    fn ensure_backbuffer(&mut self, hdc: HDC) {
        if self.cw <= 0 || self.ch <= 0 {
            return;
        }
        if self.bb_dc.is_null() {
            self.bb_dc = unsafe { CreateCompatibleDC(hdc) };
        }
        if self.bb_w != self.cw || self.bb_h != self.ch {
            unsafe {
                if !self.bb_bmp.is_null() {
                    SelectObject(self.bb_dc, self.bb_old);
                    DeleteObject(HGDIOBJ(self.bb_bmp.0));
                }
                self.bb_bmp = CreateCompatibleBitmap(hdc, self.cw, self.ch);
                self.bb_old = SelectObject(self.bb_dc, HGDIOBJ(self.bb_bmp.0));
                self.bb_w = self.cw;
                self.bb_h = self.ch;
            }
        }
    }

    fn draw(&mut self, p: &mut Painter, dirty: Rect) {
        let g = self.geom();
        let full = dirty.x <= 0
            && dirty.y <= 0
            && dirty.right() >= self.cw
            && dirty.bottom() >= self.ch;
        p.fill(
            if full { Rect::new(0, 0, self.cw, self.ch) } else { dirty },
            BG,
        );

        if self.repo.is_none() {
            self.draw_header(p, &g);
            self.draw_footer(p, &g);
            self.draw_empty(p, &g);
            self.draw_menu(p);
            return;
        }

        // При частичной перерисовке (анимация прокрутки) трогаем только ту
        // панель, которая действительно сдвинулась, — это заметно дешевле,
        // особенно когда открыт большой diff.
        if overlaps(dirty, g.center) {
            self.draw_center(p, &g);
        }
        if overlaps(dirty, g.diff) {
            self.draw_diff(p, &g);
        }
        if overlaps(dirty, g.header) {
            self.draw_header(p, &g);
        }
        if overlaps(dirty, g.footer) {
            self.draw_footer(p, &g);
        }
        if overlaps(dirty, g.split_diff) {
            self.draw_splitters(p, &g);
        }
        if full {
            self.draw_tooltip(p);
            self.draw_menu(p);
        }
    }

    fn draw_header(&self, p: &mut Painter, g: &Geom) {
        p.fill(g.header, PANEL_TOP);
        p.fill(Rect::new(0, g.header.bottom() - 1, g.header.w, 1), LINE_SOFT);

        // Логотип-граф
        let m = self.s(9.0);
        let box_r = Rect::new(m, m + self.s(2.0), self.s(28.0), self.s(28.0));
        p.round(box_r, self.s(7.0) as f32, ACCENT_SOFT);
        let cx = box_r.x as f32;
        let cy = box_r.y as f32;
        let c1 = (cx + self.s(9.0) as f32, cy + self.s(9.0) as f32);
        let c2 = (cx + self.s(9.0) as f32, cy + self.s(20.0) as f32);
        let c3 = (cx + self.s(19.0) as f32, cy + self.s(14.0) as f32);
        p.line(c1.0, c1.1, c2.0, c2.1, 1.8, ACCENT);
        p.line(c1.0, c1.1, c3.0, c3.1, 1.8, ACCENT);
        p.circle(c1.0, c1.1, 2.6, ACCENT);
        p.circle(c2.0, c2.1, 2.6, ACCENT);
        p.circle(c3.0, c3.1, 2.6, ACCENT);

        let text_x = box_r.right() + self.s(10.0);
        let max_w = g.btn_refresh.x - text_x - self.s(12.0);
        if let Some(repo) = &self.repo {
            p.text(
                &repo.name,
                Rect::new(text_x, self.s(6.0), max_w, self.s(20.0)),
                TEXT,
                self.fonts.title,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            p.text(
                &repo.root,
                Rect::new(text_x, self.s(25.0), max_w, self.s(15.0)),
                TEXT_FAINT,
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        } else {
            p.text(
                "EasyGit",
                Rect::new(text_x, self.s(6.0), max_w, self.s(20.0)),
                TEXT,
                self.fonts.title,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            p.text(
                "просмотр истории git",
                Rect::new(text_x, self.s(25.0), max_w, self.s(15.0)),
                TEXT_FAINT,
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }

        self.draw_button(p, g.btn_open, "Открыть папку", self.hover == Hover::BtnOpen);
        if self.repo.is_some() {
            self.draw_button(p, g.btn_refresh, "Обновить", self.hover == Hover::BtnRefresh);
        }
        self.draw_settings_button(p, g);
        self.draw_caption_buttons(p, g);
    }

    fn draw_settings_button(&self, p: &mut Painter, g: &Geom) {
        let hot = self.hover == Hover::BtnSettings
            || self.menu.as_ref().is_some_and(|m| m.settings);
        let bg = if hot { BTN_HOVER } else { PANEL_TOP };
        if hot {
            p.fill(
                Rect::new(g.btn_settings.x, g.btn_settings.y, g.btn_settings.w, g.btn_settings.h - 1),
                bg,
            );
        }
        let color = if hot { TEXT } else { TEXT_DIM };
        let cx = g.btn_settings.x + g.btn_settings.w / 2;
        let cy = g.btn_settings.y + g.btn_settings.h / 2;
        draw_gear(p, cx, cy, self.s(7.0), color, bg);
    }

    fn draw_caption_buttons(&self, p: &mut Painter, g: &Geom) {
        let min_hot = self.hover == Hover::BtnMin;
        let max_hot = self.hover == Hover::BtnMax;
        let close_hot = self.hover == Hover::BtnClose;

        let hover_bg = |r: Rect| Rect::new(r.x, r.y, r.w, (r.h - 1).max(0));
        if min_hot {
            p.fill(hover_bg(g.btn_min), BTN_HOVER);
        }
        if max_hot {
            p.fill(hover_bg(g.btn_max), BTN_HOVER);
        }
        if close_hot {
            p.fill(hover_bg(g.btn_close), CLOSE_HOVER);
        }

        let icon = |hot: bool| if hot { TEXT } else { TEXT_DIM };
        let w = self.s(1.0) as f32;
        let outline = |p: &mut Painter, r: Rect, c: u32| {
            p.line(r.x as f32, r.y as f32, r.right() as f32, r.y as f32, w, c);
            p.line(r.right() as f32, r.y as f32, r.right() as f32, r.bottom() as f32, w, c);
            p.line(r.right() as f32, r.bottom() as f32, r.x as f32, r.bottom() as f32, w, c);
            p.line(r.x as f32, r.bottom() as f32, r.x as f32, r.y as f32, w, c);
        };
        let cy = g.btn_min.y + g.btn_min.h / 2;

        let cx = g.btn_min.x + g.btn_min.w / 2;
        p.line(
            (cx - self.s(5.0)) as f32,
            cy as f32,
            (cx + self.s(5.0)) as f32,
            cy as f32,
            w,
            icon(min_hot),
        );

        let cx = g.btn_max.x + g.btn_max.w / 2;
        let c = icon(max_hot);
        if unsafe { IsZoomed(self.hwnd) } != 0 {
            let back = Rect::new(
                cx - self.s(2.0),
                cy - self.s(5.0),
                self.s(7.0),
                self.s(7.0),
            );
            p.line(back.x as f32, back.y as f32, back.right() as f32, back.y as f32, w, c);
            p.line(
                back.right() as f32,
                back.y as f32,
                back.right() as f32,
                back.bottom() as f32,
                w,
                c,
            );
            outline(
                p,
                Rect::new(cx - self.s(5.0), cy - self.s(2.0), self.s(7.0), self.s(7.0)),
                c,
            );
        } else {
            outline(
                p,
                Rect::new(cx - self.s(5.0), cy - self.s(5.0), self.s(10.0), self.s(10.0)),
                c,
            );
        }

        let cx = g.btn_close.x + g.btn_close.w / 2;
        let d = self.s(4.0);
        p.line(
            (cx - d) as f32,
            (cy - d) as f32,
            (cx + d) as f32,
            (cy + d) as f32,
            w,
            icon(close_hot),
        );
        p.line(
            (cx + d) as f32,
            (cy - d) as f32,
            (cx - d) as f32,
            (cy + d) as f32,
            w,
            icon(close_hot),
        );
    }

    fn draw_button(&self, p: &mut Painter, r: Rect, label: &str, hot: bool) {
        let bg = if hot { BTN_HOVER } else { BTN };
        p.round(r, self.s(6.0) as f32, bg);
        if hot {
            p.round_stroke(r, self.s(6.0) as f32, 1.0, mix(ACCENT, BG, 0.35));
        }
        p.text(
            label,
            r,
            if hot { TEXT } else { TEXT_DIM },
            self.fonts.ui,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }

    fn draw_splitters(&self, p: &mut Painter, g: &Geom) {
        if g.diff.h > 0 {
            let hot_d = self.hover == Hover::SplitDiff || matches!(self.drag, Some(Drag::SplitDiff));
            p.fill(
                Rect::new(g.diff.x, g.diff.y, 1, g.diff.h),
                if hot_d { ACCENT } else { LINE },
            );
        }
    }

    /// Всплывающая подсказка с телом коммита — поверх всего, рядом с курсором.
    fn draw_tooltip(&self, p: &mut Painter) {
        let Some(text) = &self.tooltip else { return };
        let margin = self.s(10.0);
        let max_w = self.s(430.0).min((self.cw - margin * 2).max(0));
        if max_w <= self.s(90.0) {
            return;
        }
        let pad = self.s(10.0);
        let flags = DT_WORDBREAK | DT_NOPREFIX;
        let text_w = (max_w - pad * 2).max(0);
        let mut th = p.text_height(text, self.fonts.ui, text_w, flags);
        let max_h = self.s(340.0);
        if th > max_h {
            th = max_h;
        }
        let rect = Rect::new(0, 0, max_w, th + pad * 2);
        let (mx, my) = self.tooltip_pt;
        let mut x = mx + self.s(16.0);
        if x + rect.w > self.cw - margin {
            x = mx - rect.w - self.s(8.0);
        }
        x = x.clamp(margin, (self.cw - rect.w - margin).max(margin));
        let mut y = my + self.s(20.0);
        if y + rect.h > self.ch - margin {
            y = my - rect.h - self.s(8.0);
        }
        y = y.clamp(margin, (self.ch - rect.h - margin).max(margin));

        let r = Rect::new(x, y, rect.w, rect.h);
        p.round(r, self.s(6.0) as f32, PANEL_TOP);
        p.round_stroke(r, self.s(6.0) as f32, 1.0, LINE);
        p.text(text, r.inset(pad), TEXT_DIM, self.fonts.ui, flags);
    }

    fn draw_footer(&self, p: &mut Painter, g: &Geom) {
        p.fill(g.footer, PANEL_TOP);
        p.fill(Rect::new(0, g.footer.y, g.footer.w, 1), LINE_SOFT);
        let y = g.footer.y;
        let h = g.footer.h;

        let left = if let Some(repo) = &self.repo {
            let mut parts = vec![repo.branch.clone()];
            parts.push(util::plural(self.commits.len() as i64, "коммит", "коммита", "коммитов"));
            let branches = self.refs.iter().filter(|r| r.kind == RefKind::Head).count();
            parts.push(util::plural(branches as i64, "ветка", "ветки", "веток"));
            parts.join("  ·  ")
        } else {
            self.status.clone()
        };
        p.text(
            &left,
            Rect::new(self.s(14.0), y, g.footer.w / 2, h),
            TEXT_FAINT,
            self.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        let right = if self.loading_log {
            "загрузка…".to_string()
        } else if self.repo.is_none() {
            "перетащите папку в окно".to_string()
        } else if self.diff_path.is_some() {
            "Esc — очистить diff  ·  F5 — обновить".to_string()
        } else {
            match self.opened_at {
                Some(t) => format!("обновлено в {}  ·  F5 — обновить", util::clock(t)),
                None => "F5 — обновить  ·  ↑↓ — навигация".to_string(),
            }
        };
        p.text(
            &right,
            Rect::new(g.footer.w / 2, y, g.footer.w / 2 - self.s(14.0), h),
            TEXT_FAINT,
            self.fonts.small,
            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
    }

    fn draw_empty(&self, p: &mut Painter, g: &Geom) {
        let cx = self.cw / 2;
        let cy = self.ch / 2 - self.s(70.0);

        // иконка
        let r = self.s(30.0) as f32;
        p.circle(cx as f32, cy as f32, r, ACCENT_SOFT);
        p.circle(cx as f32 - r * 0.35, cy as f32 - r * 0.3, r * 0.16, ACCENT);
        p.circle(cx as f32 - r * 0.35, cy as f32 + r * 0.3, r * 0.16, ACCENT);
        p.circle(cx as f32 + r * 0.38, cy as f32, r * 0.16, ACCENT);
        p.line(cx as f32 - r * 0.35, cy as f32 - r * 0.3, cx as f32 - r * 0.35, cy as f32 + r * 0.3, 2.0, ACCENT);
        p.line(cx as f32 - r * 0.35, cy as f32, cx as f32 + r * 0.38, cy as f32, 2.0, ACCENT);

        p.text(
            "Нет открытого репозитория",
            Rect::new(0, cy + self.s(44.0), self.cw, self.s(30.0)),
            TEXT,
            self.fonts.h1,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        let sub = if let Some(e) = &self.error {
            format!("Не удалось открыть: {e}")
        } else {
            "Откройте папку с git-репозиторием или перетащите её в окно".to_string()
        };
        p.text(
            &sub,
            Rect::new(self.s(40.0), cy + self.s(78.0), self.cw - self.s(80.0), self.s(22.0)),
            TEXT_FAINT,
            self.fonts.ui,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        let hot = self.hover == Hover::EmptyOpen;
        p.round(g.empty_open, self.s(7.0) as f32, if hot { BTN_HOVER } else { BTN });
        if hot {
            p.round_stroke(g.empty_open, self.s(7.0) as f32, 1.0, mix(ACCENT, BG, 0.35));
        }
        p.text(
            "Открыть папку…",
            g.empty_open,
            TEXT,
            self.fonts.ui,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        if self.loading_log {
            p.text(
                "загрузка…",
                Rect::new(0, g.empty_open.bottom() + self.s(16.0), self.cw, self.s(20.0)),
                TEXT_FAINT,
                self.fonts.small,
                DT_CENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }

    fn draw_center(&mut self, p: &mut Painter, g: &Geom) {
        p.fill(g.center, PANEL_2);

        let list = g.list;
        let row_h = self.row_h();
        let pad = self.s(PAD);

        let lane_w = (self.s(LANE_W) as f32).min(
            ((self.s(170.0) - self.s(12.0)) as f32 / self.lanes.max(1) as f32).max(self.s(10.0) as f32),
        );
        let graph_w = (lane_w * self.lanes.max(1) as f32).round() as i32 + self.s(10.0);
        let gutter_w = pad + graph_w;

        // ID, время и автор больше не занимают колонки в списке: они видны в
        // подсказке, а сообщению достаётся вся оставшаяся ширина.
        let content_right = list.right() - pad - self.s(14.0);
        let subj_x = list.x + gutter_w + self.s(10.0);
        let subj_w = (content_right - subj_x).max(0);

        // --- заголовок таблицы ---
        p.text(
            "ИСТОРИЯ",
            Rect::new(list.x + pad, g.center_head.y, self.s(64.0), g.center_head.h),
            TEXT_FAINT,
            self.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        if !self.commits.is_empty() {
            let label = util::plural(self.commits.len() as i64, "коммит", "коммита", "коммитов");
            p.text(
                &label,
                Rect::new(
                    list.x + self.s(78.0),
                    g.center_head.y,
                    (content_right - list.x - self.s(90.0)).max(0),
                    g.center_head.h,
                ),
                TEXT_FAINT,
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }
        p.fill(
            Rect::new(g.center.x, g.center_head.bottom() - 1, g.center_head.w, 1),
            LINE_SOFT,
        );

        // «рельса» графа — чуть темнее фона, чтобы граф читался отдельно от текста
        p.fill(Rect::new(list.x, list.y, gutter_w, list.h), mix(PANEL_2, BG, 0.55));
        p.fill(Rect::new(list.x + gutter_w - 1, list.y, 1, list.h), LINE_SOFT);

        if self.commits.is_empty() {
            let msg = if self.loading_log { "Загрузка истории…" } else { "Коммитов нет" };
            p.text(
                msg,
                Rect::new(list.x, list.y, list.w, list.h),
                TEXT_FAINT,
                self.fonts.ui,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            self.expanded_h = 0.0;
            return;
        }

        self.file_rects.clear();

        let saved = p.clip(list);
        // Раскрытый блок выбранного коммита занимает место в виртуальном списке:
        // строки ниже него сдвигаются, поэтому позиции считаем с поправкой.
        let mut extra = (self.expanded_h - row_h).max(0.0);
        let sel_top = self.sel as f32 * row_h;
        let sel_end = sel_top + self.expanded_h.max(row_h);
        let first = if self.scroll < sel_end {
            ((self.scroll / row_h).floor() as usize).min(self.sel)
        } else {
            self.sel + 1 + ((self.scroll - sel_end) / row_h).floor().max(0.0) as usize
        };
        let visible = (list.h as f32 / row_h).ceil() as usize + 4;
        let last = (first + visible).min(self.commits.len());

        for i in first..last {
            let c = &self.commits[i];
            let yf = list.y as f32 + i as f32 * row_h + if i > self.sel { extra } else { 0.0 }
                - self.scroll;
            let y = yf.round() as i32;
            let rr = Rect::new(list.x, y, list.w, row_h as i32);
            let selected = i == self.sel;
            // Раскрытый блок выбранного коммита виден, даже когда сама строка
            // уехала за верх списка, поэтому выбранную строку не отбрасываем.
            if !selected && (rr.bottom() < list.y || rr.y > list.bottom()) {
                continue;
            }

            let hovered = self.hover == Hover::Row(i);
            let merge = c.parents.len() > 1;
            let lane = lane_color(c.lane);

            let row_bg = if selected {
                SEL
            } else if hovered {
                HOVER
            } else if merge {
                mix(PANEL_2, lane, 0.05)
            } else {
                mix(PANEL_2, BG, 0.55)
            };

            if selected {
                p.round(rr.inset(self.s(2.0)), self.s(6.0) as f32, SEL);
                p.round(
                    Rect::new(
                        list.x + self.s(4.0),
                        y + self.s(6.0),
                        self.s(3.0),
                        (row_h as i32 - self.s(12.0)).max(0),
                    ),
                    self.s(1.5) as f32,
                    lane,
                );
            } else if hovered {
                p.round(rr.inset(self.s(2.0)), self.s(6.0) as f32, HOVER);
            } else if merge {
                p.round(rr.inset(self.s(2.0)), self.s(6.0) as f32, row_bg);
            }

            // --- граф ---
            let cx = |lane: usize| list.x as f32 + pad as f32 + lane_w * 0.5 + lane_w * lane as f32;
            let y0 = y as f32;
            let ym = y as f32 + row_h * 0.5;
            let y1 = y as f32 + row_h;

            for &l in &c.pass {
                let col = lane_color(l);
                p.line(cx(l), y0, cx(l), y1, 2.0, col);
            }
            for &l in &c.above {
                let col = lane_color(l);
                if l == c.lane {
                    p.line(cx(l), y0, cx(l), ym, 2.0, col);
                } else {
                    let k = (ym - y0) * 0.55;
                    p.bezier([cx(l), y0, cx(l), y0 + k, cx(c.lane), ym - k, cx(c.lane), ym], 2.0, col);
                }
            }
            for &l in &c.below {
                let col = lane_color(l);
                if l == c.lane {
                    p.line(cx(l), ym, cx(l), y1, 2.0, col);
                } else {
                    let k = (y1 - ym) * 0.55;
                    p.bezier([cx(c.lane), ym, cx(c.lane), ym + k, cx(l), y1 - k, cx(l), y1], 2.0, col);
                }
            }

            // --- узел ---
            let col = lane_color(c.lane);
            let nx = cx(c.lane);
            if c.is_head {
                p.circle(nx, ym, self.s(6.8) as f32, mix(TEXT, row_bg, 0.30));
                p.circle(nx, ym, self.s(5.5) as f32, row_bg);
            }
            if merge {
                p.circle(nx, ym, self.s(5.2) as f32, row_bg);
                p.circle(nx, ym, self.s(4.1) as f32, col);
                p.circle(nx, ym, self.s(2.3) as f32, row_bg);
            } else {
                p.circle(nx, ym, self.s(4.7) as f32, row_bg);
                p.circle(nx, ym, self.s(3.4) as f32, col);
            }

            // --- сообщение, затем метки и пометка слияния ---
            let sw = (p.text_width(&c.subject, self.fonts.ui) + self.s(2.0)).min(subj_w);
            p.text(
                &c.subject,
                Rect::new(subj_x, y, sw, rr.h),
                TEXT,
                self.fonts.ui,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            let subject_end = subj_x + sw;
            let mut suffix_x = subject_end + self.s(8.0);
            let chips_right = content_right;
            let chip_h = self.s(16.0);
            let mut chips_end = subject_end;
            let mut hidden = 0;
            let mut shown = 0;
            for chip in &c.chips {
                let tw = p.text_width(&chip.text, self.fonts.small).min(self.s(130.0));
                let cw = tw + self.s(21.0);
                if suffix_x + cw > chips_right || shown >= 2 {
                    hidden += 1;
                    continue;
                }
                let (bg, fg) = match chip.kind {
                    ChipKind::Local | ChipKind::Remote => (tint(lane, PANEL_2, 0.18), lane),
                    ChipKind::Tag => (tint(YELLOW, PANEL_2, 0.16), YELLOW),
                };
                let cr = Rect::new(suffix_x, y + (rr.h - chip_h) / 2, cw, chip_h);
                p.round(cr, self.s(4.0) as f32, bg);
                p.circle(
                    (cr.x + self.s(7.0)) as f32,
                    (cr.y + cr.h / 2) as f32,
                    self.s(2.2) as f32,
                    fg,
                );
                p.text(
                    &chip.text,
                    Rect::new(
                        cr.x + self.s(12.0),
                        cr.y,
                        (cr.w - self.s(16.0)).max(0),
                        cr.h,
                    ),
                    fg,
                    self.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                chips_end = suffix_x + cw;
                suffix_x = chips_end + self.s(4.0);
                shown += 1;
            }
            if hidden > 0 {
                let label = format!("+{hidden}");
                let w2 = p.text_width(&label, self.fonts.small) + self.s(12.0);
                if suffix_x + w2 <= chips_right {
                    let cr = Rect::new(suffix_x, y + (rr.h - chip_h) / 2, w2, chip_h);
                    p.round(cr, self.s(4.0) as f32, mix(TEXT_FAINT, PANEL_2, 0.22));
                    p.text(
                        &label,
                        cr,
                        TEXT_FAINT,
                        self.fonts.small,
                        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    chips_end = suffix_x + w2;
                }
            }

            if merge {
                let label = "слияние веток";
                let label_w = p.text_width(label, self.fonts.small);
                let after = if chips_end > subject_end + self.s(4.0) {
                    chips_end
                } else {
                    subject_end
                };
                let lx = after + self.s(10.0);
                if sw > 0 && lx + label_w <= content_right {
                    p.text(
                        label,
                        Rect::new(lx, y, label_w + self.s(2.0), rr.h),
                        TEXT_DIM,
                        self.fonts.small,
                        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                }
            }

            // --- короткий ID и время теперь в подсказке, а не в строке ---

            if selected {
                // Дорожки, которые идут ниже выбранного коммита, продлеваем
                // через раскрытый блок: иначе линия графа рвётся на нём.
                let cont: Vec<usize> =
                    c.below.iter().chain(c.pass.iter()).copied().collect();
                // Раскрываем выбранный коммит: тело сообщения и список файлов.
                let h = self.draw_expanded(p, list, y + rr.h, gutter_w);
                self.expanded_h = row_h + h;
                extra = h;
                let gap0 = y as f32 + row_h;
                let gap1 = gap0 + h;
                if gap1 > gap0 {
                    for l in cont {
                        p.line(cx(l), gap0, cx(l), gap1, 2.0, lane_color(l));
                    }
                }
            }
        }

        p.unclip(saved);

        // скроллбар (учитывает раскрытый блок)
        let content = self.commits.len() as f32 * row_h + extra;
        let maxs = (content - list.h as f32).max(0.0);
        if self.scroll > maxs {
            self.scroll = maxs;
        }
        if self.scroll_target > maxs {
            self.scroll_target = maxs;
        }
        if let Some((track, thumb)) = self.scrollbar(list, content, self.scroll) {
            p.round(track, self.s(3.0) as f32, mix(SCROLL_THUMB, PANEL_2, 0.5));
            let hot = self.hover == Hover::ThumbMain;
            p.round(thumb, self.s(3.0) as f32, if hot { SCROLL_THUMB_HOVER } else { SCROLL_THUMB });
        }
    }

    /// Раскрытый блок выбранного коммита под его строкой: файлы со статусом,
    /// именем и приглушённым путём справа. Тело сообщения показывается отдельно —
    /// всплывающей подсказкой при длительном наведении. Возвращает высоту блока
    /// без самой строки (её высота — `row_h`).
    fn draw_expanded(&mut self, p: &mut Painter, list: Rect, top: i32, gutter_w: i32) -> f32 {
        if self.commits.get(self.sel).is_none() {
            return 0.0;
        }
        let pad = self.s(PAD);
        let x = list.x + gutter_w + self.s(10.0);
        let right = list.right() - pad - self.s(14.0);
        let w = (right - x).max(0);
        if w <= 0 {
            return 0.0;
        }

        let detail = self.detail.clone();
        let nfiles = detail.as_ref().map(|d| d.files.len()).unwrap_or(0);

        let file_row_h = self.s(22.0);
        let line_h = self.s(18.0);

        let files_h = if detail.is_none() {
            line_h
        } else if nfiles == 0 {
            line_h
        } else {
            nfiles as i32 * file_row_h
        };
        let total_h = self.s(6.0) + files_h + self.s(8.0);

        // фон раскрытого блока
        p.fill(
            Rect::new(list.x + self.s(2.0), top, (list.w - self.s(4.0)).max(0), total_h),
            mix(PANEL_2, SEL, 0.55),
        );

        let mut y = top + self.s(6.0);

        match &detail {
            None => {
                let msg = if self.loading_detail { "загрузка деталей…" } else { "нет данных" };
                p.text(
                    msg,
                    Rect::new(x, y, w, line_h),
                    TEXT_FAINT,
                    self.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
            }
            Some(d) => {
                if d.files.is_empty() {
                    p.text(
                        "Пустой коммит",
                        Rect::new(x, y, w, line_h),
                        TEXT_FAINT,
                        self.fonts.small,
                        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                }

                let files = d.files.clone();
                for (fi, f) in files.iter().enumerate() {
                    let rr = Rect::new(x, y, w, file_row_h);
                    self.file_rects.push(rr);
                    let selected = self.diff_path.as_deref() == Some(f.path.as_str());
                    let focused = self.file_sel == Some(fi);
                    if selected {
                        p.round(rr, self.s(4.0) as f32, tint(ACCENT, PANEL, if focused { 0.26 } else { 0.16 }));
                    } else if focused {
                        p.round(rr, self.s(4.0) as f32, tint(ACCENT, PANEL, 0.20));
                    } else if self.hover == Hover::FileRow(fi) {
                        p.round(rr, self.s(4.0) as f32, HOVER);
                    }
                    // Акцентная полоска отличает клавиатурный фокус от просто
                    // открытого файла (у него подсвечен весь фон).
                    if focused {
                        p.round(
                            Rect::new(
                                x,
                                y + self.s(3.0),
                                self.s(2.0),
                                (file_row_h - self.s(6.0)).max(1),
                            ),
                            self.s(1.0) as f32,
                            ACCENT,
                        );
                    }

                    // буква статуса, как в VS Code Source Control
                    let (sc, letter) = status_style(f.status);
                    let bw = self.s(16.0);
                    let badge = Rect::new(x + self.s(2.0), y + (file_row_h - bw) / 2, bw, bw);
                    p.round(badge, self.s(3.0) as f32, tint(sc, PANEL, 0.18));
                    p.text(
                        &letter.to_string(),
                        badge,
                        sc,
                        self.fonts.mono_small,
                        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );

                    let name = file_name(&f.path);
                    let nx = badge.right() + self.s(8.0);
                    let name_w = (p.text_width(&name, self.fonts.ui) + self.s(2.0))
                        .min((w * 3 / 5).max(0));
                    p.text(
                        &name,
                        Rect::new(nx, y, name_w, file_row_h),
                        if selected || focused { TEXT } else { TEXT_DIM },
                        self.fonts.ui,
                        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );

                    let dir = dir_path(&f.path);
                    if !dir.is_empty() {
                        let px = nx + name_w + self.s(8.0);
                        p.text(
                            dir,
                            Rect::new(px, y, (right - px).max(0), file_row_h),
                            TEXT_FAINT,
                            self.fonts.small,
                            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_PATH_ELLIPSIS | DT_NOPREFIX,
                        );
                    }
                    y += file_row_h;
                }
            }
        }

        total_h as f32
    }

    /// Разложить diff на визуальные строки с учётом подсветки синтаксиса.
    /// Высоты и позиции фрагментов считаются один раз на (diff, ширина, DPI) и
    /// используются и для отрисовки, и для прокрутки/миникарты.
    fn ensure_diff_layout(&mut self, p: &mut Painter, text_w: i32) {
        let n = self.diff.as_ref().map(|d| d.lines.len()).unwrap_or(0);
        if self.diff_layout_gen == self.diff_gen
            && self.diff_layout_dpi == self.dpi
            && self.diff_layout_wrap == self.wrap
            && self.diff_layout_syn == self.syntax
            && self.diff_heights_w == text_w
            && self.diff_heights.len() == n
            && self.diff_line_runs.len() == n
        {
            return;
        }
        self.diff_heights.clear();
        self.diff_offsets.clear();
        self.clear_minimap_cache();
        self.diff_content_w = 0;
        self.diff_heights_w = text_w;
        self.diff_runs.clear();
        self.diff_line_runs.clear();
        self.diff_layout_gen = self.diff_gen;
        self.diff_layout_dpi = self.dpi;
        self.diff_layout_wrap = self.wrap;
        self.diff_layout_syn = self.syntax;
        if text_w <= 0 {
            return;
        }
        let lang = if self.syntax {
            self.diff_path
                .as_deref()
                .map(highlight::lang_for)
                .unwrap_or(Lang::None)
        } else {
            Lang::None
        };
        // Consolas моноширинный: одной мерки хватает, дальше всё считается в
        // «клетках» без вызовов GDI на каждое слово.
        let cw = (p.measure("0000000000", self.fonts.mono_small) / 10).max(1);
        self.diff_cw = cw;
        let line_h = self.s(16.0).max(1);

        let mut old_state = highlight::State::Normal;
        let mut new_state = highlight::State::Normal;
        let mut runs: Vec<DiffRun> = Vec::new();
        let mut heights = Vec::with_capacity(n);
        let mut line_runs = Vec::with_capacity(n);

        if let Some(d) = &self.diff {
            for line in &d.lines {
                let first = runs.len() as u32;
                // В режиме без переноса строка раскладывается «бесконечно
                // широкой», но высота у неё всё равно одна.
                let layout_w = if self.wrap { text_w } else { i32::MAX };
                let wraps = match line.kind {
                    DiffKind::Add | DiffKind::Del | DiffKind::Ctx
                        if lang != Lang::None =>
                    {
                        let spans = match line.kind {
                            DiffKind::Del => highlight::lex(lang, &line.text, &mut old_state),
                            DiffKind::Add => highlight::lex(lang, &line.text, &mut new_state),
                            _ => {
                                // Контекст одинаков в обеих версиях.
                                let mut st = new_state;
                                let spans = highlight::lex(lang, &line.text, &mut st);
                                old_state = st;
                                new_state = st;
                                spans
                            }
                        };
                        wrap_diff_line(&line.text, &spans, layout_w, line_h, cw, &mut runs)
                    }
                    _ => wrap_diff_line(&line.text, &[], layout_w, line_h, cw, &mut runs),
                };
                heights.push(if self.wrap { wraps * line_h } else { line_h });
                line_runs.push((first, runs.len() as u32 - first));
                // Самая длинная строка задаёт предел горизонтальной прокрутки.
                let mut line_w = 0;
                for run in &runs[first as usize..] {
                    let a = (run.start as usize).min(line.text.len());
                    let b = (run.end as usize).min(line.text.len());
                    let w = run.x + cells_width(&line.text[a..b], cw);
                    line_w = line_w.max(w);
                }
                self.diff_content_w = self.diff_content_w.max(line_w);
            }
        }

        self.diff_heights = heights;
        let mut total = 0i32;
        let mut offsets = Vec::with_capacity(self.diff_heights.len() + 1);
        offsets.push(0);
        for &h in &self.diff_heights {
            total = total.saturating_add(h);
            offsets.push(total);
        }
        self.diff_offsets = offsets;
        self.diff_line_runs = line_runs;
        self.diff_runs = runs;
    }

    /// Панель поиска: индикатор активности, поле запроса, счётчик и стрелки
    /// перехода между совпадениями. Фигуры рисуются до текста.
    fn draw_diff_find(&mut self, p: &mut Painter, g: &Geom) {
        let f = g.diff_find;
        if f.h <= 0 {
            return;
        }
        p.fill(f, PANEL);
        p.fill(Rect::new(f.x, f.bottom() - 1, f.w, 1), LINE);
        // Активный поиск: акцентная полоса слева и лупа в тон.
        p.fill(Rect::new(f.x, f.y, self.s(2.0).max(1), f.h), ACCENT);

        let pad = self.s(PAD);
        let icon_cx = f.x + pad + self.s(5.0);
        let icon_cy = f.y + f.h / 2;
        p.round_stroke(
            Rect::new(icon_cx - self.s(4.0), icon_cy - self.s(4.0), self.s(8.0), self.s(8.0)),
            self.s(4.0) as f32,
            1.3,
            ACCENT,
        );
        p.line(
            (icon_cx + self.s(3.0)) as f32,
            (icon_cy + self.s(3.0)) as f32,
            (icon_cx + self.s(6.0)) as f32,
            (icon_cy + self.s(6.0)) as f32,
            1.3,
            ACCENT,
        );

        let total = self.find_matches.len();
        let cur = if total > 0 { self.find_cur.min(total - 1) + 1 } else { 0 };
        let counter_right = g.find_prev.x - self.s(8.0);
        let cur_s = cur.to_string();
        let total_s = format!("/{total}");
        let counter_left = if total == 0 {
            counter_right - p.text_width("0/0", self.fonts.small)
        } else {
            counter_right
                - p.text_width(&cur_s, self.fonts.small)
                - p.text_width(&total_s, self.fonts.small)
        };

        let field_x = f.x + pad + self.s(14.0);
        let field = Rect::new(
            field_x,
            f.y + self.s(4.0),
            (counter_left - self.s(10.0) - field_x).max(0),
            (f.h - self.s(8.0)).max(0),
        );
        p.round(field, self.s(3.0) as f32, PANEL_2);
        let field_line = if self.find_query.is_empty() { LINE_SOFT } else { ACCENT };
        p.round_stroke(field, self.s(3.0) as f32, 1.0, field_line);

        let u = self.s(1.0).max(1);
        let prev_hot = total > 0 && self.hover == Hover::FindPrev;
        let next_hot = total > 0 && self.hover == Hover::FindNext;
        if prev_hot {
            p.round(g.find_prev, self.s(4.0) as f32, BTN_HOVER);
        }
        if next_hot {
            p.round(g.find_next, self.s(4.0) as f32, BTN_HOVER);
        }
        let nav_color = |hot: bool| {
            if total == 0 {
                TEXT_FAINT
            } else if hot {
                TEXT
            } else {
                TEXT_DIM
            }
        };
        draw_chevron(p, g.find_prev, true, nav_color(prev_hot), u);
        draw_chevron(p, g.find_next, false, nav_color(next_hot), u);

        let close_hot = self.hover == Hover::BtnFindClose;
        if close_hot {
            p.round(g.diff_find_close, self.s(4.0) as f32, BTN_HOVER);
        }
        let cc = if close_hot { TEXT } else { TEXT_DIM };
        let cx = g.diff_find_close.x + g.diff_find_close.w / 2;
        let cy = g.diff_find_close.y + g.diff_find_close.h / 2;
        let d = self.s(4.0);
        p.line(
            (cx - d) as f32,
            (cy - d) as f32,
            (cx + d) as f32,
            (cy + d) as f32,
            1.2,
            cc,
        );
        p.line(
            (cx + d) as f32,
            (cy - d) as f32,
            (cx - d) as f32,
            (cy + d) as f32,
            1.2,
            cc,
        );

        // Счётчик: текущее совпадение акцентом, всего — приглушённо.
        if total == 0 {
            p.text(
                "0/0",
                Rect::new(counter_left, f.y, counter_right - counter_left + 2, f.h),
                TEXT_FAINT,
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        } else {
            let cw1 = p.text_width(&cur_s, self.fonts.small);
            p.text(
                &cur_s,
                Rect::new(counter_left, f.y, cw1 + 2, f.h),
                ACCENT,
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            p.text(
                &total_s,
                Rect::new(counter_left + cw1, f.y, counter_right - counter_left - cw1 + 2, f.h),
                TEXT_FAINT,
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }

        if field.w <= 0 || field.h <= 0 {
            self.find_inner = Rect::new(0, 0, 0, 0);
            return;
        }
        // Поле выше текста на пару пикселей: иначе нижние части букв
        // обрезаются клипом внутренней области.
        let inner = Rect::new(
            field.x + self.s(6.0),
            field.y + self.s(1.0),
            (field.w - self.s(12.0)).max(0),
            (field.h - self.s(2.0)).max(0),
        );
        let placeholder = "Поиск по файлу";
        let cw = self.diff_cw.max(1);
        let caret_w = self.s(2.0).max(1);
        let len = self.find_query.len();
        let caret = self.find_caret_pos.min(len);
        let sel = self.find_sel_range();
        let caret_px = cells_width(&self.find_query[..caret], cw);
        let total_w = cells_width(&self.find_query, cw);
        // Горизонтальный сдвиг: каретка всегда в видимой части поля.
        let max_scroll = (total_w + caret_w - inner.w).max(0);
        let mut scroll = self.find_scroll.clamp(0, max_scroll);
        if caret_px + caret_w > scroll + inner.w {
            scroll = caret_px + caret_w - inner.w;
        }
        if caret_px < scroll {
            scroll = caret_px;
        }
        scroll = scroll.clamp(0, max_scroll);
        self.find_inner = inner;
        self.find_scroll = scroll;
        let text_x = inner.x - scroll;

        let saved = p.clip(inner);
        if self.find_query.is_empty() {
            // Пустое поле: каретка стоит в начале строки, текст-подсказка — после неё.
            p.text(
                placeholder,
                Rect::new(
                    inner.x + caret_w,
                    inner.y,
                    (inner.w - caret_w).max(0),
                    inner.h,
                ),
                TEXT_FAINT,
                self.fonts.mono_small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        } else {
            // Выделенный фрагмент запроса — акцентным фоном.
            if let Some((a, b)) = sel {
                let x0 = (text_x + cells_width(&self.find_query[..a], cw)).max(inner.x);
                let x1 = (text_x + cells_width(&self.find_query[..b], cw)).min(inner.right());
                if x1 > x0 {
                    p.fill(
                        Rect::new(x0, inner.y, x1 - x0, inner.h),
                        tint(ACCENT, PANEL_2, 0.5),
                    );
                }
            }
            p.text(
                &self.find_query,
                Rect::new(text_x, inner.y, (total_w + 2).max(0), inner.h),
                TEXT,
                self.fonts.mono_small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }
        p.unclip(saved);
        if self.find_caret {
            let caret_x = (text_x + caret_px)
                .min(inner.right() - caret_w)
                .max(inner.x);
            p.fill(
                Rect::new(
                    caret_x,
                    inner.y + self.s(2.0),
                    caret_w,
                    (inner.h - self.s(4.0)).max(1),
                ),
                ACCENT,
            );
        }
    }

    fn draw_diff(&mut self, p: &mut Painter, g: &Geom) {
        if g.diff.h <= 0 {
            return;
        }
        let pane = g.diff;
        p.fill(pane, PANEL_2);
        p.fill(g.diff_head, PANEL);
        p.fill(Rect::new(pane.x, pane.y, 1, pane.h), LINE);

        let pad = self.s(PAD);
        let hh = g.diff_head.h;
        let top_h = self.s(22.0);
        let has_file = self.diff_path.is_some();
        // Статистика и имя файла не должны заезжать под кнопки шапки.
        let right = if has_file {
            if self.diff_img.is_some() {
                g.img_zoom_label.x - self.s(8.0)
            } else {
                g.btn_diff_wrap.x - self.s(8.0)
            }
        } else {
            g.btn_diff_close.x - self.s(12.0)
        };

        // статистика +/− — первая строка, справа
        let mut stats_left = right;
        if let Some(d) = self.diff.as_ref().filter(|_| self.diff_img.is_none()) {
            let rem = format!("−{}", d.removed);
            let add = format!("+{}", d.added);
            let rw = p.text_width(&rem, self.fonts.small);
            let aw = p.text_width(&add, self.fonts.small);
            p.text(
                &rem,
                Rect::new(right - rw, g.diff_head.y + self.s(1.0), rw + 1, top_h),
                if d.removed > 0 { RED } else { TEXT_FAINT },
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            p.text(
                &add,
                Rect::new(
                    right - rw - self.s(10.0) - aw,
                    g.diff_head.y + self.s(1.0),
                    aw + 1,
                    top_h,
                ),
                if d.added > 0 { GREEN } else { TEXT_FAINT },
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            stats_left = right - rw - self.s(10.0) - aw - self.s(10.0);
        }

        let info_right = (stats_left - self.s(8.0)).max(pane.x + pad);
        if let Some(path) = &self.diff_path {
            // Одна строка-«хлебные крошки»: каталог приглушённым шрифтом,
            // имя файла — крупнее и ярче. Путь при нехватке места сжимается
            // с начала, чтобы имя всегда оставалось видимым.
            let avail = (info_right - pane.x - pad).max(0);
            let name = file_name(path);
            let dir = &path[..path.len().saturating_sub(name.len())];
            let line_y = g.diff_head.y + self.s(5.0);
            let line_h = self.s(26.0);
            let name_font = self.fonts.h1;
            let dir_font = self.fonts.title;
            let name_w = p.text_width(&name, name_font);
            // Оба текста прижимаем к низу общей строки: имя крупнее, но
            // нижние края (и базовая линия) совпадают.
            let show_name = |p: &mut Painter, x: i32, w: i32| {
                p.text(
                    &name,
                    Rect::new(x, line_y, w.max(0), line_h),
                    TEXT,
                    name_font,
                    DT_LEFT | DT_SINGLELINE | DT_BOTTOM | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            };
            if dir.is_empty() || name_w >= avail {
                show_name(p, pane.x + pad, avail);
            } else {
                let gap = self.s(2.0);
                let dir_max = avail - name_w - gap;
                if dir_max <= self.s(8.0) {
                    show_name(p, pane.x + pad, avail);
                } else {
                    let shown = truncate_path(p, dir, dir_max, dir_font);
                    let dir_w = if shown.is_empty() {
                        0
                    } else {
                        p.text(
                            &shown,
                            Rect::new(pane.x + pad, line_y, dir_max, line_h),
                            TEXT_FAINT,
                            dir_font,
                            DT_LEFT | DT_SINGLELINE | DT_BOTTOM | DT_NOPREFIX,
                        );
                        p.text_width(&shown, dir_font)
                    };
                    show_name(p, pane.x + pad + dir_w, avail - dir_w);
                }
            }
        } else {
            p.text(
                "ИЗМЕНЕНИЯ ФАЙЛА",
                Rect::new(pane.x + pad, g.diff_head.y, (info_right - pane.x - pad).max(0), hh),
                TEXT_FAINT,
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }

        if has_file {
            let close_hot = self.hover == Hover::BtnDiffClose;
            if close_hot {
                p.round(g.btn_diff_close, self.s(4.0) as f32, BTN_HOVER);
            }
            let cx = g.btn_diff_close.x + g.btn_diff_close.w / 2;
            let cy = g.btn_diff_close.y + g.btn_diff_close.h / 2;
            let d = self.s(4.0);
            let cc = if close_hot { TEXT } else { TEXT_DIM };
            let lw2 = 1.2;
            p.line((cx - d) as f32, (cy - d) as f32, (cx + d) as f32, (cy + d) as f32, lw2, cc);
            p.line((cx + d) as f32, (cy - d) as f32, (cx - d) as f32, (cy + d) as f32, lw2, cc);
        }

        // Переключатель переноса строк: активный режим без переноса подсвечен,
        // иконка показывает текущее поведение (стрелка переноса или вправо).
        if has_file && self.diff_img.is_none() {
            let enabled = self.diff_img.is_none();
            let wrap_hot = enabled && self.hover == Hover::BtnDiffWrap;
            if wrap_hot || (!self.wrap && enabled) {
                let bg = if !self.wrap { ACCENT_SOFT } else { BTN_HOVER };
                p.round(g.btn_diff_wrap, self.s(4.0) as f32, bg);
            }
            let ic = if !enabled {
                TEXT_FAINT
            } else if wrap_hot || !self.wrap {
                TEXT
            } else {
                TEXT_DIM
            };
            let cx = g.btn_diff_wrap.x + g.btn_diff_wrap.w / 2;
            let cy = g.btn_diff_wrap.y + g.btn_diff_wrap.h / 2;
            let lw = 1.3;
            if self.wrap {
                // Перенос: линия вправо, вниз и обратно влево со стрелкой.
                let (l, r, t, b) = (cx - 5, cx + 5, cy - 3, cy + 3);
                p.line(l as f32, t as f32, r as f32, t as f32, lw, ic);
                p.line(r as f32, t as f32, r as f32, b as f32, lw, ic);
                p.line(r as f32, b as f32, l as f32, b as f32, lw, ic);
                p.line(l as f32, b as f32, (l + 3) as f32, (b - 3) as f32, lw, ic);
                p.line(l as f32, b as f32, (l + 3) as f32, (b + 3) as f32, lw, ic);
            } else {
                // Без переноса: длинная строка уходит вправо.
                p.line((cx - 6) as f32, (cy - 2) as f32, (cx + 6) as f32, (cy - 2) as f32, lw, ic);
                p.line((cx + 6) as f32, (cy - 2) as f32, (cx + 3) as f32, (cy - 5) as f32, lw, ic);
                p.line((cx + 6) as f32, (cy - 2) as f32, (cx + 3) as f32, (cy + 1) as f32, lw, ic);
                p.line((cx - 6) as f32, (cy + 3) as f32, (cx + 3) as f32, (cy + 3) as f32, lw, ic);
            }
        }

        if has_file && self.diff_img.is_some() {
            self.draw_diff_image_controls(p, g);
        }

        if g.diff_find.h > 0 {
            self.draw_diff_find(p, g);
        }

        let body = g.diff_body;
        if body.h <= 0 {
            return;
        }
        if self.diff_path.is_none() {
            p.text(
                "Файл не выбран",
                Rect::new(body.x, body.y + body.h / 2 - self.s(30.0), body.w, self.s(24.0)),
                TEXT_FAINT,
                self.fonts.ui,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            p.text(
                "Выберите файл в раскрытом коммите слева",
                Rect::new(
                    body.x,
                    body.y + body.h / 2 - self.s(4.0),
                    body.w,
                    self.s(20.0),
                ),
                TEXT_FAINT,
                self.fonts.small,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            return;
        }
        if self.diff_loading {
            p.text(
                "Загрузка изменений…",
                Rect::new(body.x, body.y, body.w, body.h),
                TEXT_FAINT,
                self.fonts.ui,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            return;
        }
        if let Some(e) = &self.diff_error {
            p.text(
                e,
                Rect::new(
                    body.x + self.s(16.0),
                    body.y + self.s(12.0),
                    (body.w - self.s(32.0)).max(0),
                    (body.h - self.s(24.0)).max(0),
                ),
                RED,
                self.fonts.ui,
                DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
            );
            return;
        }
        let nlines = self.diff.as_ref().map(|d| d.lines.len()).unwrap_or(0);
        if self.diff_img.is_some() {
            self.draw_diff_image(p, body);
            return;
        }
        if nlines == 0 {
            p.text(
                "Нет текстовых изменений (возможно, бинарный файл)",
                Rect::new(body.x, body.y, body.w, body.h),
                TEXT_FAINT,
                self.fonts.ui,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            return;
        }

        // Две колонки номеров: старая и новая версия, затем маркер и текст.
        let text_x = body.x + self.s(82.0);
        // Место под миникарту и скроллбар резервируем сразу: иначе на первом
        // кадре содержимое ещё не измерено и панель успела бы «прыгнуть».
        let text_w = self.diff_text_w(body);
        self.ensure_diff_layout(p, text_w);
        let hmax = self.diff_hscroll_max(body);
        self.diff_hscroll = self.diff_hscroll.clamp(0, hmax);
        // В координатах отрисовки сдвиг в физических px; округление не должно
        // оставлять пустоту справа.
        let hx = self.diff_hx(body);
        let mini = self.mini_rect(body);
        let content = self.diff_content_h();
        let maxs = (content - body.h as f32).max(0.0);
        if self.diff_scroll > maxs {
            self.diff_scroll = maxs;
        }
        if self.diff_scroll_target > maxs {
            self.diff_scroll_target = maxs;
        }
        // После загрузки прыгаем к первой правке: файл показан целиком, и начало
        // файла далеко не всегда то место, ради которого его открыли.
        if self.diff_jump && !(self.find_open && !self.find_matches.is_empty()) {
            let mut off = 0.0f32;
            let mut target = 0.0f32;
            if let Some(d) = &self.diff {
                for (i, line) in d.lines.iter().enumerate() {
                    if matches!(line.kind, DiffKind::Add | DiffKind::Del) {
                        target = off;
                        break;
                    }
                    off += self.diff_heights.get(i).copied().unwrap_or(0) as f32;
                }
            }
            self.diff_scroll = (target - body.h as f32 * 0.15).clamp(0.0, maxs);
            self.diff_scroll_target = self.diff_scroll;
            self.diff_jump = false;
        }

        let Some(d) = &self.diff else { return };
        let saved = p.clip(body);
        // Начинаем с первой видимой строки, а не с нулевой: иначе прокрутка
        // большого файла каждый кадр пробегала бы весь массив высот.
        let first = self.diff_line_at(self.diff_scroll);
        let base = self.diff_offsets.get(first).copied().unwrap_or(0);
        let base_y = body.y + self.s(4.0) - self.diff_scroll.round() as i32;
        let mut y = base_y + base;
        // Фон добавленных/удалённых строк — отдельным проходом, соседние
        // строки одного типа сливаем в один прямоугольник. Иначе каждая
        // строка требовала бы отдельного GDI+-вызова с переключением на текст.
        let mut bi = first;
        while bi < d.lines.len() {
            let kind = d.lines[bi].kind;
            let bg = match kind {
                DiffKind::Add => Some(tint(GREEN, PANEL_2, 0.09)),
                DiffKind::Del => Some(tint(RED, PANEL_2, 0.09)),
                DiffKind::Hunk => Some(tint(ACCENT, PANEL_2, 0.10)),
                _ => None,
            };
            let Some(bg) = bg else {
                bi += 1;
                continue;
            };
            let mut bj = bi + 1;
            while bj < d.lines.len() && d.lines[bj].kind == kind {
                bj += 1;
            }
            let top = base_y + self.diff_offsets.get(bi).copied().unwrap_or(0);
            if top > body.bottom() {
                break;
            }
            let bottom = base_y + self.diff_offsets.get(bj).copied().unwrap_or(0);
            if bottom >= body.y {
                p.fill(Rect::new(body.x, top, body.w, (bottom - top).max(0)), bg);
            }
            bi = bj;
        }
        let num_w = self.s(30.0);
        let first_h = self.s(16.0);
        let cw = (p.measure("0000000000", self.fonts.mono_small) / 10).max(1);
        for i in first..d.lines.len() {
            let line = &d.lines[i];
            let h = self.diff_heights.get(i).copied().unwrap_or(first_h);
            let rr = Rect::new(body.x, y, body.w, h);
            if rr.bottom() >= body.y && rr.y <= body.bottom() {
                let fg = match line.kind {
                    DiffKind::Add => GREEN,
                    DiffKind::Del => RED,
                    DiffKind::Hunk => ACCENT,
                    DiffKind::Ctx => TEXT_DIM,
                    DiffKind::Meta => TEXT_FAINT,
                };
                let (rs, rn) = self.diff_line_runs.get(i).copied().unwrap_or((0, 0));
                let runs = &self.diff_runs[rs as usize..(rs + rn) as usize];
                // Выделение — только по выбранным символам, поверх фона строки.
                if let Some((sa, sb)) = self.diff_sel_parts(i) {
                    if sa == sb {
                        // Свёрнутое выделение — тонкая каретка в месте клика.
                        let run = runs
                            .iter()
                            .find(|r| (r.start as usize) <= sa && sa <= r.end as usize)
                            .or_else(|| runs.iter().rev().find(|r| (r.start as usize) <= sa));
                        let (ry, rx, base) = run
                            .map(|r| (r.y, r.x, r.start as usize))
                            .unwrap_or((0, 0, 0));
                        let x = text_x + rx + cells_width(&line.text[base..sa], cw) - hx;
                        p.fill(
                            Rect::new(x.max(text_x), rr.y + ry, self.s(2.0).max(1), first_h),
                            tint(ACCENT, PANEL_2, 0.55),
                        );
                    } else {
                        for run in runs {
                            let a = (run.start as usize).max(sa);
                            let b = (run.end as usize).min(sb);
                            if a < b {
                                let x = text_x
                                    + run.x
                                    + cells_width(&line.text[run.start as usize..a], cw)
                                    - hx;
                                let w = cells_width(&line.text[a..b], cw);
                                let x0 = x.max(text_x);
                                let x1 = (x + w).min(text_x + text_w);
                                if x0 < x1 {
                                    p.fill(
                                        Rect::new(x0, rr.y + run.y, x1 - x0, first_h),
                                        tint(ACCENT, PANEL_2, 0.22),
                                    );
                                }
                            }
                        }
                    }
                }
                let hunk = matches!(line.kind, DiffKind::Hunk | DiffKind::Meta);
                let nh = first_h.min(rr.h);
                // Номера строк и маркер всегда на месте: горизонтальная
                // прокрутка двигает только текст.
                if !hunk {
                    // Две колонки: старая и новая нумерация (как в обычном
                    // unified diff). У `−` заполнена левая, у `+` — правая.
                    let old_label = line.old.map(|n| n.to_string()).unwrap_or_default();
                    let new_label = line.new.map(|n| n.to_string()).unwrap_or_default();
                    p.text(
                        &old_label,
                        Rect::new(body.x + self.s(4.0), rr.y, num_w, nh),
                        TEXT_FAINT,
                        self.fonts.mono_small,
                        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    p.text(
                        &new_label,
                        Rect::new(body.x + self.s(36.0), rr.y, num_w, nh),
                        TEXT_FAINT,
                        self.fonts.mono_small,
                        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    let marker = match line.kind {
                        DiffKind::Add => "+",
                        DiffKind::Del => "-",
                        _ => " ",
                    };
                    p.text(
                        marker,
                        Rect::new(body.x + self.s(68.0), rr.y, self.s(10.0), nh),
                        fg,
                        self.fonts.mono_small,
                        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                }
                // Реально изменённые фрагменты внутри пары `−`/`+` — ярче фона
                // строки. Так видно, что именно поменялось, а не только строка.
                let mark_bg = match line.kind {
                    DiffKind::Add => Some(tint(GREEN, PANEL_2, 0.28)),
                    DiffKind::Del => Some(tint(RED, PANEL_2, 0.28)),
                    _ => None,
                };
                if let Some(mbg) = mark_bg {
                    let (ms, mn) = self.diff_mark_lines.get(i).copied().unwrap_or((0, 0));
                    for &(ma, mb) in &self.diff_marks[ms as usize..(ms + mn) as usize] {
                        for run in runs {
                            let a = (run.start.max(ma) as usize).min(line.text.len());
                            let b = (run.end.min(mb) as usize).min(line.text.len());
                            if a < b {
                                let x = text_x
                                    + run.x
                                    + cells_width(&line.text[run.start as usize..a], cw)
                                    - hx;
                                let w = cells_width(&line.text[a..b], cw);
                                let x0 = x.max(text_x);
                                let x1 = (x + w).min(text_x + text_w);
                                if x0 < x1 {
                                    p.fill(Rect::new(x0, rr.y + run.y, x1 - x0, first_h), mbg);
                                }
                            }
                        }
                    }
                }
                // Совпадения поиска — поверх фона строки и правок, под текстом.
                let mut mi = self.find_matches.partition_point(|m| m.0 < i);
                while mi < self.find_matches.len() && self.find_matches[mi].0 == i {
                    let (_, ma, mb) = self.find_matches[mi];
                    let color = if mi == self.find_cur {
                        tint(YELLOW, PANEL_2, 0.55)
                    } else {
                        tint(YELLOW, PANEL_2, 0.30)
                    };
                    for run in runs {
                        let a = (run.start as usize).max(ma).min(line.text.len());
                        let b = (run.end as usize).min(mb).min(line.text.len());
                        if a < b {
                            let x = self.diff_run_screen_x(text_x, run, hx)
                                + cells_width(&line.text[run.start as usize..a], cw);
                            let w = cells_width(&line.text[a..b], cw);
                            let x0 = x.max(text_x);
                            let x1 = (x + w).min(text_x + text_w);
                            if x0 < x1 {
                                p.fill(Rect::new(x0, rr.y + run.y, x1 - x0, first_h), color);
                            }
                        }
                    }
                    mi += 1;
                }
                let sel = self.diff_sel_parts(i);
                if hunk {
                    draw_runs_selected(
                        p,
                        &line.text,
                        runs,
                        text_x,
                        rr.y,
                        text_w,
                        first_h,
                        cw,
                        hx,
                        sel,
                        |_| fg,
                        self.fonts.mono_small,
                    );
                } else {
                    // Git-изменения показываем только фоном: обычный текст
                    // остаётся нейтральным, цвет даёт лишь подсветка.
                    draw_runs_selected(
                        p,
                        &line.text,
                        runs,
                        text_x,
                        rr.y,
                        text_w,
                        first_h,
                        cw,
                        hx,
                        sel,
                        |run| {
                            if run.syn == Syn::Plain {
                                TEXT
                            } else {
                                syn_color(run.syn)
                            }
                        },
                        self.fonts.mono_small,
                    );
                }
            }
            y += h;
            if y > body.bottom() {
                break;
            }
        }
        if d.truncated {
            p.text(
                "… diff обрезан: файл слишком большой",
                Rect::new(text_x, y, text_w, self.s(18.0)),
                YELLOW,
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }
        p.unclip(saved);

        if let Some(mm) = mini {
            self.draw_minimap(p, mm, body, content);
        }

        if let Some((track, thumb)) = self.scrollbar(body, content, self.diff_scroll) {
            p.round(track, self.s(3.0) as f32, mix(SCROLL_THUMB, PANEL_2, 0.5));
            let hot = self.hover == Hover::ThumbDiff;
            p.round(
                thumb,
                self.s(3.0) as f32,
                if hot { SCROLL_THUMB_HOVER } else { SCROLL_THUMB },
            );
        }

        // Горизонтальный скроллбар — только в режиме без переноса и когда
        // содержимое действительно шире области.
        if let Some((track, thumb)) = self.hscrollbar(body) {
            p.round(track, self.s(2.0) as f32, mix(SCROLL_THUMB, PANEL_2, 0.5));
            let hot = self.hover == Hover::ThumbDiffH;
            p.round(
                thumb,
                self.s(2.0) as f32,
                if hot { SCROLL_THUMB_HOVER } else { SCROLL_THUMB },
            );
        }
    }

    /// Управление картинкой в шапке diff: «−», процент, «+», сброс, а для GIF —
    /// кадры и пауза. Рисуется вместо кнопки переноса строк.
    fn draw_diff_image_controls(&self, p: &mut Painter, g: &Geom) {
        let Some(img) = &self.diff_img else { return };
        let rad = self.s(4.0) as f32;
        let center = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);

        // Уменьшить.
        if self.hover == Hover::BtnImgZoomOut {
            p.round(g.img_zoom_out, rad, BTN_HOVER);
        }
        let (cx, cy) = center(g.img_zoom_out);
        let col = if self.hover == Hover::BtnImgZoomOut { TEXT } else { TEXT_DIM };
        let d = self.s(4.0);
        p.line((cx - d) as f32, cy as f32, (cx + d) as f32, cy as f32, 1.3, col);

        // Увеличить.
        if self.hover == Hover::BtnImgZoomIn {
            p.round(g.img_zoom_in, rad, BTN_HOVER);
        }
        let (cx, cy) = center(g.img_zoom_in);
        let col = if self.hover == Hover::BtnImgZoomIn { TEXT } else { TEXT_DIM };
        p.line((cx - d) as f32, cy as f32, (cx + d) as f32, cy as f32, 1.3, col);
        p.line(cx as f32, (cy - d) as f32, cx as f32, (cy + d) as f32, 1.3, col);

        // Сброс зума к режиму «вписать в область» (zoom = 1.0).
        if self.hover == Hover::BtnImgReset {
            p.round(g.img_zoom_reset, rad, BTN_HOVER);
        }
        p.text(
            "вписать",
            g.img_zoom_reset,
            if self.hover == Hover::BtnImgReset || img.zoom > 1.0001 {
                TEXT
            } else {
                TEXT_DIM
            },
            self.fonts.small,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        p.text(
            &format!("{}%", (img.zoom * 100.0).round() as i32),
            g.img_zoom_label,
            if img.zoom > 1.0001 { TEXT } else { TEXT_DIM },
            self.fonts.small,
            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );

        if !img.animated() {
            return;
        }
        if let Some((n, total)) = img.frame_info() {
            p.text(
                &format!("кадр {}/{}", n, total),
                g.img_frame_label,
                TEXT_FAINT,
                self.fonts.small,
                DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }

        // Предыдущий / следующий кадр.
        for (r, hot, left) in [
            (g.img_prev, self.hover == Hover::BtnImgPrev, true),
            (g.img_next, self.hover == Hover::BtnImgNext, false),
        ] {
            if hot {
                p.round(r, rad, BTN_HOVER);
            }
            let (cx, cy) = center(r);
            let c = if hot { TEXT } else { TEXT_DIM };
            let t = self.s(4.0);
            let w = self.s(3.0);
            let (a, b) = if left { (cx + w, cx - w) } else { (cx - w, cx + w) };
            p.line(a as f32, (cy - t) as f32, b as f32, cy as f32, 1.3, c);
            p.line(b as f32, cy as f32, a as f32, (cy + t) as f32, 1.3, c);
        }

        // Пауза/плей.
        let hot = self.hover == Hover::BtnImgPlay;
        if hot {
            p.round(g.img_play, rad, BTN_HOVER);
        }
        let (cx, cy) = center(g.img_play);
        let c = if hot { TEXT } else { TEXT_DIM };
        let t = self.s(4.0);
        let w = self.s(3.0);
        if img.paused {
            p.line((cx - w) as f32, (cy - t) as f32, (cx + w) as f32, cy as f32, 1.3, c);
            p.line((cx + w) as f32, cy as f32, (cx - w) as f32, (cy + t) as f32, 1.3, c);
        } else {
            p.line((cx - w) as f32, (cy - t) as f32, (cx - w) as f32, (cy + t) as f32, 1.6, c);
            p.line((cx + w - 1) as f32, (cy - t) as f32, (cx + w - 1) as f32, (cy + t) as f32, 1.6, c);
        }
    }

    /// Превью файла-картинки: «было» и «стало» рядом (или одно, если версия
    /// одна). Обе картинки масштабируются одинаково, чтобы было видно, если
    /// размер изменился. Зум/панорама общие для обеих версий.
    fn draw_diff_image(&mut self, p: &mut Painter, body: Rect) {
        self.image_clamp_state(body);
        let Some(img) = &self.diff_img else { return };
        let inner = body.inset(self.s(14.0));
        if inner.w <= 0 || inner.h <= 0 {
            return;
        }

        let items = image_sides(img);
        if items.is_empty() {
            p.text(
                "Не удалось показать изображение",
                Rect::new(body.x, body.y, body.w, body.h),
                TEXT_FAINT,
                self.fonts.ui,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            return;
        }
        let areas = self.image_areas(inner, items.len());

        let label_h = self.s(22.0);
        for (item, area) in items.iter().zip(&areas) {
            p.text(
                item.label,
                Rect::new(area.x, area.y, area.w, label_h),
                TEXT_DIM,
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            if let Some(v) = item.view {
                let info = if v.animated() {
                    format!(
                        "{}×{} · {} · {}",
                        v.src_w,
                        v.src_h,
                        util::plural(v.frames.len() as i64, "кадр", "кадра", "кадров"),
                        util::human_size(v.bytes)
                    )
                } else {
                    format!("{}×{} · {}", v.src_w, v.src_h, util::human_size(v.bytes))
                };
                p.text(
                    &info,
                    Rect::new(area.x, area.y, area.w, label_h),
                    TEXT_FAINT,
                    self.fonts.small,
                    DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
            }
        }

        // Общий масштаб: относительные размеры версий должны сохраняться.
        let fit = self.image_fit(&items, &areas);
        let zoom = img.zoom.clamp(1.0, IMG_ZOOM_MAX);
        let pan_x = img.pan_x * zoom;
        let pan_y = img.pan_y * zoom;

        for (item, area) in items.iter().zip(&areas) {
            let ia = self.image_pic_area(*area);
            match item.view {
                Some(v) => {
                    let dw = (v.w as f32 * fit * zoom).max(1.0);
                    let dh = (v.h as f32 * fit * zoom).max(1.0);
                    let x = ia.x + ((ia.w as f32 - dw) / 2.0).round() as i32 + pan_x.round() as i32;
                    let y = ia.y + ((ia.h as f32 - dh) / 2.0).round() as i32 + pan_y.round() as i32;
                    let r = Rect::new(x, y, dw.round() as i32, dh.round() as i32);
                    // Каждая версия живёт в своей области: при увеличении они не
                    // должны наезжать друг на друга.
                    let saved = p.clip(ia);
                    p.image(r, v.bmp());
                    p.round_stroke(r, self.s(2.0) as f32, 1.0, LINE);
                    p.unclip(saved);
                }
                None => {
                    p.round(ia, self.s(4.0) as f32, tint(PANEL_2, LINE, 0.3));
                }
            }
        }

        for (item, area) in items.iter().zip(&areas) {
            if item.view.is_some() {
                continue;
            }
            let ia = self.image_pic_area(*area).inset(self.s(12.0));
            let (msg, col) = match item.err {
                Some(e) => (e, RED),
                None => ("нет версии", TEXT_FAINT),
            };
            p.text(
                msg,
                ia,
                col,
                self.fonts.small,
                DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
            );
        }
    }

    /// Освободить GDI+ Bitmap миникарты и её буфер.
    fn dispose_minimap_bmp(&mut self) {
        if !self.mini_bmp.is_null() {
            unsafe {
                GdipDisposeImage(self.mini_bmp);
            }
            self.mini_bmp = std::ptr::null_mut();
        }
        self.mini_bmp_w = 0;
        self.mini_pixels.clear();
    }

    fn clear_minimap_cache(&mut self) {
        self.dispose_minimap_bmp();
        self.mini_marks.clear();
        self.mini_marks_rows = 0;
    }

    /// Собрать картинку полос миникарты по флагам `mini_marks`.
    fn build_minimap_bitmap(&mut self, w: i32) {
        self.dispose_minimap_bmp();
        let rows = self.mini_marks_rows;
        if w <= 0 || rows == 0 || self.mini_marks.len() != rows {
            return;
        }
        let stride = w as usize * 4;
        let mut px = vec![0u8; stride * rows];
        for (r, &m) in self.mini_marks.iter().enumerate() {
            if m == 0 {
                continue;
            }
            let c = minimap_color(m);
            let b = (c & 0xFF) as u8;
            let g = ((c >> 8) & 0xFF) as u8;
            let rr = ((c >> 16) & 0xFF) as u8;
            let a = ((c >> 24) & 0xFF) as u8;
            let off = r * stride;
            for x in 0..w as usize {
                let q = off + x * 4;
                px[q] = b;
                px[q + 1] = g;
                px[q + 2] = rr;
                px[q + 3] = a;
            }
        }
        let mut bmp: *mut c_void = std::ptr::null_mut();
        let st = unsafe {
            GdipCreateBitmapFromScan0(
                w,
                rows as i32,
                stride as i32,
                PIXELFORMAT_32BPP_ARGB,
                px.as_mut_ptr(),
                &mut bmp,
            )
        };
        if st != 0 || bmp.is_null() {
            return;
        }
        self.mini_bmp = bmp;
        self.mini_bmp_w = w;
        self.mini_pixels = px;
    }

    /// Узкая полоса справа: весь файл сверху вниз, правки — цветными штрихами,
    /// текущее окно просмотра — рамкой. Клик/перетаскивание перематывают diff.
    fn draw_minimap(&mut self, p: &mut Painter, mm: Rect, body: Rect, content: f32) {
        if self.diff.is_none() {
            return;
        }
        p.round(mm, self.s(3.0) as f32, mix(SCROLL_THUMB, PANEL_2, 0.35));

        let rows = mm.h.max(1) as usize;
        // Полосы зависят только от раскладки и высоты панели, поэтому
        // пересобираем их не каждый кадр: иначе прокрутка большого файла
        // каждый раз пробегала бы все строки.
        if self.mini_marks_rows != rows || self.mini_marks.len() != rows {
            let mut marks = vec![0u8; rows];
            if let Some(d) = &self.diff {
                for (i, line) in d.lines.iter().enumerate() {
                    let h = self.diff_heights.get(i).copied().unwrap_or(0) as f32;
                    let flag = match line.kind {
                        DiffKind::Add => 1u8,
                        DiffKind::Del => 2u8,
                        DiffKind::Hunk => 4u8,
                        _ => 0u8,
                    };
                    if flag != 0 && content > 0.0 && h > 0.0 {
                        let y = self.diff_offsets.get(i).copied().unwrap_or(0) as f32;
                        let r0 = ((y / content) * rows as f32).floor() as i32;
                        let r1 = (((y + h) / content) * rows as f32).ceil() as i32;
                        let r0 = r0.clamp(0, rows as i32 - 1) as usize;
                        let r1 = r1.clamp(r0 as i32 + 1, rows as i32) as usize;
                        for m in marks.iter_mut().take(r1).skip(r0) {
                            *m |= flag;
                        }
                    }
                }
            }
            self.mini_marks = marks;
            self.mini_marks_rows = rows;
            // Раскладка изменилась — старую картинку полос выбрасываем.
            self.dispose_minimap_bmp();
        }

        let inner = (mm.w - self.s(4.0)).max(1);
        // Сами полосы — в маленьком GDI+ Bitmap: одна отрисовка вместо
        // сотен однопиксельных прямоугольников на каждом кадре.
        if self.mini_bmp.is_null() || self.mini_bmp_w != inner {
            self.build_minimap_bitmap(inner);
        }
        if !self.mini_bmp.is_null() {
            p.image(Rect::new(mm.x + self.s(2.0), mm.y, inner, rows as i32), self.mini_bmp);
        }

        let vh = ((body.h as f32 / content) * mm.h as f32)
            .max(self.s(16.0) as f32)
            .min(mm.h as f32);
        let maxs = (content - body.h as f32).max(1.0);
        let voff = (self.diff_scroll / maxs * (mm.h as f32 - vh)).clamp(0.0, mm.h as f32 - vh);
        let vp = Rect::new(
            mm.x,
            mm.y + voff.round() as i32,
            mm.w,
            vh.round() as i32,
        );
        let hot = self.hover == Hover::MiniDiff;
        let vc = if hot { ACCENT } else { mix(ACCENT, PANEL_2, 0.35) };
        p.round_stroke(vp, self.s(2.0) as f32, 1.0, vc);
    }
}

fn strip_subject(body: &str, subject: &str) -> String {
    let body = body.trim();
    if let Some(rest) = body.strip_prefix(subject) {
        rest.trim().to_string()
    } else {
        body.to_string()
    }
}

/// Полный текст подсказки: ID, автор, время и описание коммита.
fn commit_tooltip(c: &git::Commit, body: &str) -> String {
    let mut text = format!(
        "{}  ·  {}  ·  {}  ·  {}\n{}",
        c.short,
        c.author,
        util::compact_time(c.time),
        util::relative_short(c.time),
        c.subject
    );
    let rest = strip_subject(body, &c.subject);
    let rest = rest.trim();
    if !rest.is_empty() {
        text.push_str("\n\n");
        text.push_str(rest);
    }
    text
}

/// Имя файла без каталогов — для шапки diff и списка файлов.
fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

/// Сжать путь спереди под ширину `max_w`, оставив хвост у имени файла:
/// `…/Scenes/Dev_PlanetAudit.unity`. Режем по границе каталога, чтобы не
/// оставлять половину имени папки.
fn truncate_path(p: &mut Painter, text: &str, max_w: i32, font: HFONT) -> String {
    if max_w <= 0 {
        return String::new();
    }
    if p.text_width(text, font) <= max_w {
        return text.to_string();
    }
    let ell = "…";
    let ell_w = p.text_width(ell, font);
    if ell_w > max_w {
        return String::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut start = 0usize;
    while start < chars.len() {
        let cand: String = std::iter::once('…').chain(chars[start..].iter().copied()).collect();
        if p.text_width(&cand, font) <= max_w {
            break;
        }
        start += 1;
    }
    if start >= chars.len() {
        return ell.to_string();
    }
    while start < chars.len() && chars[start] != '/' && chars[start] != '\\' {
        start += 1;
    }
    if start >= chars.len() {
        return ell.to_string();
    }
    std::iter::once('…').chain(chars[start..].iter().copied()).collect()
}

/// Каталог файла без имени — приглушённая правая колонка в списке файлов.
fn dir_path(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(i) => &path[..i],
        None => "",
    }
}

/// Буква статуса как в VS Code Source Control и её цвет.
fn status_style(st: char) -> (u32, char) {
    match st {
        'A' => (GREEN, 'A'),
        'D' => (RED, 'D'),
        'R' => (ACCENT, 'R'),
        'C' => (ACCENT, 'C'),
        'U' | 'T' => (YELLOW, st),
        _ => (YELLOW, 'M'),
    }
}

// ---------------------------------------------------------------------------
// Ввод
// ---------------------------------------------------------------------------

impl App {
    pub fn startup(&mut self) {
        let arg = std::env::args().nth(1).filter(|a| !a.trim().is_empty());
        let path = arg.or_else(crate::util::load_last_repo);
        if let Some(p) = path {
            self.open_repo(p);
        }
    }

    pub fn on_size(&mut self) {
        self.update_size();
        self.clamp_scroll();
        self.invalidate();
    }

    /// Скрыть подсказку и снять таймер длительного наведения.
    fn clear_tooltip(&mut self) {
        self.tooltip = None;
        self.tooltip_row = None;
        self.hover_pending = None;
        unsafe {
            KillTimer(self.hwnd, TIMER_TOOLTIP);
        }
    }

    fn arm_tooltip(&mut self, i: usize, x: i32, y: i32) {
        if !self.show_tooltips {
            return;
        }
        self.tooltip = None;
        self.hover_pending = None;
        self.tooltip_row = Some(i);
        self.tooltip_pt = (x, y);
        unsafe {
            SetTimer(self.hwnd, TIMER_TOOLTIP, TOOLTIP_DELAY, std::ptr::null());
        }
    }

    /// Показать подсказку, если курсор всё ещё на строке этого коммита, а
    /// детали уже загрузились. Нужно и для выбранного коммита: его детали
    /// грузятся и без наведения, и таймер успевает сдаться раньше ответа.
    fn show_tooltip_if_hovered(&mut self, hash: &str) {
        let Some(i) = self.tooltip_row else { return };
        if self.hover != Hover::Row(i) {
            return;
        }
        if self.commits.get(i).map(|c| c.hash.as_str()) != Some(hash) {
            return;
        }
        let Some(d) = self.detail_cache.get(hash) else { return };
        let Some(c) = self.commits.get(i) else { return };
        self.tooltip = Some(commit_tooltip(c, &d.body));
        self.invalidate();
    }

    /// Сработал таймер: плавная прокрутка, анимация GIF или длительное наведение.
    pub fn on_timer(&mut self, id: usize) {
        if id == TIMER_SCROLL {
            self.animate_scroll();
            return;
        }
        if id == TIMER_CARET {
            if !self.find_open || !self.animations {
                self.set_caret_timer(false);
                return;
            }
            self.find_caret = !self.find_caret;
            self.invalidate();
            return;
        }
        if id == TIMER_CACHE {
            self.diff_cache.prune();
            if self.diff_cache.is_empty() {
                self.cache_timer_on = false;
                unsafe {
                    KillTimer(self.hwnd, TIMER_CACHE);
                }
            }
            return;
        }
        if id == TIMER_ANIM {
            let now = Instant::now();
            let changed = self.diff_img.as_mut().is_some_and(|img| img.tick(now));
            if !self.diff_img.as_ref().is_some_and(ImageDiffView::playing) {
                self.set_anim(false);
            }
            if changed {
                self.invalidate();
            }
            return;
        }
        if id != TIMER_TOOLTIP {
            return;
        }
        unsafe {
            KillTimer(self.hwnd, TIMER_TOOLTIP);
        }
        let Some(i) = self.tooltip_row else { return };
        if self.hover != Hover::Row(i) {
            return;
        }
        let Some(c) = self.commits.get(i) else { return };
        let hash = c.hash.clone();
        let merge = c.parents.len() > 1;
        if let Some(d) = self.detail_cache.get(&hash) {
            self.tooltip = Some(commit_tooltip(c, &d.body));
            self.invalidate();
            return;
        }
        // Детали уже грузятся для выбранного коммита — дождёмся их.
        if Some(&hash) == self.sel_hash.as_ref() && self.loading_detail {
            return;
        }
        if self.hover_pending.as_deref() == Some(hash.as_str()) {
            return;
        }
        let Some(repo) = &self.repo else { return };
        let root = repo.root.clone();
        self.hover_pending = Some(hash.clone());
        self.spawn_job(move || JobResult::Details {
            res: git::details(&root, &hash, merge),
            hash,
        });
    }

    pub fn on_mouse_down(&mut self, x: i32, y: i32) {
        if self.menu.is_some() {
            self.menu_click(x, y);
            return;
        }
        self.clear_tooltip();
        self.stop_scroll_anim();
        let g = self.geom();
        // Клик вне строк diff снимает выделение (контекстное меню сюда не идёт).
        // Панель поиска — исключение: работа с ней не трогает выделение строк.
        let in_find = g.diff_find.h > 0 && g.diff_find.contains(x, y);
        if in_find && self.find_inner.contains(x, y) {
            let hit = self.hit_test(x, y);
            if matches!(hit, Hover::None) {
                let pos = self.find_pos_from_x(x);
                let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
                if shift {
                    if self.find_anchor.is_none() {
                        self.find_anchor = Some(self.find_caret_pos);
                    }
                } else {
                    self.find_anchor = Some(pos);
                }
                self.find_caret_pos = pos;
                self.find_caret = true;
                self.drag = Some(Drag::FindSelect);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.invalidate();
                return;
            }
        }
        if !g.diff_body.contains(x, y) && !in_find {
            self.diff_sel = None;
            self.diff_anchor = None;
        }
        let hit = self.hit_test(x, y);
        if hit != Hover::ImgPan {
            self.img_click = None;
        }
        match hit {
            Hover::BtnOpen | Hover::EmptyOpen => self.open_folder_dialog(),
            Hover::BtnRefresh => self.reload(),
            Hover::BtnSettings => {
                let g = self.geom();
                self.open_settings_menu(g.btn_settings.x, g.btn_settings.bottom() + self.s(4.0));
            }
            Hover::BtnMin => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Hover::BtnMax => unsafe {
                if IsZoomed(self.hwnd) != 0 {
                    let _ = ShowWindow(self.hwnd, SW_RESTORE);
                } else {
                    let _ = ShowWindow(self.hwnd, SW_MAXIMIZE);
                }
            },
            Hover::BtnClose => unsafe {
                let _ = PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
            },
            Hover::Row(i) => self.select(i),
            Hover::BtnDiffClose => self.clear_diff(),
            Hover::BtnDiffWrap => self.toggle_diff_wrap(),
            Hover::BtnImgZoomOut => self.image_zoom_step(1.0 / IMG_ZOOM_STEP),
            Hover::BtnImgZoomIn => self.image_zoom_step(IMG_ZOOM_STEP),
            Hover::BtnImgReset => self.image_zoom_reset(),
            Hover::BtnImgPrev => self.image_step_frame(-1),
            Hover::BtnImgNext => self.image_step_frame(1),
            Hover::BtnImgPlay => self.image_toggle_pause(),
            Hover::ImgPan => {
                let now = Instant::now();
                let dbl = self.img_click.is_some_and(|(t, px, py)| {
                    now.duration_since(t) <= IMG_DBL_CLICK
                        && (x - px).abs() <= self.s(4.0)
                        && (y - py).abs() <= self.s(4.0)
                });
                if dbl {
                    // Двойной клик — сброс к «вписать».
                    self.img_click = None;
                    self.drag = None;
                    unsafe {
                        ReleaseCapture();
                    }
                    self.image_zoom_reset();
                } else {
                    self.img_click = Some((now, x, y));
                    if let Some(v) = &self.diff_img {
                        self.drag = Some(Drag::ImagePan {
                            grab_x: x,
                            grab_y: y,
                            pan_x: v.pan_x,
                            pan_y: v.pan_y,
                        });
                        unsafe {
                            SetCapture(self.hwnd);
                        }
                    }
                }
            }
            Hover::BtnFindClose => self.close_find(),
            Hover::FindPrev => self.find_step(false),
            Hover::FindNext => self.find_step(true),
            Hover::FileRow(i) => {
                self.file_sel = Some(i);
                if let Some(f) = self.detail.as_ref().and_then(|d| d.files.get(i)) {
                    let path = f.path.clone();
                    let old = f.old_path.clone();
                    self.open_diff(path, old);
                }
            }
            Hover::SplitDiff => {
                self.drag = Some(Drag::SplitDiff);
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            Hover::ThumbDiff => {
                let content = self.diff_content_h();
                if let Some((_, thumb)) = self.scrollbar(g.diff_body, content, self.diff_scroll) {
                    self.drag = Some(Drag::ThumbDiff {
                        grab_y: y,
                        scroll0: self.diff_scroll,
                        thumb_h: thumb.h,
                    });
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                }
            }
            Hover::MiniDiff => {
                self.mini_scroll_to(y, &g);
                self.drag = Some(Drag::MiniDiff);
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            Hover::ThumbDiffH => {
                if let Some((_, thumb)) = self.hscrollbar(g.diff_body) {
                    // Клик по треку — сразу перемотка, затем тащим бегунок.
                    if !thumb.contains(x, y) {
                        self.hscroll_to(x, g.diff_body);
                    }
                    self.drag = Some(Drag::ThumbDiffH {
                        grab_x: x,
                        scroll0: self.diff_hscroll,
                        thumb_w: thumb.w,
                    });
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                }
            }
            Hover::ThumbMain => {
                let content = self.commits.len() as f32 * self.row_h()
                    + (self.expanded_h - self.row_h()).max(0.0);
                if let Some((_, thumb)) = self.scrollbar(g.list, content, self.scroll) {
                    self.drag = Some(Drag::ThumbMain {
                        grab_y: y,
                        scroll0: self.scroll,
                        thumb_h: thumb.h,
                    });
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                }
            }
            Hover::None => {
                if let Some(pos) = self.diff_pos_at(x, y) {
                    let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
                    let anchor = if shift { self.diff_anchor.unwrap_or(pos) } else { pos };
                    self.diff_anchor = Some(anchor);
                    self.diff_sel = Some((anchor, pos));
                    self.drag = Some(Drag::SelectDiff);
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                } else if g.diff_body.contains(x, y) {
                    // Пустое место ниже последней строки — сброс.
                    self.diff_sel = None;
                    self.diff_anchor = None;
                }
            }
        }
        self.invalidate();
    }

    pub fn on_mouse_up(&mut self) {
        if self.drag.is_some() {
            self.drag = None;
            unsafe {
                ReleaseCapture();
            }
            self.invalidate();
        }
    }

    pub fn on_mouse_move(&mut self, x: i32, y: i32) {
        if let Some(m) = self.menu.as_mut() {
            let hot = if m.rect.contains(x, y) {
                m.rows
                    .iter()
                    .zip(m.items.iter())
                    .position(|(r, it)| it.id != 0 && r.contains(x, y))
            } else {
                None
            };
            if m.hot != hot {
                m.hot = hot;
                self.invalidate();
            }
            return;
        }
        if let Some(d) = self.drag {
            let g = self.geom();
            match d {
                Drag::SplitDiff => {
                    let logical = (self.cw - x) as f32 / self.scale;
                    let max = (self.cw as f32 / self.scale - LEFT_MIN_W).max(DIFF_MIN_W);
                    self.diff_w = logical.clamp(DIFF_MIN_W, max);
                }
                Drag::ThumbMain { grab_y, scroll0, thumb_h } => {
                    let content = self.commits.len() as f32 * self.row_h()
                        + (self.expanded_h - self.row_h()).max(0.0);
                    if let Some((track, _)) = self.scrollbar(g.list, content, self.scroll) {
                        let range = (track.h - thumb_h).max(1) as f32;
                        let maxs = (content - g.list.h as f32).max(0.0);
                        let dy = (y - grab_y) as f32;
                        self.scroll = (scroll0 + dy * maxs / range).clamp(0.0, maxs);
                        self.scroll_target = self.scroll;
                    }
                }
                Drag::ThumbDiff { grab_y, scroll0, thumb_h } => {
                    let content = self.diff_content_h();
                    if let Some((track, _)) = self.scrollbar(g.diff_body, content, self.diff_scroll) {
                        let range = (track.h - thumb_h).max(1) as f32;
                        let maxs = (content - g.diff_body.h as f32).max(0.0);
                        let dy = (y - grab_y) as f32;
                        self.diff_scroll = (scroll0 + dy * maxs / range).clamp(0.0, maxs);
                        self.diff_scroll_target = self.diff_scroll;
                    }
                }
                Drag::ThumbDiffH { grab_x, scroll0, thumb_w } => {
                    if let Some((track, _)) = self.hscrollbar(g.diff_body) {
                        let range = (track.w - thumb_w).max(1) as f32;
                        let maxs = self.diff_hscroll_max(g.diff_body) as f32;
                        let dx = (x - grab_x) as f32;
                        self.diff_hscroll = (scroll0 as f32 + dx * maxs / range)
                            .round()
                            .clamp(0.0, maxs) as i32;
                    }
                }
                Drag::MiniDiff => self.mini_scroll_to(y, &g),
                Drag::ImagePan { grab_x, grab_y, pan_x, pan_y } => {
                    let zoom = self.diff_img.as_ref().map(|v| v.zoom).unwrap_or(1.0).max(0.01);
                    if let Some((sides, areas, fit)) = self.image_layout(g.diff_body) {
                        let (lx, ly) = self.image_pan_limit(&sides, &areas, fit, zoom);
                        if let Some(v) = self.diff_img.as_mut() {
                            v.pan_x = (pan_x + (x - grab_x) as f32 / zoom).clamp(-lx, lx);
                            v.pan_y = (pan_y + (y - grab_y) as f32 / zoom).clamp(-ly, ly);
                        }
                    }
                }
                Drag::SelectDiff => {
                    if let Some(a) = self.diff_anchor {
                        let body = g.diff_body;
                        let pos = if y < body.y {
                            Some((0usize, 0usize))
                        } else if y > body.bottom() {
                            self.diff.as_ref().and_then(|d| {
                                d.lines.len().checked_sub(1).map(|i| (i, d.lines[i].text.len()))
                            })
                        } else {
                            self.diff_pos_at(x, y)
                        };
                        if let Some(pos) = pos {
                            self.diff_sel = Some((a, pos));
                        }
                    }
                }
                Drag::FindSelect => {
                    self.find_caret_pos = self.find_pos_from_x(x);
                    self.find_caret = true;
                }
            }
            self.invalidate();
            return;
        }

        let h = self.hit_test(x, y);
        if h != self.hover {
            self.hover = h;
            self.clear_tooltip();
            if let Hover::Row(i) = h {
                self.arm_tooltip(i, x, y);
            }
            self.invalidate();
        } else if let Hover::Row(i) = h {
            if self.tooltip.is_some() {
                self.tooltip_pt = (x, y);
                self.invalidate();
            } else if self.tooltip_row.is_none() {
                // Подсказку могли снять колесом или кликом — взводим заново,
                // хотя курсор так и остался на той же строке.
                self.arm_tooltip(i, x, y);
            } else {
                self.tooltip_pt = (x, y);
            }
        }
        if !self.tracking {
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                TrackMouseEvent(&mut t);
            }
            self.tracking = true;
        }
    }

    pub fn on_mouse_leave(&mut self) {
        self.tracking = false;
        self.clear_tooltip();
        if let Some(m) = self.menu.as_mut() {
            m.hot = None;
        }
        if self.hover != Hover::None {
            self.hover = Hover::None;
            self.invalidate();
        }
    }

    pub fn on_wheel(&mut self, x: i32, y: i32, delta: i32, shift: bool) {
        // Подсказка или меню могли висеть поверх панели: тогда перерисовываем
        // всё окно, иначе хватит области, которая прокрутилась.
        let overlay = self.tooltip.is_some() || self.menu.is_some();
        self.clear_tooltip();
        let g = self.geom();
        // Колесо над картинкой меняет общий зум вокруг курсора.
        if self.diff_img.is_some() && g.diff_body.contains(x, y) {
            let over = self.image_layout(g.diff_body).is_some_and(|(_, areas, _)| {
                areas
                    .iter()
                    .any(|a| self.image_pic_area(*a).contains(x, y))
            });
            if over {
                let factor = if delta >= 0 {
                    IMG_ZOOM_STEP
                } else {
                    1.0 / IMG_ZOOM_STEP
                };
                self.image_zoom_at(x, y, factor);
                return;
            }
        }
        let step = self.row_h() * 3.0 * (delta as f32 / 120.0);
        let mut panel: Option<Rect> = None;
        let mut animated = false;
        if g.diff.h > 0 && g.diff.contains(x, y) {
            if shift && !self.wrap && self.diff_img.is_none() {
                // Shift+колесо — горизонтальная прокрутка примерно на 3 символа.
                let cw = (self.s(7.0) as f32 / self.scale).round().max(1.0) as i32;
                let dx = delta * 3 * cw / 120;
                let max = self.diff_hscroll_max(g.diff_body);
                self.diff_hscroll = (self.diff_hscroll - dx).clamp(0, max);
                panel = Some(g.diff_body);
            } else {
                let max = (self.diff_content_h() - g.diff_body.h as f32).max(0.0);
                self.diff_scroll_target = (self.diff_scroll_target - step).clamp(0.0, max);
                self.start_scroll_anim();
                animated = self.animations;
                panel = Some(g.diff_body);
            }
        } else if g.list.contains(x, y) || g.center.contains(x, y) {
            let max = self.max_scroll(g.list.h);
            self.scroll_target = (self.scroll_target - step).clamp(0.0, max);
            self.start_scroll_anim();
            animated = self.animations;
            panel = Some(g.list);
        }
        if overlay {
            self.invalidate();
        } else if !animated {
            if let Some(r) = panel {
                self.invalidate_rect(r);
            }
        }
    }

    /// Наклон колеса (WM_MOUSEHWHEEL) листает diff по горизонтали.
    pub fn on_hwheel(&mut self, x: i32, y: i32, delta: i32) {
        let overlay = self.tooltip.is_some() || self.menu.is_some();
        self.clear_tooltip();
        let g = self.geom();
        if g.diff.h <= 0 || !g.diff.contains(x, y) {
            return;
        }
        if self.wrap || self.diff_img.is_some() {
            return;
        }
        let cw = (self.s(7.0) as f32 / self.scale).round().max(1.0) as i32;
        let dx = delta * 3 * cw / 120;
        let max = self.diff_hscroll_max(g.diff_body);
        self.diff_hscroll = (self.diff_hscroll + dx).clamp(0, max);
        if overlay {
            self.invalidate();
        } else {
            self.invalidate_rect(g.diff_body);
        }
    }

    /// Ctrl+C: выделенный фрагмент текста, иначе путь файла.
    fn copy_diff_selection(&self) {
        if self.diff_sel_nonempty() {
            let Some(((sl, sb), (el, eb))) = self.diff_sel_ordered() else { return };
            let Some(d) = &self.diff else { return };
            let mut text = String::new();
            for i in sl..=el {
                let line = &d.lines[i];
                let len = line.text.len();
                let a = if i == sl { sb.min(len) } else { 0 };
                let b = if i == el { eb.min(len) } else { len };
                if a < b {
                    text.push_str(&line.text[a..b]);
                }
                if i < el {
                    text.push_str("\r\n");
                }
            }
            copy_text(&text);
            return;
        }
        if let Some(path) = &self.diff_path {
            copy_text(path);
        }
    }

    fn select_all_diff(&mut self) {
        let Some(d) = &self.diff else { return };
        let Some(last) = d.lines.len().checked_sub(1) else { return };
        let end = (last, d.lines[last].text.len());
        self.diff_sel = Some(((0, 0), end));
        self.diff_anchor = Some((0, 0));
        self.invalidate();
    }

    /// Полный сброс поиска — при смене файла, очистке diff и загрузке новых
    /// данных. Панель закрывается, запрос и совпадения забываются.
    fn find_reset(&mut self) {
        self.find_open = false;
        self.find_query.clear();
        self.find_matches.clear();
        self.find_cur = 0;
        self.find_caret_pos = 0;
        self.find_anchor = None;
        self.find_scroll = 0;
        self.set_caret_timer(false);
    }

    /// Закрыть панель, сняв подсветку, но не очищая запрос.
    fn close_find(&mut self) {
        self.set_caret_timer(false);
        if !self.find_open && self.find_matches.is_empty() {
            return;
        }
        self.find_open = false;
        self.find_matches.clear();
        self.find_cur = 0;
        self.find_anchor = None;
        self.invalidate();
    }

    /// Ctrl+F: открыть панель или закрыть её. Работает только при открытом файле.
    fn toggle_find(&mut self) {
        if self.diff_path.is_none() {
            return;
        }
        if self.find_open {
            self.close_find();
            return;
        }
        self.find_open = true;
        self.find_anchor = None;
        // В пустом поле каретка слева; сохранённый запрос открываем с конца.
        self.find_caret_pos = self.find_query.len();
        self.set_caret_timer(true);
        self.find_query_changed();
    }

    /// Пересчитать совпадения по всем строкам diff (включая Hunk/Meta).
    /// Регистр не важен; байтовые индексы всегда берём из исходной строки.
    fn recompute_find(&mut self) {
        self.find_matches.clear();
        let query = self.find_query.clone();
        if query.is_empty() {
            return;
        }
        let Some(d) = &self.diff else { return };
        let lower_query = query.to_lowercase();
        if lower_query.is_empty() {
            return;
        }
        let mut found: Vec<(usize, usize, usize)> = Vec::new();
        for (i, line) in d.lines.iter().enumerate() {
            let text = &line.text;
            if text.is_empty() {
                continue;
            }
            let lower = text.to_lowercase();
            if lower.len() == text.len() {
                // Длины совпали — байтовые смещения можно переносить на оригинал,
                // но границы символов всё равно проверяем.
                let mut from = 0usize;
                while from < lower.len() {
                    let Some(p) = lower[from..].find(&lower_query) else { break };
                    let a = from + p;
                    let b = a + lower_query.len();
                    if text.is_char_boundary(a) && text.is_char_boundary(b) {
                        found.push((i, a, b));
                    }
                    let step = lower[a..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                    from = a + step.max(1);
                }
            } else {
                // `to_lowercase` изменил длину — ищем точное вхождение в оригинале.
                let mut from = 0usize;
                while from < text.len() {
                    let Some(p) = text[from..].find(&query) else { break };
                    let a = from + p;
                    let b = a + query.len();
                    found.push((i, a, b));
                    let step = text[a..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                    from = a + step.max(1);
                }
            }
        }
        self.find_matches = found;
    }

    /// Запрос изменился: совпадения пересчитаны, текущее — первое.
    fn find_query_changed(&mut self) {
        self.recompute_find();
        self.find_cur = 0;
        self.find_scroll_to_cur();
        self.invalidate();
    }

    /// Перейти к следующему/предыдущему совпадению по кругу.
    fn find_step(&mut self, forward: bool) {
        let n = self.find_matches.len();
        if n == 0 {
            return;
        }
        let cur = self.find_cur.min(n - 1);
        self.find_cur = if forward {
            (cur + 1) % n
        } else if cur == 0 {
            n - 1
        } else {
            cur - 1
        };
        self.find_scroll_to_cur();
        self.invalidate();
    }

    /// Прокрутить diff так, чтобы строка текущего совпадения была примерно
    /// по центру. Высоты строк к этому моменту уже измерены при отрисовке.
    fn find_scroll_to_cur(&mut self) {
        let Some(&(line, _, _)) = self.find_matches.get(self.find_cur) else { return };
        if line >= self.diff_heights.len() {
            return;
        }
        let body = self.geom().diff_body;
        if body.h <= 0 {
            return;
        }
        let off = self.diff_offsets.get(line).copied().unwrap_or(0) as f32;
        let h = self.diff_heights[line] as f32;
        let maxs = (self.diff_content_h() - body.h as f32).max(0.0);
        self.diff_scroll_target = (off + h * 0.5 - body.h as f32 * 0.5).clamp(0.0, maxs);
        self.diff_jump = false;
        self.start_scroll_anim();
    }

    /// Выделение в поле поиска: (начало, конец) в байтах запроса.
    fn find_sel_range(&self) -> Option<(usize, usize)> {
        let anchor = self.find_anchor?;
        let len = self.find_query.len();
        let a = anchor.min(len);
        let b = self.find_caret_pos.min(len);
        if a == b {
            None
        } else {
            Some((a.min(b), a.max(b)))
        }
    }

    /// Поставить каретку; `shift` расширяет выделение от прежней позиции.
    fn find_set_caret(&mut self, pos: usize, shift: bool) {
        let len = self.find_query.len();
        let pos = pos.min(len);
        if shift {
            if self.find_anchor.is_none() {
                self.find_anchor = Some(self.find_caret_pos.min(len));
            }
        } else {
            self.find_anchor = None;
        }
        self.find_caret_pos = pos;
        self.find_caret = true;
        self.invalidate();
    }

    /// Вставить текст вместо выделения (или в позицию каретки).
    fn find_replace(&mut self, text: &str) {
        let (a, b) = self
            .find_sel_range()
            .unwrap_or((self.find_caret_pos, self.find_caret_pos));
        let len = self.find_query.len();
        let a = a.min(len);
        let b = b.min(len);
        self.find_query.replace_range(a..b, text);
        self.find_caret_pos = a + text.len();
        self.find_anchor = None;
        self.find_caret = true;
        self.find_query_changed();
    }

    fn find_backspace(&mut self) {
        if self.find_sel_range().is_some() {
            self.find_replace("");
            return;
        }
        if self.find_caret_pos == 0 {
            return;
        }
        let prev = self.find_query[..self.find_caret_pos]
            .chars()
            .next_back()
            .map(|c| self.find_caret_pos - c.len_utf8())
            .unwrap_or(0);
        self.find_query.replace_range(prev..self.find_caret_pos, "");
        self.find_caret_pos = prev;
        self.find_anchor = None;
        self.find_caret = true;
        self.find_query_changed();
    }

    fn find_delete_forward(&mut self) {
        if self.find_sel_range().is_some() {
            self.find_replace("");
            return;
        }
        let len = self.find_query.len();
        if self.find_caret_pos >= len {
            return;
        }
        let next = self.find_query[self.find_caret_pos..]
            .chars()
            .next()
            .map(|c| self.find_caret_pos + c.len_utf8())
            .unwrap_or(len);
        self.find_query.replace_range(self.find_caret_pos..next, "");
        self.find_anchor = None;
        self.find_caret = true;
        self.find_query_changed();
    }

    fn find_word_left(&self, mut pos: usize) -> usize {
        let q = &self.find_query;
        while pos > 0 {
            let c = q[..pos].chars().next_back().unwrap();
            if !is_word_char(c) {
                break;
            }
            pos -= c.len_utf8();
        }
        while pos > 0 {
            let c = q[..pos].chars().next_back().unwrap();
            if is_word_char(c) {
                break;
            }
            pos -= c.len_utf8();
        }
        pos
    }

    fn find_word_right(&self, mut pos: usize) -> usize {
        let q = &self.find_query;
        let len = q.len();
        while pos < len {
            let c = q[pos..].chars().next().unwrap();
            if !is_word_char(c) {
                break;
            }
            pos += c.len_utf8();
        }
        while pos < len {
            let c = q[pos..].chars().next().unwrap();
            if is_word_char(c) {
                break;
            }
            pos += c.len_utf8();
        }
        pos
    }

    fn find_prev_char(&self, pos: usize) -> usize {
        let pos = pos.min(self.find_query.len());
        self.find_query[..pos]
            .chars()
            .next_back()
            .map(|c| pos - c.len_utf8())
            .unwrap_or(0)
    }

    fn find_next_char(&self, pos: usize) -> usize {
        let len = self.find_query.len();
        let pos = pos.min(len);
        self.find_query[pos..]
            .chars()
            .next()
            .map(|c| pos + c.len_utf8())
            .unwrap_or(len)
    }

    fn find_select_all(&mut self) {
        self.find_anchor = Some(0);
        self.find_caret_pos = self.find_query.len();
        self.find_caret = true;
        self.invalidate();
    }

    fn find_copy(&self) {
        if let Some((a, b)) = self.find_sel_range() {
            copy_text(&self.find_query[a..b]);
        }
    }

    fn find_cut(&mut self) {
        if self.find_sel_range().is_some() {
            self.find_copy();
            self.find_replace("");
        }
    }

    fn find_paste(&mut self) {
        if let Some(text) = clipboard_text() {
            let one_line: String = text
                .chars()
                .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
                .collect();
            if !one_line.is_empty() {
                self.find_replace(&one_line);
            }
        }
    }

    /// Байтовая позиция в запросе по координате X внутри поля поиска.
    fn find_pos_from_x(&self, x: i32) -> usize {
        let inner = self.find_inner;
        let len = self.find_query.len();
        if inner.w <= 0 {
            return self.find_caret_pos.min(len);
        }
        let cw = self.diff_cw.max(1);
        let local = (x - inner.x + self.find_scroll).max(0);
        let cells = local / cw;
        byte_at_cells(&self.find_query, 0, len, cells)
    }

    pub fn on_key(&mut self, vk: usize) {
        if self.menu.is_some() {
            if vk == VK_ESCAPE {
                self.menu = None;
                self.invalidate();
            }
            return;
        }
        let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
        // Ctrl+F — панель поиска (только когда файл действительно открыт).
        if vk == VK_F && ctrl {
            self.toggle_find();
            return;
        }
        if self.find_open {
            // Пока открыт поиск, клавиатура работает с его текстом: каретка,
            // выделение (Shift+Home/End/стрелки) и стандартные Ctrl-комбинации.
            if ctrl {
                match vk {
                    VK_A => {
                        self.find_select_all();
                        return;
                    }
                    VK_C => {
                        self.find_copy();
                        return;
                    }
                    VK_X => {
                        self.find_cut();
                        return;
                    }
                    VK_V => {
                        self.find_paste();
                        return;
                    }
                    VK_LEFT => {
                        let p = self.find_word_left(self.find_caret_pos);
                        self.find_set_caret(p, shift);
                        return;
                    }
                    VK_RIGHT => {
                        let p = self.find_word_right(self.find_caret_pos);
                        self.find_set_caret(p, shift);
                        return;
                    }
                    _ => {}
                }
            }
            match vk {
                VK_ESCAPE => self.close_find(),
                VK_RETURN | VK_F3 => self.find_step(!shift),
                VK_HOME => self.find_set_caret(0, shift),
                VK_END => {
                    let len = self.find_query.len();
                    self.find_set_caret(len, shift);
                }
                VK_LEFT => {
                    let pos = if !shift {
                        if let Some((a, _)) = self.find_sel_range() {
                            a
                        } else {
                            self.find_prev_char(self.find_caret_pos)
                        }
                    } else {
                        self.find_prev_char(self.find_caret_pos)
                    };
                    self.find_set_caret(pos, shift);
                }
                VK_RIGHT => {
                    let pos = if !shift {
                        if let Some((_, b)) = self.find_sel_range() {
                            b
                        } else {
                            self.find_next_char(self.find_caret_pos)
                        }
                    } else {
                        self.find_next_char(self.find_caret_pos)
                    };
                    self.find_set_caret(pos, shift);
                }
                VK_DELETE => self.find_delete_forward(),
                _ => {}
            }
            return;
        }
        // Ctrl+C — копировать выделение diff, иначе путь открытого файла.
        if vk == VK_C && ctrl {
            self.copy_diff_selection();
            return;
        }
        // Картинки: зум и покадровое управление с клавиатуры.
        if self.diff_img.is_some() && !ctrl {
            match vk {
                VK_OEM_PLUS | VK_ADD => {
                    self.image_zoom_step(IMG_ZOOM_STEP);
                    return;
                }
                VK_OEM_MINUS | VK_SUBTRACT => {
                    self.image_zoom_step(1.0 / IMG_ZOOM_STEP);
                    return;
                }
                VK_0 | VK_NUMPAD0 => {
                    self.image_zoom_reset();
                    return;
                }
                VK_SPACE => {
                    self.image_toggle_pause();
                    return;
                }
                VK_OEM_COMMA | VK_OEM_4 => {
                    self.image_step_frame(-1);
                    return;
                }
                VK_OEM_PERIOD | VK_OEM_6 => {
                    self.image_step_frame(1);
                    return;
                }
                _ => {}
            }
        }
        let n = self.commits.len();
        match vk {
            VK_F5 => self.reload(),
            VK_ESCAPE => {
                // Сначала снимаем выделение, только потом закрываем diff.
                if self.diff_sel.is_some() || self.diff_anchor.is_some() {
                    self.diff_sel = None;
                    self.diff_anchor = None;
                    self.invalidate();
                } else {
                    self.clear_diff();
                }
            }
            VK_DOWN => self.nav_down(),
            VK_UP => self.nav_up(),
            VK_TAB => self.nav_tab(shift),
            VK_RETURN => self.open_focused_file(),
            VK_NEXT => {
                let page = (self.ch / self.row_h() as i32).max(1) as usize;
                if n > 0 {
                    self.select((self.sel + page).min(n - 1));
                }
            }
            VK_PRIOR => {
                let page = (self.ch / self.row_h() as i32).max(1) as usize;
                self.select(self.sel.saturating_sub(page));
            }
            VK_HOME => {
                if n > 0 {
                    self.select(0);
                }
            }
            VK_END => {
                if n > 0 {
                    self.select(n - 1);
                }
            }
            _ => {}
        }
    }

    /// WM_CHAR: ввод запроса, пока открыта панель поиска. Вне поиска символы
    /// игнорируются — окно не имеет других текстовых полей.
    pub fn on_char(&mut self, ch: u16) {
        if !self.find_open {
            return;
        }
        // Любой ввод снова показывает каретку, не дожидаясь такта таймера.
        self.find_caret = true;
        if ch == 0x08 {
            self.find_backspace();
            return;
        }
        if ch < 0x20 || ch == 0x7F {
            return;
        }
        // Суррогатные единицы не собираем: ввод идёт по одному UTF-16 символу.
        if let Some(c) = char::from_u32(ch as u32) {
            let mut buf = [0u8; 4];
            self.find_replace(c.encode_utf8(&mut buf));
        }
    }

    pub fn cursor_kind(&self) -> usize {
        match self.hover {
            Hover::SplitDiff => IDC_SIZEWE,
            Hover::BtnOpen
            | Hover::BtnRefresh
            | Hover::BtnSettings
            | Hover::BtnMin
            | Hover::BtnMax
            | Hover::BtnClose
            | Hover::BtnDiffClose
            | Hover::BtnDiffWrap
            | Hover::BtnImgZoomOut
            | Hover::BtnImgZoomIn
            | Hover::BtnImgReset
            | Hover::BtnImgPrev
            | Hover::BtnImgPlay
            | Hover::BtnImgNext
            | Hover::BtnFindClose
            | Hover::FindPrev
            | Hover::FindNext
            | Hover::EmptyOpen
            | Hover::FileRow(_)
            | Hover::MiniDiff
            | Hover::ImgPan
            | Hover::Row(_) => IDC_HAND,
            _ => IDC_ARROW,
        }
    }

    /// Можно ли тащить окно за эту точку (WM_NCHITTEST → HTCAPTION).
    pub fn header_caption(&self, x: i32, y: i32) -> bool {
        if self.ch <= 0 {
            return false;
        }
        let g = self.geom();
        if y < 0 || y >= g.header.h {
            return false;
        }
        !matches!(
            self.hit_test(x, y),
            Hover::BtnOpen
                | Hover::BtnRefresh
                | Hover::BtnSettings
                | Hover::BtnMin
                | Hover::BtnMax
                | Hover::BtnClose
        )
    }

    /// Контекстное меню по правому клику (координаты клиентские).
    /// `false` — точка на кастомной шапке, там решает DefWindowProc.
    pub fn on_context_menu(&mut self, x: i32, y: i32) -> bool {
        self.clear_tooltip();
        if x < 0 || y < 0 || x >= self.cw || y >= self.ch {
            return false;
        }
        let g = self.geom();
        if y < g.header.h || self.drag.is_some() {
            return false;
        }
        if self.repo.is_none() {
            return true;
        }

        let hit = self.hit_test(x, y);
        let mut items: Vec<MenuItem> = Vec::new();
        let mut row = None;
        let mut file = None;
        if g.diff.contains(x, y) {
            items.push(MenuItem {
                id: CTX_COPY,
                label: "Копировать".into(),
                enabled: self.diff_sel_nonempty(),
            });
            items.push(MenuItem { id: 0, label: String::new(), enabled: false });
            items.push(MenuItem {
                id: CTX_SELECT_ALL,
                label: "Выделить всё".into(),
                enabled: self.diff.as_ref().is_some_and(|d| !d.lines.is_empty()),
            });
        } else if let Hover::Row(i) = hit {
            row = Some(i);
            items.push(MenuItem {
                id: CTX_COMMIT_ID,
                label: "Копировать ID коммита".into(),
                enabled: true,
            });
            items.push(MenuItem {
                id: CTX_COMMIT_MSG,
                label: "Копировать сообщение".into(),
                enabled: true,
            });
        } else if let Hover::FileRow(i) = hit {
            file = Some(i);
            items.push(MenuItem {
                id: CTX_FILE_PATH,
                label: "Копировать путь файла".into(),
                enabled: true,
            });
        } else {
            return true;
        }

        self.menu = Some(MenuState {
            x,
            y,
            items,
            rect: Rect::new(x, y, 0, 0),
            rows: Vec::new(),
            hot: None,
            row,
            file,
            settings: false,
        });
        self.invalidate();
        true
    }

    /// Меню настроек у шестерёнки: плавная прокрутка и сброс к значениям
    /// по умолчанию. Отдельные переключатели (перенос, подсветка, миникарта)
    /// живут в шапке diff или только в `settings.txt`.
    fn open_settings_menu(&mut self, x: i32, y: i32) {
        let items = vec![
            MenuItem {
                id: CTX_SET_ANIMATIONS,
                label: format!(
                    "Анимации интерфейса: {}",
                    if self.animations { "вкл" } else { "выкл" }
                ),
                enabled: true,
            },
            MenuItem { id: 0, label: String::new(), enabled: false },
            MenuItem {
                id: CTX_SET_DEFAULTS,
                label: "Настройки по умолчанию".into(),
                enabled: true,
            },
        ];
        self.menu = Some(MenuState {
            x,
            y,
            items,
            rect: Rect::new(x, y, 0, 0),
            rows: Vec::new(),
            hot: None,
            row: None,
            file: None,
            settings: true,
        });
        self.invalidate();
    }

    /// Клик при открытом меню: попадание в пункт выполняет команду, любой
    /// другой клик просто закрывает меню.
    fn menu_click(&mut self, x: i32, y: i32) {
        let Some(m) = self.menu.take() else { return };
        if m.rect.contains(x, y) {
            for (idx, item) in m.items.iter().enumerate() {
                let inside = m.rows.get(idx).is_some_and(|r| r.contains(x, y));
                if item.id != 0 && inside {
                    if item.enabled {
                        self.run_menu_cmd(item.id, m.row, m.file);
                    }
                    break;
                }
            }
        }
        self.invalidate();
    }

    fn run_menu_cmd(&mut self, id: u32, row: Option<usize>, file: Option<usize>) {
        match id {
            CTX_COPY => self.copy_diff_selection(),
            CTX_SELECT_ALL => self.select_all_diff(),
            CTX_COMMIT_ID => {
                if let Some(hash) = row.and_then(|i| self.commits.get(i)).map(|c| c.hash.clone()) {
                    copy_text(&hash);
                }
            }
            CTX_COMMIT_MSG => {
                if let Some(msg) = row
                    .and_then(|i| self.commits.get(i))
                    .map(|c| c.subject.clone())
                {
                    copy_text(&msg);
                }
            }
            CTX_FILE_PATH => {
                if let Some(path) = file
                    .and_then(|i| self.detail.as_ref().and_then(|d| d.files.get(i)))
                    .map(|f| f.path.clone())
                {
                    copy_text(&path);
                }
            }
            CTX_SET_ANIMATIONS => {
                self.animations = !self.animations;
                if self.animations {
                    if self.find_open {
                        self.set_caret_timer(true);
                    }
                } else {
                    // Выключили — встаём в цель без хвоста анимации, а каретка
                    // перестаёт мигать и просто остаётся видимой.
                    self.stop_scroll_anim();
                    self.set_caret_timer(false);
                }
                self.save_settings();
                self.invalidate();
            }
            CTX_SET_DEFAULTS => {
                let d = util::Settings::default();
                self.wrap = d.wrap;
                self.syntax = d.syntax;
                self.minimap = d.minimap;
                self.show_tooltips = d.tooltips;
                self.animations = d.animations;
                if !self.animations {
                    self.stop_scroll_anim();
                }
                if self.find_open {
                    self.set_caret_timer(self.animations);
                }
                self.diff_w = 0.0;
                self.diff_hscroll = 0;
                self.clear_tooltip();
                self.save_settings();
                self.invalidate();
            }
            _ => {}
        }
    }

    /// Собственное меню: тёмный фон, скругление и подсветка пункта — в стиле
    /// остального интерфейса. Размеры считаются здесь же и кешируются для
    /// попаданий мышью.
    fn draw_menu(&mut self, p: &mut Painter) {
        if self.menu.is_none() {
            return;
        }
        let pad = self.s(12.0);
        let item_h = self.s(28.0);
        let sep_h = self.s(9.0);
        let radius = self.s(6.0) as f32;
        let edge = self.s(4.0);
        let shadow_off = self.s(3.0);
        let inner_pad = self.s(4.0);
        let inner_w = self.s(8.0);
        let hot_radius = self.s(4.0) as f32;
        let cw = self.cw;
        let ch = self.ch;
        let font = self.fonts.ui;
        let min_w = self.s(80.0);
        let top_pad = self.s(6.0);
        let base_w = self.s(140.0);
        let base_h = self.s(12.0);

        let Some(m) = self.menu.as_mut() else { return };
        let mut w = base_w;
        let mut h = base_h;
        for item in &m.items {
            if item.id != 0 {
                w = w.max(p.text_width(&item.label, font) + pad * 2);
            }
            h += if item.id == 0 { sep_h } else { item_h };
        }
        let w = w.min((cw - edge * 2).max(min_w));
        let x = m.x.min(cw - w - edge).max(edge);
        let y = m.y.min(ch - h - edge).max(edge);
        m.rect = Rect::new(x, y, w, h);
        m.rows.clear();
        let mut cy = y + top_pad;
        for item in &m.items {
            let rh = if item.id == 0 { sep_h } else { item_h };
            m.rows.push(Rect::new(x, cy, w, rh));
            cy += rh;
        }

        p.round(
            Rect::new(x + shadow_off, y + shadow_off, w, h),
            radius,
            0x50000000,
        );
        p.round(m.rect, radius, PANEL_TOP);
        p.round_stroke(m.rect, radius, 1.0, LINE);

        for (idx, item) in m.items.iter().enumerate() {
            let Some(r) = m.rows.get(idx).copied() else { continue };
            if item.id == 0 {
                p.fill(
                    Rect::new(r.x + pad, r.y + r.h / 2, (r.w - pad * 2).max(0), 1),
                    LINE_SOFT,
                );
                continue;
            }
            if m.hot == Some(idx) && item.enabled {
                p.round(
                    Rect::new(r.x + inner_pad, r.y + 1, (r.w - inner_w).max(0), r.h - 2),
                    hot_radius,
                    BTN_HOVER,
                );
            }
            p.text(
                &item.label,
                Rect::new(r.x + pad, r.y, (r.w - pad * 2).max(0), r.h),
                if item.enabled { TEXT } else { TEXT_FAINT },
                font,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    }

    pub fn open_folder_dialog(&mut self) {
        let title = to_wide("Папка с git-репозиторием");
        let mut buf = [0u16; 260];
        let mut bi = BROWSEINFOW {
            hwndOwner: self.hwnd,
            pidlRoot: std::ptr::null_mut(),
            pszDisplayName: buf.as_mut_ptr(),
            lpszTitle: title.as_ptr(),
            ulFlags: 0x1 | 0x10 | 0x40,
            lpfn: std::ptr::null_mut(),
            lParam: 0,
            iImage: 0,
        };
        unsafe {
            let pidl = SHBrowseForFolderW(&mut bi);
            if pidl.is_null() {
                return;
            }
            let mut path = [0u16; 260];
            let ok = SHGetPathFromIDListW(pidl as *const c_void, path.as_mut_ptr());
            CoTaskMemFree(pidl);
            if ok != 0 {
                let len = path.iter().position(|&c| c == 0).unwrap_or(0);
                let s = String::from_utf16_lossy(&path[..len]);
                if !s.is_empty() {
                    self.open_repo(s);
                }
            }
        }
    }

    pub fn on_drop(&mut self, drop: HDROP) {
        let mut buf = [0u16; 1024];
        let n = unsafe { DragQueryFileW(drop, 0, buf.as_mut_ptr(), buf.len() as u32) };
        unsafe {
            DragFinish(drop);
        }
        if n > 0 {
            let s = String::from_utf16_lossy(&buf[..n as usize]);
            if !s.is_empty() {
                self.open_repo(s);
            }
        }
    }

    pub fn shutdown(&mut self) {
        self.destroy_backbuffer();
        unsafe {
            for f in [
                self.fonts.ui,
                self.fonts.small,
                self.fonts.bold,
                self.fonts.title,
                self.fonts.h1,
                self.fonts.mono_small,
            ] {
                if !f.is_null() {
                    DeleteObject(HGDIOBJ(f.0));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Подсветка: цвета и раскладка строк
// ---------------------------------------------------------------------------

fn syn_color(syn: Syn) -> u32 {
    match syn {
        Syn::Plain => TEXT_DIM,
        Syn::Keyword => SYN_KEYWORD,
        Syn::Type => SYN_TYPE,
        Syn::String => SYN_STRING,
        Syn::Number => SYN_NUMBER,
        Syn::Comment => SYN_COMMENT,
        Syn::Func => SYN_FUNC,
        Syn::Attr => SYN_ATTR,
        Syn::Tag => SYN_TAG,
        Syn::Operator => SYN_OPERATOR,
        Syn::Var => SYN_VAR,
    }
}

fn draw_chevron(p: &mut Painter, r: Rect, up: bool, color: u32, u: i32) {
    let cx = (r.x + r.w / 2) as f32;
    let cy = (r.y + r.h / 2) as f32;
    let w = (u * 3) as f32;
    let h = (u * 2) as f32;
    let dy = if up { 1.0 } else { -1.0 };
    p.line(cx - w, cy + h * 0.5 * dy, cx, cy - h * 0.5 * dy, 1.4, color);
    p.line(cx, cy - h * 0.5 * dy, cx + w, cy + h * 0.5 * dy, 1.4, color);
}

/// Шестерёнка для меню настроек: диск с отверстием и восемь зубцов. Отверстие
/// закрашивается цветом фона кнопки, поэтому значок работает и на подсветке.
fn draw_gear(p: &mut Painter, cx: i32, cy: i32, r: i32, color: u32, bg: u32) {
    if r < 3 {
        return;
    }
    let r = r as f32;
    let inner = r * 0.64;
    let tooth = (r * 0.34).max(1.5);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        p.line(
            cx as f32 + a.cos() * inner,
            cy as f32 + a.sin() * inner,
            cx as f32 + a.cos() * r,
            cy as f32 + a.sin() * r,
            tooth,
            color,
        );
    }
    p.circle(cx as f32, cy as f32, inner * 0.94, color);
    p.circle(cx as f32, cy as f32, (inner * 0.42).max(1.2), bg);
}

/// Нарисовать фрагменты строки, осветляя выбранные символы: в редакторах
/// выделенный текст всегда контрастнее обычного.
#[allow(clippy::too_many_arguments)]
fn draw_runs_selected<F>(
    p: &mut Painter,
    text: &str,
    runs: &[DiffRun],
    text_x: i32,
    line_y: i32,
    text_w: i32,
    line_h: i32,
    cw: i32,
    hx: i32,
    sel: Option<(usize, usize)>,
    color_of: F,
    font: HFONT,
) where
    F: Fn(&DiffRun) -> u32,
{
    for run in runs {
        let rs = (run.start as usize).min(text.len());
        let re = (run.end as usize).min(text.len());
        if rs >= re {
            continue;
        }
        let color = color_of(run);
        let Some((a, b)) = sel.filter(|&(a, b)| a < b && b > rs && a < re) else {
            draw_run(p, text, run, text_x, line_y, text_w, line_h, color, font, cw, hx);
            continue;
        };
        let a = a.max(rs);
        let b = b.min(re);
        if rs < a {
            let sub = DiffRun { start: rs as u32, end: a as u32, syn: run.syn, x: run.x, y: run.y };
            draw_run(p, text, &sub, text_x, line_y, text_w, line_h, color, font, cw, hx);
        }
        let sub = DiffRun {
            start: a as u32,
            end: b as u32,
            syn: run.syn,
            x: run.x + cells_width(&text[rs..a], cw),
            y: run.y,
        };
        let bright = mix(color, 0xFFFF_FFFF, 0.6);
        draw_run(p, text, &sub, text_x, line_y, text_w, line_h, bright, font, cw, hx);
        if b < re {
            let sub = DiffRun {
                start: b as u32,
                end: re as u32,
                syn: run.syn,
                x: run.x + cells_width(&text[rs..b], cw),
                y: run.y,
            };
            draw_run(p, text, &sub, text_x, line_y, text_w, line_h, color, font, cw, hx);
        }
    }
}

fn draw_run(
    p: &mut Painter,
    text: &str,
    run: &DiffRun,
    text_x: i32,
    line_y: i32,
    text_w: i32,
    line_h: i32,
    color: u32,
    font: HFONT,
    cw: i32,
    hx: i32,
) {
    let mut a = (run.start as usize).min(text.len());
    let b = (run.end as usize).min(text.len());
    if a >= b {
        return;
    }
    let mut x = text_x + run.x - hx;
    let y = line_y + run.y;
    // При горизонтальной прокрутке отбрасываем символы, ушедшие левее
    // текстовой области: иначе они заезжали бы под номера строк.
    while a < b && x < text_x {
        let c = text[a..].chars().next().unwrap();
        x += char_cells(c) * cw;
        a += c.len_utf8();
    }
    if a >= b {
        return;
    }
    let w = text_x + text_w - x;
    if w <= 0 {
        return;
    }
    let raw = &text[a..b];
    // Табы раскрываем сами: иначе GDI считает их позиции иначе, чем раскладка.
    if raw.contains('\t') {
        let expanded = raw.replace('\t', "    ");
        p.text_at(&expanded, x, y, w, line_h, color, font);
    } else {
        p.text_at(raw, x, y, w, line_h, color, font);
    }
}

fn is_space(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Ширина символа в «клетках» моноширинного шрифта.
fn char_cells(c: char) -> i32 {
    let u = c as u32;
    if c == '\t' {
        return 4;
    }
    if c.is_ascii() {
        return 1;
    }
    // Комбинирующие и нулевой ширины.
    if matches!(
        u,
        0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0x200B..=0x200F
            | 0xFEFF
    ) {
        return 0;
    }
    if (0x1100..=0x115F).contains(&u)
        || (0x2E80..=0xA4CF).contains(&u)
        || (0xAC00..=0xD7A3).contains(&u)
        || (0xF900..=0xFAFF).contains(&u)
        || (0xFE30..=0xFE4F).contains(&u)
        || (0xFF00..=0xFF60).contains(&u)
        || (0xFFE0..=0xFFE6).contains(&u)
        || (0x1F300..=0x1FAFF).contains(&u)
        || (0x20000..=0x3FFFD).contains(&u)
    {
        2
    } else {
        1
    }
}

fn cells_width(s: &str, cw: i32) -> i32 {
    s.chars().map(|c| char_cells(c) * cw).sum()
}

/// Байтовое смещение в `text[from..to]` по номеру клетки (для попадания мышью).
fn byte_at_cells(text: &str, from: usize, to: usize, cells: i32) -> usize {
    let mut acc = 0i32;
    let mut idx = from;
    while idx < to && acc < cells {
        let Some(c) = text[idx..].chars().next() else { break };
        acc += char_cells(c);
        idx += c.len_utf8();
    }
    idx
}

/// Разложить строку diff на окрашенные фрагменты с переносом по словам.
/// Возвращает число визуальных строк.
fn wrap_diff_line(
    text: &str,
    spans: &[highlight::Span],
    max_w: i32,
    line_h: i32,
    cw: i32,
    out: &mut Vec<DiffRun>,
) -> i32 {
    let len = text.len();
    if len == 0 {
        return 1;
    }
    let max_w = max_w.max(cw);
    let b = text.as_bytes();

    // Кусочки, покрывающие строку целиком; промежутки — обычный текст.
    let mut pieces: Vec<(usize, usize, Syn)> = Vec::with_capacity(spans.len() + 1);
    let mut cur = 0usize;
    for sp in spans {
        let s = (sp.start as usize).min(len);
        let e = (sp.end as usize).min(len);
        if e <= s || s < cur {
            continue;
        }
        if s > cur {
            pieces.push((cur, s, Syn::Plain));
        }
        pieces.push((s, e, sp.syn));
        cur = e;
    }
    if cur < len {
        pieces.push((cur, len, Syn::Plain));
    }
    if pieces.is_empty() {
        return 1;
    }

    let mut x = 0i32;
    let mut y = 0i32;
    let mut wraps = 1i32;
    let mut pi = 0usize;
    let mut u = 0usize;

    while u < len {
        let unit_start = u;
        let mut j = u;
        if is_space(b[j]) {
            while j < len && is_space(b[j]) {
                j += 1;
            }
        } else {
            while j < len && !is_space(b[j]) {
                j += 1;
            }
            while j < len && is_space(b[j]) {
                j += 1;
            }
        }
        let unit_end = j;
        u = j;

        let mut content_end = unit_end;
        while content_end > unit_start && is_space(b[content_end - 1]) {
            content_end -= 1;
        }
        // Единица из одних пробелов: только сдвигаем курсор.
        if content_end == unit_start {
            let w = cells_width(&text[unit_start..unit_end], cw);
            if x < max_w {
                out.push(DiffRun {
                    start: unit_start as u32,
                    end: unit_end as u32,
                    syn: Syn::Plain,
                    x,
                    y,
                });
            }
            x += w;
            continue;
        }

        let uw = cells_width(&text[unit_start..content_end], cw);
        if x > 0 && x + uw > max_w {
            x = 0;
            y += line_h;
            wraps += 1;
        }

        let mut pos = unit_start;
        while pos < content_end {
            while pi < pieces.len() && pieces[pi].1 <= pos {
                pi += 1;
            }
            if pi >= pieces.len() {
                break;
            }
            let seg_end = pieces[pi].1.min(content_end);
            if seg_end <= pos {
                pi += 1;
                continue;
            }
            let syn = pieces[pi].2;
            let mut k = pos;
            while k < seg_end {
                let ch = text[k..].chars().next().unwrap();
                let ch_w = char_cells(ch) * cw;
                if x > 0 && x + ch_w > max_w {
                    x = 0;
                    y += line_h;
                    wraps += 1;
                }
                // Непрерывный кусок того же цвета на одной визуальной строке.
                let run_start = k;
                let run_x = x;
                let mut kk = k;
                let mut xx = x;
                while kk < seg_end {
                    let c2 = text[kk..].chars().next().unwrap();
                    let w2 = char_cells(c2) * cw;
                    if xx > 0 && xx + w2 > max_w {
                        break;
                    }
                    xx += w2;
                    kk += c2.len_utf8();
                }
                if kk == run_start {
                    kk = run_start + ch.len_utf8();
                    xx = x + ch_w;
                }
                out.push(DiffRun {
                    start: run_start as u32,
                    end: kk as u32,
                    syn,
                    x: run_x,
                    y,
                });
                x = xx;
                k = kk;
            }
            pos = seg_end;
            if pos < content_end && x >= max_w {
                x = 0;
                y += line_h;
                wraps += 1;
            }
        }

        // Хвостовые пробелы не переносим: они невидимы, но разделяют слова.
        if content_end < unit_end {
            let w = cells_width(&text[content_end..unit_end], cw);
            if x < max_w {
                out.push(DiffRun {
                    start: content_end as u32,
                    end: unit_end as u32,
                    syn: Syn::Plain,
                    x,
                    y,
                });
                x += w;
            }
        }
    }

    wraps
}

// ---------------------------------------------------------------------------
// Пословный diff внутри пар `−`/`+`
// ---------------------------------------------------------------------------

/// Найти изменённые фрагменты для пар удалённая/добавленная строка.
/// Возвращает плоский список диапазонов и диапазоны по строкам diff.
fn inline_marks(lines: &[git::DiffLine]) -> (Vec<(u32, u32)>, Vec<(u32, u32)>) {
    let mut marks: Vec<(u32, u32)> = Vec::new();
    let mut per_line = vec![(0u32, 0u32); lines.len()];
    let mut i = 0;
    while i < lines.len() {
        if lines[i].kind != DiffKind::Del {
            i += 1;
            continue;
        }
        let d0 = i;
        while i < lines.len() && lines[i].kind == DiffKind::Del {
            i += 1;
        }
        let d1 = i;
        let a0 = i;
        while i < lines.len() && lines[i].kind == DiffKind::Add {
            i += 1;
        }
        let a1 = i;
        let pairs = (d1 - d0).min(a1 - a0);
        for k in 0..pairs {
            let (ra, rb) = line_changes(&lines[d0 + k].text, &lines[a0 + k].text);
            push_marks(&mut marks, &mut per_line, d0 + k, ra);
            push_marks(&mut marks, &mut per_line, a0 + k, rb);
        }
    }
    (marks, per_line)
}

fn push_marks(
    marks: &mut Vec<(u32, u32)>,
    per_line: &mut [(u32, u32)],
    line: usize,
    ranges: Vec<(u32, u32)>,
) {
    if ranges.is_empty() {
        return;
    }
    let start = marks.len() as u32;
    let count = ranges.len() as u32;
    marks.extend(ranges);
    per_line[line] = (start, count);
}

/// Непробельные «слова» строки.
fn tokens(text: &str) -> Vec<(u32, u32)> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && matches!(b[i], b' ' | b'\t') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let start = i;
        while i < b.len() && !matches!(b[i], b' ' | b'\t') {
            i += 1;
        }
        out.push((start as u32, i as u32));
    }
    out
}

fn token_eq(a: &str, ta: (u32, u32), b: &str, tb: (u32, u32)) -> bool {
    a[ta.0 as usize..ta.1 as usize] == b[tb.0 as usize..tb.1 as usize]
}

/// Изменённые диапазоны в двух строках: общий префикс/суффикс плюс LCS по
/// средним словам. Для очень длинных строк LCS пропускается.
fn line_changes(a: &str, b: &str) -> (Vec<(u32, u32)>, Vec<(u32, u32)>) {
    let ta = tokens(a);
    let tb = tokens(b);
    if ta.is_empty() && tb.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let mut prefix = 0;
    while prefix < ta.len() && prefix < tb.len() && token_eq(a, ta[prefix], b, tb[prefix]) {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < ta.len().saturating_sub(prefix)
        && suffix < tb.len().saturating_sub(prefix)
        && token_eq(a, ta[ta.len() - 1 - suffix], b, tb[tb.len() - 1 - suffix])
    {
        suffix += 1;
    }

    let ma = &ta[prefix..ta.len() - suffix];
    let mb = &tb[prefix..tb.len() - suffix];
    let (ca, cb) = lcs_changed(a, ma, b, mb);
    let ra = changed_ranges(a, ma, &ca);
    let rb = changed_ranges(b, mb, &cb);
    refine_changed(a, ra, b, rb)
}

/// Сузить изменённые фрагменты до реально различающихся символов: в паре
/// `{}`/`{:.2}` подсветится только `}` и `:.2`, а не общие кавычки и запятая.
fn refine_changed(
    a: &str,
    mut ra: Vec<(u32, u32)>,
    b: &str,
    mut rb: Vec<(u32, u32)>,
) -> (Vec<(u32, u32)>, Vec<(u32, u32)>) {
    if ra.len() != rb.len() {
        return (ra, rb);
    }
    let mut na = Vec::with_capacity(ra.len());
    let mut nb = Vec::with_capacity(rb.len());
    for i in 0..ra.len() {
        let (as_, ae) = ra[i];
        let (bs, be) = rb[i];
        let x: Vec<char> = a[as_ as usize..ae as usize].chars().collect();
        let y: Vec<char> = b[bs as usize..be as usize].chars().collect();
        let mut p = 0;
        while p < x.len() && p < y.len() && x[p] == y[p] {
            p += 1;
        }
        let mut s = 0;
        while s < x.len().saturating_sub(p)
            && s < y.len().saturating_sub(p)
            && x[x.len() - 1 - s] == y[y.len() - 1 - s]
        {
            s += 1;
        }
        let a_start = as_ as usize + x[..p].iter().map(|c| c.len_utf8()).sum::<usize>();
        let a_end = ae as usize
            - x[x.len().saturating_sub(s)..]
                .iter()
                .map(|c| c.len_utf8())
                .sum::<usize>();
        let b_start = bs as usize + y[..p].iter().map(|c| c.len_utf8()).sum::<usize>();
        let b_end = be as usize
            - y[y.len().saturating_sub(s)..]
                .iter()
                .map(|c| c.len_utf8())
                .sum::<usize>();
        if a_start < a_end {
            na.push((a_start as u32, a_end as u32));
        }
        if b_start < b_end {
            nb.push((b_start as u32, b_end as u32));
        }
    }
    ra = na;
    rb = nb;
    (ra, rb)
}

fn lcs_changed(
    a: &str,
    ta: &[(u32, u32)],
    b: &str,
    tb: &[(u32, u32)],
) -> (Vec<bool>, Vec<bool>) {
    let n = ta.len();
    let m = tb.len();
    let mut ca = vec![false; n];
    let mut cb = vec![false; m];
    if n == 0 || m == 0 {
        return (ca, cb);
    }
    // Совсем длинные строки не тянем: подсветим весь средний кусок.
    if n.saturating_mul(m) > 40_000 {
        return (ca, cb);
    }

    let w = m + 1;
    let mut dp = vec![0u16; (n + 1) * w];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * w + j] = if token_eq(a, ta[i], b, tb[j]) {
                dp[(i + 1) * w + (j + 1)] + 1
            } else {
                dp[(i + 1) * w + j].max(dp[i * w + j + 1])
            };
        }
    }

    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if token_eq(a, ta[i], b, tb[j]) {
            ca[i] = true;
            cb[j] = true;
            i += 1;
            j += 1;
        } else if dp[(i + 1) * w + j] >= dp[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    (ca, cb)
}

/// Собрать диапазоны изменённых слов, склеивая соседние через пробелы.
fn changed_ranges(text: &str, toks: &[(u32, u32)], matched: &[bool]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (i, &(s, e)) in toks.iter().enumerate() {
        if matched[i] {
            continue;
        }
        if let Some(last) = out.last_mut() {
            let gap = &text[last.1 as usize..s as usize];
            if gap.chars().all(|c| c == ' ' || c == '\t') {
                last.1 = e;
                continue;
            }
        }
        out.push((s, e));
    }
    out
}


