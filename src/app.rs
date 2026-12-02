//! Приложение: состояние, отрисовка, ввод.

use crate::gdi::*;
use crate::git::{self, ChipKind, Commit, DiffKind, RefKind};
use crate::graph;
use crate::theme::*;
use crate::util;
use crate::win32::*;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc::{Receiver, Sender};
use std::time::SystemTime;

const LIMIT: usize = 4000;
const WM_JOB: UINT = WM_APP + 1;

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
    Diff { gen: u64, hash: String, path: String, res: Result<git::Diff, String> },
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hover {
    None,
    Row(usize),
    RefRow(usize),
    FileRow(usize),
    AllRefs,
    BtnOpen,
    BtnRefresh,
    BtnMin,
    BtnMax,
    BtnClose,
    BtnDiffClose,
    SplitL,
    SplitH,
    SplitDiff,
    ThumbMain,
    ThumbRefs,
    ThumbDetails,
    ThumbDiff,
    CopyHash,
    EmptyOpen,
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    SplitL,
    SplitH,
    SplitDiff,
    ThumbMain { grab_y: i32, scroll0: f32, thumb_h: i32 },
    ThumbRefs { grab_y: i32, scroll0: f32, thumb_h: i32 },
    ThumbDetails { grab_y: i32, scroll0: f32, thumb_h: i32 },
    ThumbDiff { grab_y: i32, scroll0: f32, thumb_h: i32 },
}

struct Geom {
    header: Rect,
    footer: Rect,
    left: Rect,
    refs: Rect,
    details: Rect,
    center: Rect,
    split_l: Rect,
    split_h: Rect,
    center_head: Rect,
    list: Rect,
    diff: Rect,
    diff_head: Rect,
    diff_body: Rect,
    diff_side: bool,
    split_diff: Rect,
    btn_diff_close: Rect,
    refs_list: Rect,
    btn_open: Rect,
    btn_refresh: Rect,
    btn_min: Rect,
    btn_max: Rect,
    btn_close: Rect,
    empty_open: Rect,
}

#[derive(Clone, Copy, PartialEq)]
enum RefRowKind {
    All,
    Section,
    Ref(RefKind),
}

#[derive(Clone)]
struct RefRow {
    rect: Rect,
    label: String,
    kind: RefRowKind,
    ref_index: Option<usize>,
    selected: bool,
    current: bool,
}

// ---------------------------------------------------------------------------

pub struct App {
    hwnd: HWND,
    repo: Option<git::Repo>,
    refs: Vec<git::RefInfo>,
    commits: Vec<Commit>,
    lanes: usize,
    view: Option<String>, // None == все ветки

    sel: usize,
    sel_hash: Option<String>,
    detail: Option<git::Detail>,
    detail_cache: HashMap<String, git::Detail>,
    hash_pos: HashMap<String, usize>,
    loading_log: bool,
    loading_detail: bool,
    gen: u64,
    error: Option<String>,

    scroll: f32,
    refs_scroll: f32,
    detail_scroll: f32,
    detail_h: f32,
    file_rects: Vec<Rect>,

    diff_open: bool,
    diff: Option<git::Diff>,
    diff_error: Option<String>,
    diff_path: Option<String>,
    diff_loading: bool,
    diff_scroll: f32,
    diff_h: f32,
    /// 0 — ширина по умолчанию (доля центра), иначе — выбранная пользователем.
    diff_w: f32,
    diff_heights: Vec<i32>,
    diff_heights_w: i32,
    diff_gen: u64,
    left_w: f32,
    refs_h: f32,
    refs_fit: bool,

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
    tracking: bool,

    tx: Sender<JobResult>,
    rx: Receiver<JobResult>,

    status: String,
    opened_at: Option<SystemTime>,
}

impl App {
    pub fn new(hwnd: HWND) -> App {
        let (tx, rx) = std::sync::mpsc::channel();
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let dpi = if dpi == 0 { 96 } else { dpi };
        let mut app = App {
            hwnd,
            repo: None,
            refs: Vec::new(),
            commits: Vec::new(),
            lanes: 0,
            view: None,
            sel: 0,
            sel_hash: None,
            detail: None,
            detail_cache: HashMap::new(),
            hash_pos: HashMap::new(),
            loading_log: false,
            loading_detail: false,
            gen: 0,
            error: None,
            scroll: 0.0,
            refs_scroll: 0.0,
            detail_scroll: 0.0,
            detail_h: 0.0,
            file_rects: Vec::new(),
            diff_open: false,
            diff: None,
            diff_error: None,
            diff_path: None,
            diff_loading: false,
            diff_scroll: 0.0,
            diff_h: DIFF_DEFAULT,
            diff_w: 0.0,
            diff_heights: Vec::new(),
            diff_heights_w: 0,
            diff_gen: 0,
            left_w: LEFT_W,
            refs_h: 320.0,
            refs_fit: true,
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
            tracking: false,
            tx,
            rx,
            status: String::new(),
            opened_at: None,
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
        self.close_diff();
        self.scroll = 0.0;
        self.refs_scroll = 0.0;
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
        let spec = self.view.clone();
        self.gen += 1;
        let gen = self.gen;
        self.loading_log = true;
        let keep = self.sel_hash.clone();
        self.close_diff();
        self.spawn_job(move || {
            let refs = git::refs(&root).unwrap_or_default();
            match git::log(&root, spec.as_deref(), &refs, LIMIT) {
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
        self.file_rects.clear();
        let Some(hash) = self.sel_hash.clone() else { return };
        if let Some(d) = self.detail_cache.get(&hash) {
            self.detail = Some(d.clone());
            self.loading_detail = false;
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

    /// Открыть diff файла выбранного коммита в нижней панели центра.
    fn open_diff(&mut self, path: String, old_path: Option<String>) {
        let Some(hash) = self.sel_hash.clone() else { return };
        if self.diff_open
            && self.diff_path.as_deref() == Some(path.as_str())
            && (self.diff.is_some() || self.diff_loading)
        {
            self.diff_open = true;
            return;
        }
        let Some(repo) = &self.repo else { return };
        let root = repo.root.clone();
        self.diff_open = true;
        self.diff_path = Some(path.clone());
        self.diff = None;
        self.diff_error = None;
        self.diff_loading = true;
        self.diff_scroll = 0.0;
        self.diff_heights.clear();
        self.diff_heights_w = 0;
        self.diff_gen += 1;
        let gen = self.diff_gen;
        self.spawn_job(move || {
            let res = git::diff(&root, &hash, &path, old_path.as_deref());
            JobResult::Diff { gen, hash, path, res }
        });
        self.clamp_scroll();
    }

    fn close_diff(&mut self) {
        if !self.diff_open && self.diff.is_none() && self.diff_path.is_none() {
            return;
        }
        self.diff_open = false;
        self.diff = None;
        self.diff_error = None;
        self.diff_path = None;
        self.diff_loading = false;
        self.diff_scroll = 0.0;
        self.diff_heights.clear();
        self.diff_heights_w = 0;
        self.diff_gen += 1;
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
                            self.hash_pos = self
                                .commits
                                .iter()
                                .enumerate()
                                .map(|(i, c)| (c.hash.clone(), i))
                                .collect();
                            self.lanes = ok.lanes;
                            self.fit_refs_pane();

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
                            self.hash_pos.clear();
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
                    if Some(&hash) != self.sel_hash.as_ref() {
                        continue;
                    }
                    self.loading_detail = false;
                    match res {
                        Ok(d) => {
                            if self.detail_cache.len() > 400 {
                                self.detail_cache.clear();
                            }
                            self.detail_cache.insert(hash, d.clone());
                            self.detail = Some(d);
                        }
                        Err(_) => self.detail = None,
                    }
                    self.invalidate();
                }
                JobResult::Diff { gen, hash, path, res } => {
                    if gen != self.diff_gen
                        || Some(&hash) != self.sel_hash.as_ref()
                        || self.diff_path.as_deref() != Some(path.as_str())
                    {
                        continue;
                    }
                    self.diff_loading = false;
                    self.diff_heights.clear();
                    self.diff_heights_w = 0;
                    match res {
                        Ok(d) => {
                            self.diff_error = None;
                            self.diff = Some(d);
                        }
                        Err(e) => {
                            self.diff = None;
                            self.diff_error = Some(e);
                        }
                    }
                    self.diff_scroll = 0.0;
                    self.invalidate();
                }
            }
        }
    }

    fn select_view(&mut self, view: Option<String>) {
        if self.view == view && !self.commits.is_empty() {
            return;
        }
        self.view = view.clone();
        let Some(repo) = &self.repo else { return };
        let root = repo.root.clone();
        self.gen += 1;
        let gen = self.gen;
        self.loading_log = true;
        self.scroll = 0.0;
        self.sel_hash = None;
        self.detail = None;
        self.close_diff();
        let refs_now = self.refs.clone();
        self.spawn_job(move || match git::log(&root, view.as_deref(), &refs_now, LIMIT) {
            Ok(mut commits) => {
                let lanes = graph::layout(&mut commits);
                let repo = git::Repo {
                    root: root.clone(),
                    name: root.trim_end_matches('\\').rsplit('\\').next().unwrap_or("").to_string(),
                    branch: String::new(),
                };
                JobResult::Log { gen, res: Ok(LogOk { repo, refs: refs_now, commits, lanes }) }
            }
            Err(e) => JobResult::Log { gen, res: Err(e) },
        });
        self.invalidate();
    }

    // ---- прокрутка --------------------------------------------------------

    fn row_h(&self) -> f32 {
        self.s(ROW_H) as f32
    }

    fn max_scroll(&self, view_h: i32) -> f32 {
        let content = self.commits.len() as f32 * self.row_h();
        (content - view_h as f32).max(0.0)
    }

    fn clamp_scroll(&mut self) {
        let view_h = self.geom().list.h;
        let m = self.max_scroll(view_h.max(0));
        self.scroll = self.scroll.clamp(0.0, m);
    }

    fn ensure_visible(&mut self) {
        let view_h = self.geom().list.h.max(0);
        let top = self.sel as f32 * self.row_h();
        let bottom = top + self.row_h();
        if top < self.scroll {
            self.scroll = top;
        } else if bottom > self.scroll + view_h as f32 {
            self.scroll = bottom - view_h as f32;
        }
        self.clamp_scroll();
    }

    fn select(&mut self, i: usize) {
        if i >= self.commits.len() || i == self.sel && self.detail.is_some() {
            return;
        }
        if i != self.sel {
            self.close_diff();
        }
        self.sel = i;
        self.file_rects.clear();
        self.sel_hash = self.commits.get(i).map(|c| c.hash.clone());
        self.detail_scroll = 0.0;
        self.ensure_visible();
        self.load_detail();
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

        let lw = self.s(self.left_w).clamp(self.s(LEFT_MIN), self.s(LEFT_MAX));
        let left = Rect::new(0, top, lw, body_h);

        let min_refs = self.s(REFS_MIN);
        let min_details = self.s(DETAILS_MIN);
        let max_refs = (body_h - min_details).max(min_refs);
        let refs_h = self.s(self.refs_h).clamp(min_refs.min(max_refs), max_refs);
        let refs = Rect::new(0, top, lw, refs_h);
        let details = Rect::new(0, top + refs_h, lw, (body_h - refs_h).max(0));

        let center = Rect::new(lw, top, (self.cw - lw).max(0), body_h);

        let btn_h = self.s(28.0);
        let btn_open_w = self.s(128.0);
        let btn_ref_w = self.s(96.0);
        let btn_y = self.s(9.0);
        let ctrl_w = self.s(46.0);
        let ctrl_x = self.cw - ctrl_w * 3;
        let btn_open = Rect::new(
            ctrl_x - self.s(10.0) - btn_open_w,
            btn_y,
            btn_open_w,
            btn_h,
        );
        let btn_refresh = Rect::new(btn_open.x - self.s(8.0) - btn_ref_w, btn_y, btn_ref_w, btn_h);
        let btn_min = Rect::new(ctrl_x, 0, ctrl_w, hh);
        let btn_max = Rect::new(ctrl_x + ctrl_w, 0, ctrl_w, hh);
        let btn_close = Rect::new(ctrl_x + ctrl_w * 2, 0, ctrl_w, hh);

        let head_h = self.s(30.0);
        // Diff по умолчанию справа на всю высоту. Если окно узкое — падаем
        // обратно на нижнюю панель, чтобы история не сжималась до нечитаемой.
        let side = self.diff_open && center.w >= self.s(DIFF_SIDE_MIN);
        let bottom = self.diff_open
            && !side
            && (center.h - head_h) > self.s(DIFF_MIN + 60.0);

        let diff_min_w = self.s(DIFF_MIN_W);
        let mut diff_w = 0;
        let mut diff_h = 0;
        let mut center_head = Rect::new(center.x, center.y, center.w, head_h);
        let mut list = Rect::new(
            center.x,
            center.y + head_h,
            center.w,
            (center.h - head_h).max(0),
        );

        if side {
            let max_w = (center.w - self.s(LIST_MIN_W)).max(diff_min_w);
            let want = if self.diff_w > 0.0 {
                self.s(self.diff_w)
            } else {
                ((center.w as f32 * DIFF_W_RATIO).round() as i32)
                    .clamp(diff_min_w, self.s(DIFF_MAX_W))
            };
            diff_w = want
                .clamp(diff_min_w.min(max_w), max_w.max(diff_min_w))
                .min(center.w);
            let list_w = (center.w - diff_w).max(0);
            center_head = Rect::new(center.x, center.y, list_w, head_h);
            list = Rect::new(
                center.x,
                center.y + head_h,
                list_w,
                (center.h - head_h).max(0),
            );
        } else if bottom {
            let avail = (center.h - head_h).max(0);
            let max_diff = (avail - self.s(120.0)).max(0);
            diff_h = self
                .s(self.diff_h)
                .clamp(self.s(DIFF_MIN).min(max_diff), max_diff.max(self.s(DIFF_MIN)))
                .min(avail);
            list = Rect::new(
                center.x,
                center.y + head_h,
                center.w,
                (center.h - head_h - diff_h).max(0),
            );
        }

        let diff = if side {
            Rect::new(center.x + list.w, center.y, diff_w, center.h)
        } else if bottom {
            Rect::new(center.x, list.bottom(), center.w, diff_h)
        } else {
            Rect::new(0, 0, 0, 0)
        };
        let split_diff = if side {
            Rect::new(diff.x - self.s(3.0), diff.y, self.s(6.0), diff.h)
        } else if bottom {
            Rect::new(center.x, diff.y - self.s(2.0), center.w, self.s(4.0))
        } else {
            Rect::new(0, 0, 0, 0)
        };
        let diff_head_h = if diff.h > 0 { self.s(28.0).min(diff.h) } else { 0 };
        let diff_head = Rect::new(diff.x, diff.y, diff.w, diff_head_h);
        let diff_body = Rect::new(
            diff.x,
            diff.y + diff_head_h,
            diff.w,
            (diff.h - diff_head_h).max(0),
        );
        let btn_diff_close = Rect::new(
            diff.right() - self.s(34.0),
            diff.y + self.s(4.0),
            self.s(26.0),
            self.s(20.0),
        );

        let empty_open = Rect::new(
            self.cw / 2 - self.s(80.0),
            self.ch / 2 - self.s(70.0) + self.s(114.0),
            self.s(160.0),
            self.s(34.0),
        );

        Geom {
            header: Rect::new(0, 0, self.cw, hh),
            footer: Rect::new(0, self.ch - fh, self.cw, fh),
            left,
            refs,
            details,
            center,
            split_l: Rect::new(left.right() - self.s(3.0), left.y, self.s(6.0), left.h),
            split_h: Rect::new(left.x, refs.bottom() - self.s(2.0), left.w, self.s(4.0)),
            center_head,
            list,
            diff,
            diff_head,
            diff_body,
            diff_side: side,
            split_diff,
            btn_diff_close,
            refs_list: Rect::new(
                left.x,
                refs.y + self.s(36.0),
                left.w,
                (refs.h - self.s(36.0)).max(0),
            ),
            btn_open,
            btn_refresh,
            btn_min,
            btn_max,
            btn_close,
            empty_open,
        }
    }

    fn diff_content_h(&self) -> f32 {
        self.diff_heights.iter().map(|&h| h as f32).sum::<f32>() + self.s(8.0) as f32
    }

    fn scrollbar(&self, area: Rect, content: f32, scroll: f32) -> Option<(Rect, Rect)> {        if content <= area.h as f32 || area.h <= 0 {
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

    fn ref_lane_color(&self, idx: Option<usize>) -> Option<u32> {
        let r = self.refs.get(idx?)?;
        let pos = *self.hash_pos.get(&r.target)?;
        let c = self.commits.get(pos)?;
        Some(lane_color(c.lane))
    }

    fn ref_rows(&self) -> Vec<RefRow> {
        let g = self.geom();
        let area = g.refs_list;
        let row_h = self.s(26.0);
        let sec_h = self.s(24.0);
        let mut y = area.y - self.refs_scroll as i32;
        let mut rows = Vec::new();

        // «Все ветки»
        rows.push(RefRow {
            rect: Rect::new(area.x + self.s(8.0), y, area.w - self.s(16.0), row_h),
            label: "Все ветки".into(),
            kind: RefRowKind::All,
            ref_index: None,
            selected: self.view.is_none(),
            current: false,
        });
        y += row_h + self.s(4.0);

        let heads: Vec<usize> = self
            .refs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.kind == RefKind::Head)
            .map(|(i, _)| i)
            .collect();
        let remotes: Vec<usize> = self
            .refs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.kind == RefKind::Remote)
            .map(|(i, _)| i)
            .collect();
        let tags: Vec<usize> = self
            .refs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.kind == RefKind::Tag)
            .map(|(i, _)| i)
            .collect();

        let push_group = |title: &str, idx: &[usize], rows: &mut Vec<RefRow>, y: &mut i32| {
            if idx.is_empty() {
                return;
            }
            rows.push(RefRow {
                rect: Rect::new(area.x + self.s(16.0), *y, area.w - self.s(24.0), sec_h),
                label: title.to_string(),
                kind: RefRowKind::Section,
                ref_index: None,
                selected: false,
                current: false,
            });
            *y += sec_h;
            for &i in idx {
                let r = &self.refs[i];
                let selected = self.view.as_deref() == Some(r.full.as_str());
                rows.push(RefRow {
                    rect: Rect::new(area.x + self.s(8.0), *y, area.w - self.s(16.0), row_h),
                    label: r.display.clone(),
                    kind: RefRowKind::Ref(r.kind),
                    ref_index: Some(i),
                    selected,
                    current: r.current,
                });
                *y += row_h;
            }
            *y += self.s(4.0);
        };

        if !heads.is_empty() {
            push_group("ЛОКАЛЬНЫЕ", &heads, &mut rows, &mut y);
        }
        if !remotes.is_empty() {
            push_group("УДАЛЁННЫЕ", &remotes, &mut rows, &mut y);
        }
        if !tags.is_empty() {
            push_group("ТЕГИ", &tags, &mut rows, &mut y);
        }
        rows
    }

    fn max_refs_scroll(&self) -> f32 {
        let g = self.geom();
        let rows = self.ref_rows();
        let bottom = rows
            .iter()
            .map(|r| r.rect.bottom())
            .max()
            .unwrap_or(g.refs_list.y)
            + self.refs_scroll as i32;
        (bottom - g.refs_list.y - g.refs_list.h).max(0) as f32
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
        if g.split_l.contains(x, y) {
            return Hover::SplitL;
        }
        if g.split_h.contains(x, y) {
            return Hover::SplitH;
        }
        // колонка слева: сверху ветки
        if g.refs.contains(x, y) {
            let rows = self.ref_rows();
            let top = g.refs_list.y;
            if y >= top {
                for r in rows {
                    if r.rect.contains(x, y) {
                        return match r.kind {
                            RefRowKind::All => Hover::AllRefs,
                            RefRowKind::Section => Hover::None,
                            RefRowKind::Ref(_) => Hover::RefRow(r.ref_index.unwrap_or(0)),
                        };
                    }
                }
            }
            let content = self.refs_content_height();
            if let Some((_, thumb)) = self.scrollbar(g.refs_list, content, self.refs_scroll) {
                let zone = Rect::new(g.refs_list.right() - self.s(14.0), thumb.y, self.s(14.0), thumb.h);
                if zone.contains(x, y) {
                    return Hover::ThumbRefs;
                }
            }
            return Hover::None;
        }
        // колонка слева: снизу детали коммита
        if g.details.contains(x, y) {
            if self.detail.is_some() && self.copy_rect(&g).contains(x, y) {
                return Hover::CopyHash;
            }
            let view = self.details_view(&g);
            if view.contains(x, y) {
                if let Some(i) = self.file_rects.iter().position(|r| r.contains(x, y)) {
                    return Hover::FileRow(i);
                }
            }
            if let Some((_, thumb)) = self.scrollbar(view, self.detail_h, self.detail_scroll) {
                let zone = Rect::new(view.right() - self.s(14.0), thumb.y, self.s(14.0), thumb.h);
                if zone.contains(x, y) {
                    return Hover::ThumbDetails;
                }
            }
            return Hover::None;
        }
        // нижняя панель центра: diff
        if g.diff.h > 0 {
            if g.btn_diff_close.contains(x, y) {
                return Hover::BtnDiffClose;
            }
            if g.split_diff.contains(x, y) {
                return Hover::SplitDiff;
            }
            if g.diff.contains(x, y) {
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
                return Hover::None;
            }
        }
        // центр
        if g.list.contains(x, y) {
            let content = self.commits.len() as f32 * self.row_h();
            if let Some((_, thumb)) = self.scrollbar(g.list, content, self.scroll) {
                let zone = Rect::new(g.list.right() - self.s(14.0), thumb.y, self.s(14.0), thumb.h);
                if zone.contains(x, y) {
                    return Hover::ThumbMain;
                }
            }
            let idx = ((y - g.list.y) as f32 + self.scroll) / self.row_h();
            let idx = idx.floor();
            if idx >= 0.0 && (idx as usize) < self.commits.len() {
                return Hover::Row(idx as usize);
            }
            return Hover::None;
        }
        Hover::None
    }

    fn refs_content_height(&self) -> f32 {
        let rows = self.ref_rows();
        rows.last()
            .map(|r| (r.rect.bottom() + self.refs_scroll as i32 - self.geom().refs_list.y) as f32)
            .unwrap_or(0.0)
    }

    /// Подгоняет высоту панели веток под содержимое (пока пользователь не тянул
    /// разделитель), оставляя деталям коммита не меньше 40% высоты.
    fn fit_refs_pane(&mut self) {
        if !self.refs_fit || self.ch <= 0 {
            return;
        }
        let body = (self.ch - self.s(HEADER_H) - self.s(FOOTER_H)).max(0) as f32;
        if body <= 0.0 {
            return;
        }
        let want = (self.refs_content_height() + self.s(44.0) as f32) / self.scale;
        let cap = (body * 0.60).max(self.s(REFS_MIN) as f32) / self.scale;
        self.refs_h = want.clamp(REFS_MIN, cap);
    }

    fn copy_rect(&self, g: &Geom) -> Rect {
        let w = self.s(110.0);
        Rect::new(
            g.details.right() - self.s(PAD) - w,
            g.details.y + self.s(9.0),
            w,
            self.s(18.0),
        )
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
            self.ensure_backbuffer(hdc);
            if !self.bb_dc.is_null() {
                let mut p = Painter::new(self.bb_dc, self.fonts.ui);
                self.draw(&mut p);
                p.finish();
                BitBlt(hdc, 0, 0, self.cw, self.ch, self.bb_dc, 0, 0, SRCCOPY);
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

    fn draw(&mut self, p: &mut Painter) {
        let g = self.geom();
        p.fill(Rect::new(0, 0, self.cw, self.ch), BG);

        if self.repo.is_none() {
            self.draw_header(p, &g);
            self.draw_footer(p, &g);
            self.draw_empty(p, &g);
            return;
        }

        self.draw_refs(p, &g);
        self.draw_details(p, &g);
        self.draw_center(p, &g);
        self.draw_diff(p, &g);
        self.draw_header(p, &g);
        self.draw_footer(p, &g);
        self.draw_splitters(p, &g);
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
        self.draw_caption_buttons(p, g);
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
        let hot_l = self.hover == Hover::SplitL || matches!(self.drag, Some(Drag::SplitL));
        let hot_h = self.hover == Hover::SplitH || matches!(self.drag, Some(Drag::SplitH));
        p.fill(Rect::new(g.left.right() - 1, g.left.y, 1, g.left.h), if hot_l { ACCENT } else { LINE });
        if self.detail.is_some() || !self.refs.is_empty() {
            p.fill(
                Rect::new(g.refs.x, g.refs.bottom() - 1, g.refs.w, 1),
                if hot_h { ACCENT } else { LINE },
            );
        }
        if g.diff.h > 0 {
            let hot_d = self.hover == Hover::SplitDiff || matches!(self.drag, Some(Drag::SplitDiff));
            let line = if hot_d { ACCENT } else { LINE };
            if g.diff_side {
                p.fill(Rect::new(g.diff.x, g.diff.y, 1, g.diff.h), line);
            } else {
                p.fill(Rect::new(g.diff.x, g.diff.y, g.diff.w, 1), line);
            }
        }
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
        } else if self.diff_open && g.diff.h > 0 {
            "Esc — закрыть diff  ·  F5 — обновить".to_string()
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

    fn draw_refs(&self, p: &mut Painter, g: &Geom) {
        p.fill(g.left, PANEL);
        p.text(
            "ВЕТКИ",
            Rect::new(g.left.x + self.s(16.0), g.refs.y + self.s(6.0), g.left.w, self.s(26.0)),
            TEXT_FAINT,
            self.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );

        let saved = p.clip(g.refs_list);
        let rows = self.ref_rows();
        for row in &rows {
            if row.rect.bottom() < g.refs_list.y || row.rect.y > g.refs_list.bottom() {
                continue;
            }
            match row.kind {
                RefRowKind::Section => {
                    p.text(
                        &row.label,
                        row.rect,
                        TEXT_FAINT,
                        self.fonts.small,
                        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                }
                RefRowKind::All | RefRowKind::Ref(_) => {
                    let hot = match (row.kind, self.hover) {
                        (RefRowKind::All, Hover::AllRefs) => true,
                        (RefRowKind::Ref(_), Hover::RefRow(i)) => Some(i) == row.ref_index,
                        _ => false,
                    };
                    if row.selected {
                        p.round(row.rect.inset(self.s(2.0)), self.s(5.0) as f32, SEL);
                    } else if hot {
                        p.round(row.rect.inset(self.s(2.0)), self.s(5.0) as f32, HOVER);
                    }
                    let lane = self.ref_lane_color(row.ref_index);
                    let color = match row.kind {
                        RefRowKind::All => TEXT_DIM,
                        RefRowKind::Ref(k) => match k {
                            RefKind::Head | RefKind::Remote => lane.unwrap_or(TEXT_DIM),
                            RefKind::Tag => YELLOW,
                        },
                        _ => TEXT_DIM,
                    };
                    let color = if row.selected && matches!(row.kind, RefRowKind::All) {
                        TEXT
                    } else {
                        color
                    };
                    // точка
                    let dcx = (row.rect.x + self.s(9.0)) as f32;
                    let dcy = (row.rect.y + row.rect.h / 2) as f32;
                    let dot = self.s(3.2) as f32;
                    match row.kind {
                        RefRowKind::All => {
                            p.circle(dcx, dcy, dot * 0.8, TEXT_FAINT);
                        }
                        RefRowKind::Ref(k) => {
                            let c = match k {
                                RefKind::Head | RefKind::Remote => lane.unwrap_or(TEXT_FAINT),
                                RefKind::Tag => YELLOW,
                            };
                            if row.current {
                                p.circle(dcx, dcy, dot + 1.4, mix(c, PANEL, 0.65));
                            }
                            p.circle(dcx, dcy, dot, c);
                        }
                        _ => {}
                    }
                    p.text(
                        &row.label,
                        Rect::new(row.rect.x + self.s(20.0), row.rect.y, row.rect.w - self.s(24.0), row.rect.h),
                        color,
                        if row.current || row.selected { self.fonts.bold } else { self.fonts.ui },
                        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
            }
        }
        p.unclip(saved);

        // скроллбар левой панели
        let content = self.refs_content_height();
        if let Some((track, thumb)) = self.scrollbar(g.refs_list, content, self.refs_scroll) {
            p.round(track, self.s(3.0) as f32, mix(SCROLL_THUMB, PANEL, 0.55));
            let hot = self.hover == Hover::ThumbRefs;
            p.round(thumb, self.s(3.0) as f32, if hot { SCROLL_THUMB_HOVER } else { SCROLL_THUMB });
        }
    }

    fn draw_center(&self, p: &mut Painter, g: &Geom) {
        p.fill(g.center, PANEL_2);

        let list = g.list;
        let row_h = self.row_h();
        let pad = self.s(PAD);

        let lane_w = (self.s(LANE_W) as f32).min(
            ((self.s(170.0) - self.s(12.0)) as f32 / self.lanes.max(1) as f32).max(self.s(10.0) as f32),
        );
        let graph_w = (lane_w * self.lanes.max(1) as f32).round() as i32 + self.s(10.0);
        let gutter_w = pad + graph_w;

        // При узкой истории (diff справа) колонки автора и даты убираем
        // по очереди, чтобы сообщению осталось разумное место.
        let show_date = list.w >= self.s(780.0);
        let show_author = list.w >= self.s(620.0);
        let date_w = if show_date { self.s(68.0) } else { 0 };
        let author_w = if show_author {
            self.s(140.0).min(list.w / 5)
        } else {
            0
        };
        let date_x = list.right() - pad - self.s(14.0) - date_w;
        let author_x = date_x - author_w - if show_author { self.s(10.0) } else { 0 };
        let hash_w = self.s(54.0);
        let hash_x = author_x - hash_w - self.s(10.0);
        let subj_x = list.x + gutter_w + self.s(10.0);
        let subj_w = (hash_x - subj_x - self.s(8.0)).max(0);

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
                    (hash_x - list.x - self.s(90.0)).max(0),
                    g.center_head.h,
                ),
                TEXT_FAINT,
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            p.text(
                "ID",
                Rect::new(hash_x, g.center_head.y, hash_w, g.center_head.h),
                TEXT_FAINT,
                self.fonts.small,
                DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            if show_author {
                p.text(
                    "АВТОР",
                    Rect::new(author_x, g.center_head.y, author_w, g.center_head.h),
                    TEXT_FAINT,
                    self.fonts.small,
                    DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
            }
            if show_date {
                p.text(
                    "ДАТА",
                    Rect::new(date_x, g.center_head.y, date_w, g.center_head.h),
                    TEXT_FAINT,
                    self.fonts.small,
                    DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
            }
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
            return;
        }

        let saved = p.clip(list);
        let first = (self.scroll / row_h).floor().max(0.0) as usize;
        let visible = (list.h as f32 / row_h).ceil() as usize + 2;
        let last = (first + visible).min(self.commits.len());

        for i in first..last {
            let c = &self.commits[i];
            let y = list.y + (i as f32 * row_h - self.scroll).round() as i32;
            let rr = Rect::new(list.x, y, list.w, row_h as i32);
            if rr.bottom() < list.y || rr.y > list.bottom() {
                continue;
            }

            let selected = i == self.sel;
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
                    Rect::new(list.x + self.s(4.0), y + self.s(7.0), self.s(3.0), row_h as i32 - self.s(14.0)),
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
                p.circle(nx, ym, self.s(7.2) as f32, mix(TEXT, row_bg, 0.30));
                p.circle(nx, ym, self.s(5.9) as f32, row_bg);
            }
            if merge {
                p.circle(nx, ym, self.s(5.5) as f32, row_bg);
                p.circle(nx, ym, self.s(4.4) as f32, col);
                p.circle(nx, ym, self.s(2.4) as f32, row_bg);
            } else {
                p.circle(nx, ym, self.s(5.0) as f32, row_bg);
                p.circle(nx, ym, self.s(3.7) as f32, col);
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
            let chips_right = hash_x - self.s(8.0);
            let chip_h = self.s(17.0);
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
                    self.s(2.3) as f32,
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
                if sw > 0 && lx + label_w <= hash_x - self.s(8.0) {
                    p.text(
                        label,
                        Rect::new(lx, y, label_w + self.s(2.0), rr.h),
                        TEXT_DIM,
                        self.fonts.small,
                        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                }
            }

            // --- короткий ID ---
            p.text(
                &c.short,
                Rect::new(hash_x, y, hash_w, rr.h),
                TEXT_FAINT,
                self.fonts.mono_small,
                DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );

            // --- автор и дата ---
            if show_author {
                p.text(
                    &c.author,
                    Rect::new(author_x, y, author_w, rr.h),
                    TEXT_FAINT,
                    self.fonts.small,
                    DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
            if show_date {
                p.text(
                    &util::relative_short(c.time),
                    Rect::new(date_x, y, date_w, rr.h),
                    TEXT_FAINT,
                    self.fonts.small,
                    DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
        }

        p.unclip(saved);

        // скроллбар
        let content = self.commits.len() as f32 * row_h;
        if let Some((track, thumb)) = self.scrollbar(list, content, self.scroll) {
            p.round(track, self.s(3.0) as f32, mix(SCROLL_THUMB, PANEL_2, 0.5));
            let hot = self.hover == Hover::ThumbMain;
            p.round(thumb, self.s(3.0) as f32, if hot { SCROLL_THUMB_HOVER } else { SCROLL_THUMB });
        }
    }

    fn details_view(&self, g: &Geom) -> Rect {
        let top = g.details.y + self.s(28.0);
        Rect::new(
            g.details.x,
            top,
            g.details.w,
            (g.details.bottom() - self.s(4.0) - top).max(0),
        )
    }

    fn draw_details(&mut self, p: &mut Painter, g: &Geom) {
        self.file_rects.clear();
        let pane = g.details;
        if pane.h <= 0 {
            return;
        }
        p.fill(pane, PANEL);

        let pad = self.s(PAD);
        let x = pane.x + pad;
        let w = (pane.w - pad * 2).max(0);

        p.text(
            "КОММИТ",
            Rect::new(x, pane.y + self.s(6.0), (w - self.s(120.0)).max(0), self.s(20.0)),
            TEXT_FAINT,
            self.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );

        let Some(c) = self.commits.get(self.sel) else {
            p.text(
                "Выберите коммит",
                Rect::new(x, pane.y, w, pane.h),
                TEXT_FAINT,
                self.fonts.ui,
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            self.detail_h = 0.0;
            self.detail_scroll = 0.0;
            return;
        };

        let subject = c.subject.clone();
        let short = c.short.clone();
        let author = c.author.clone();
        let time = c.time;
        let chips = c.chips.clone();
        let lane = lane_color(c.lane);
        let is_merge = c.parents.len() > 1;

        if self.detail.is_some() {
            let copy = self.copy_rect(g);
            let hot = self.hover == Hover::CopyHash;
            p.text(
                "копировать хеш",
                copy,
                if hot { ACCENT } else { TEXT_FAINT },
                self.fonts.small,
                DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }

        let view = self.details_view(g);
        let saved = p.clip(view);
        let mut y = view.y - self.detail_scroll.round() as i32;

        let content_w = (w - self.s(12.0)).max(0);
        let flags = DT_WORDBREAK | DT_NOPREFIX;

        // заголовок
        let subj_h = p.text_height(&subject, self.fonts.title, content_w, flags).max(self.s(20.0));
        p.text(&subject, Rect::new(x, y, content_w, subj_h), TEXT, self.fonts.title, flags);
        y += subj_h + self.s(8.0);

        // автор, абсолютное время и короткий хеш одной строкой
        let aw = p.text_width(&author, self.fonts.ui);
        p.text(
            &author,
            Rect::new(x, y, content_w, self.s(18.0)),
            TEXT,
            self.fonts.ui,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        let meta = format!("  ·  {}  ·  {}", util::absolute(time), short);
        p.text(
            &meta,
            Rect::new(
                x + aw + self.s(2.0),
                y,
                (content_w - aw - self.s(2.0)).max(0),
                self.s(18.0),
            ),
            TEXT_FAINT,
            self.fonts.mono_small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        y += self.s(22.0);

        // метки с переносом строк (панель узкая)
        if !chips.is_empty() {
            let chip_h = self.s(18.0);
            let mut cx = x;
            for chip in &chips {
                let tw = p.text_width(&chip.text, self.fonts.small);
                let cw = tw + self.s(22.0);
                if cx + cw > x + content_w && cx > x {
                    cx = x;
                    y += chip_h + self.s(4.0);
                }
                let (bg, fg) = match chip.kind {
                    ChipKind::Local | ChipKind::Remote => (tint(lane, PANEL, 0.18), lane),
                    ChipKind::Tag => (tint(YELLOW, PANEL, 0.16), YELLOW),
                };
                let cr = Rect::new(cx, y, cw, chip_h);
                p.round(cr, self.s(4.0) as f32, bg);
                p.circle(
                    (cr.x + self.s(7.0)) as f32,
                    (cr.y + cr.h / 2) as f32,
                    self.s(2.3) as f32,
                    fg,
                );
                p.text(
                    &chip.text,
                    Rect::new(cr.x + self.s(12.0), cr.y, (cr.w - self.s(16.0)).max(0), cr.h),
                    fg,
                    self.fonts.small,
                    DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                cx += cw + self.s(5.0);
            }
            y += chip_h + self.s(10.0);
        }

        p.fill(Rect::new(x, y, content_w, 1), LINE_SOFT);
        y += self.s(10.0);

        // тело сообщения
        if let Some(d) = &self.detail {
            let body = strip_subject(&d.body, &subject);
            if !body.is_empty() {
                let bh = p.text_height(&body, self.fonts.ui, content_w, flags);
                p.text(&body, Rect::new(x, y, content_w, bh), TEXT_DIM, self.fonts.ui, flags);
                y += bh + self.s(12.0);
            }
        } else if self.loading_detail {
            p.text(
                "загрузка деталей…",
                Rect::new(x, y, content_w, self.s(20.0)),
                TEXT_FAINT,
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            y += self.s(24.0);
        }

        p.fill(Rect::new(x, y, content_w, 1), LINE_SOFT);
        y += self.s(10.0);

        let nfiles = self.detail.as_ref().map(|d| d.files.len()).unwrap_or(0);
        let title = if is_merge && self.detail.is_some() {
            "ИЗМЕНЕНИЯ  ·  слияние".to_string()
        } else {
            format!(
                "ИЗМЕНЕНИЯ  ·  {}",
                util::plural(nfiles as i64, "файл", "файла", "файлов")
            )
        };
        p.text(
            &title,
            Rect::new(x, y, content_w, self.s(18.0)),
            TEXT_FAINT,
            self.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );
        if let Some(d) = &self.detail {
            if !d.merge {
                let add = format!("+{}", d.added);
                let rem = format!("−{}", d.removed);
                let rw = p.text_width(&rem, self.fonts.small);
                p.text(
                    &rem,
                    Rect::new(x, y, content_w, self.s(18.0)),
                    if d.removed > 0 { RED } else { TEXT_FAINT },
                    self.fonts.small,
                    DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
                p.text(
                    &add,
                    Rect::new(x, y, (content_w - rw - self.s(8.0)).max(0), self.s(18.0)),
                    if d.added > 0 { GREEN } else { TEXT_FAINT },
                    self.fonts.small,
                    DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                );
            }
        }
        y += self.s(22.0);

        if let Some(d) = &self.detail {
            let merge = d.merge;
            let files = d.files.clone();
            if merge {
                let msg = "Слияние: комбинированный diff не показывается";
                let mh = p.text_height(msg, self.fonts.small, content_w, flags);
                p.text(msg, Rect::new(x, y, content_w, mh), TEXT_FAINT, self.fonts.small, flags);
                y += mh;
            } else {
                let empty = files.is_empty();
                let row_h = self.s(21.0);
                for (fi, f) in files.iter().enumerate() {
                    let rr = Rect::new(x, y, content_w, row_h);
                    self.file_rects.push(rr);
                    let selected = self.diff_open
                        && self.diff_path.as_deref() == Some(f.path.as_str());
                    if selected {
                        p.round(rr, self.s(4.0) as f32, tint(ACCENT, PANEL, 0.16));
                    } else if self.hover == Hover::FileRow(fi) {
                        p.round(rr, self.s(4.0) as f32, HOVER);
                    }
                    let name = if let Some(old) = &f.old_path {
                        format!("{old} → {}", f.path)
                    } else {
                        f.path.clone()
                    };
                    p.text(
                        &name,
                        Rect::new(x, y, (content_w - self.s(76.0)).max(0), row_h),
                        if selected { TEXT } else { TEXT_DIM },
                        self.fonts.small,
                        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                    if f.binary {
                        p.text(
                            "bin",
                            Rect::new(x, y, content_w, row_h),
                            TEXT_FAINT,
                            self.fonts.small,
                            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                        );
                    } else {
                        let rem = format!("−{}", f.removed);
                        let add = format!("+{}", f.added);
                        let rw2 = p.text_width(&rem, self.fonts.small);
                        p.text(
                            &rem,
                            Rect::new(x, y, content_w, row_h),
                            if f.removed > 0 { RED } else { TEXT_FAINT },
                            self.fonts.small,
                            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                        );
                        p.text(
                            &add,
                            Rect::new(x, y, (content_w - rw2 - self.s(8.0)).max(0), row_h),
                            if f.added > 0 { GREEN } else { TEXT_FAINT },
                            self.fonts.small,
                            DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                        );
                    }
                    y += row_h;
                }
                if empty && !self.loading_detail {
                    p.text(
                        "Пустой коммит",
                        Rect::new(x, y, content_w, self.s(18.0)),
                        TEXT_FAINT,
                        self.fonts.small,
                        DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    y += self.s(20.0);
                }
            }
        }

        p.unclip(saved);

        // высота содержимого для прокрутки
        let content_bottom = y + self.detail_scroll.round() as i32;
        self.detail_h = (content_bottom - view.y + self.s(4.0)).max(0) as f32;
        let max_scroll = (self.detail_h - view.h as f32).max(0.0);
        if self.detail_scroll > max_scroll {
            self.detail_scroll = max_scroll;
        }

        if let Some((track, thumb)) = self.scrollbar(view, self.detail_h, self.detail_scroll) {
            let hot = self.hover == Hover::ThumbDetails;
            p.round(track, self.s(3.0) as f32, mix(SCROLL_THUMB, PANEL, 0.55));
            p.round(thumb, self.s(3.0) as f32, if hot { SCROLL_THUMB_HOVER } else { SCROLL_THUMB });
        }
    }

    fn ensure_diff_heights(&mut self, p: &mut Painter, text_w: i32) {
        if text_w <= 0 {
            self.diff_heights.clear();
            self.diff_heights_w = text_w;
            return;
        }
        let n = self.diff.as_ref().map(|d| d.lines.len()).unwrap_or(0);
        if self.diff_heights_w == text_w && self.diff_heights.len() == n {
            return;
        }
        let font = self.fonts.mono_small;
        let min_h = self.s(16.0);
        let flags = DT_WORDBREAK | DT_NOPREFIX;
        let mut hs = Vec::with_capacity(n);
        if let Some(d) = &self.diff {
            for line in &d.lines {
                let h = if line.text.is_empty() {
                    0
                } else {
                    p.text_height(&line.text, font, text_w, flags)
                };
                hs.push(h.max(min_h));
            }
        }
        self.diff_heights = hs;
        self.diff_heights_w = text_w;
    }

    fn draw_diff(&mut self, p: &mut Painter, g: &Geom) {
        if g.diff.h <= 0 {
            return;
        }
        let pane = g.diff;
        p.fill(pane, PANEL_2);
        p.fill(g.diff_head, PANEL);
        if g.diff_side {
            p.fill(Rect::new(pane.x, pane.y, 1, pane.h), LINE);
        } else {
            p.fill(Rect::new(pane.x, pane.y, pane.w, 1), LINE);
        }

        let pad = self.s(PAD);
        let hh = g.diff_head.h;

        let label = "ИЗМЕНЕНИЯ ФАЙЛА";
        let lw = p.text_width(label, self.fonts.small);
        p.text(
            label,
            Rect::new(pane.x + pad, g.diff_head.y, lw + 2, hh),
            TEXT_FAINT,
            self.fonts.small,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
        );

        let path = self.diff_path.clone().unwrap_or_default();
        let px = pane.x + pad + lw + self.s(12.0);
        let pv_w = (g.btn_diff_close.x - self.s(12.0) - px).max(0);
        p.text(
            &path,
            Rect::new(px, g.diff_head.y, pv_w, hh),
            TEXT_DIM,
            self.fonts.ui,
            DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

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

        if let Some(d) = &self.diff {
            let rem = format!("−{}", d.removed);
            let add = format!("+{}", d.added);
            let rw = p.text_width(&rem, self.fonts.small);
            let aw = p.text_width(&add, self.fonts.small);
            let right = g.btn_diff_close.x - self.s(12.0);
            p.text(
                &rem,
                Rect::new(right - rw, g.diff_head.y, rw + 1, hh),
                if d.removed > 0 { RED } else { TEXT_FAINT },
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            p.text(
                &add,
                Rect::new(right - rw - self.s(10.0) - aw, g.diff_head.y, aw + 1, hh),
                if d.added > 0 { GREEN } else { TEXT_FAINT },
                self.fonts.small,
                DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }

        let body = g.diff_body;
        if body.h <= 0 {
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

        let gutter = self.s(86.0);
        let text_x = body.x + gutter;
        let text_w = (body.right() - self.s(18.0) - text_x).max(0);
        self.ensure_diff_heights(p, text_w);
        let content = self.diff_content_h();
        let maxs = (content - body.h as f32).max(0.0);
        if self.diff_scroll > maxs {
            self.diff_scroll = maxs;
        }

        let Some(d) = &self.diff else { return };
        let saved = p.clip(body);
        let mut y = body.y + self.s(4.0) - self.diff_scroll.round() as i32;
        let num_w = self.s(32.0);
        let first_h = self.s(16.0);
        for (i, line) in d.lines.iter().enumerate() {
            let h = self.diff_heights.get(i).copied().unwrap_or(first_h);
            let rr = Rect::new(body.x, y, body.w, h);
            if rr.bottom() >= body.y && rr.y <= body.bottom() {
                let (fg, bg) = match line.kind {
                    DiffKind::Add => (GREEN, Some(tint(GREEN, PANEL_2, 0.09))),
                    DiffKind::Del => (RED, Some(tint(RED, PANEL_2, 0.09))),
                    DiffKind::Hunk => (ACCENT, Some(tint(ACCENT, PANEL_2, 0.10))),
                    DiffKind::Ctx => (TEXT_DIM, None),
                    DiffKind::Meta => (TEXT_FAINT, None),
                };
                if let Some(bg) = bg {
                    p.fill(Rect::new(body.x, rr.y, body.w, rr.h), bg);
                }
                if line.kind == DiffKind::Hunk || line.kind == DiffKind::Meta {
                    p.text(
                        &line.text,
                        Rect::new(text_x, rr.y, text_w, rr.h),
                        fg,
                        self.fonts.mono_small,
                        DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
                    );
                } else {
                    let nh = first_h.min(rr.h);
                    let ol = line.old.map(|n| n.to_string()).unwrap_or_default();
                    let nl = line.new.map(|n| n.to_string()).unwrap_or_default();
                    p.text(
                        &ol,
                        Rect::new(body.x + self.s(6.0), rr.y, num_w, nh),
                        TEXT_FAINT,
                        self.fonts.mono_small,
                        DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    p.text(
                        &nl,
                        Rect::new(body.x + self.s(42.0), rr.y, num_w, nh),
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
                        Rect::new(body.x + self.s(74.0), rr.y, self.s(10.0), nh),
                        fg,
                        self.fonts.mono_small,
                        DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    p.text(
                        &line.text,
                        Rect::new(text_x, rr.y, text_w, rr.h),
                        fg,
                        self.fonts.mono_small,
                        DT_LEFT | DT_WORDBREAK | DT_NOPREFIX,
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

        if let Some((track, thumb)) = self.scrollbar(body, content, self.diff_scroll) {
            p.round(track, self.s(3.0) as f32, mix(SCROLL_THUMB, PANEL_2, 0.5));
            let hot = self.hover == Hover::ThumbDiff;
            p.round(
                thumb,
                self.s(3.0) as f32,
                if hot { SCROLL_THUMB_HOVER } else { SCROLL_THUMB },
            );
        }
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

    pub fn on_mouse_down(&mut self, x: i32, y: i32) {
        let g = self.geom();
        let hit = self.hit_test(x, y);
        match hit {
            Hover::BtnOpen | Hover::EmptyOpen => self.open_folder_dialog(),
            Hover::BtnRefresh => self.reload(),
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
            Hover::SplitL => {
                self.drag = Some(Drag::SplitL);
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            Hover::SplitH => {
                self.refs_fit = false;
                self.drag = Some(Drag::SplitH);
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            Hover::AllRefs => self.select_view(None),
            Hover::RefRow(i) => {
                if let Some(r) = self.refs.get(i) {
                    let full = r.full.clone();
                    self.select_view(Some(full));
                }
            }
            Hover::Row(i) => self.select(i),
            Hover::BtnDiffClose => self.close_diff(),
            Hover::FileRow(i) => {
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
            Hover::ThumbMain => {
                let content = self.commits.len() as f32 * self.row_h();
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
            Hover::ThumbRefs => {
                let content = self.refs_content_height();
                if let Some((_, thumb)) = self.scrollbar(g.refs_list, content, self.refs_scroll) {
                    self.drag = Some(Drag::ThumbRefs {
                        grab_y: y,
                        scroll0: self.refs_scroll,
                        thumb_h: thumb.h,
                    });
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                }
            }
            Hover::ThumbDetails => {
                let view = self.details_view(&g);
                if let Some((_, thumb)) = self.scrollbar(view, self.detail_h, self.detail_scroll) {
                    self.drag = Some(Drag::ThumbDetails {
                        grab_y: y,
                        scroll0: self.detail_scroll,
                        thumb_h: thumb.h,
                    });
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                }
            }
            Hover::CopyHash => self.copy_hash(),
            Hover::None => {}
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
        if let Some(d) = self.drag {
            let g = self.geom();
            match d {
                Drag::SplitL => {
                    let max = ((self.cw as f32 / self.scale) - 420.0).max(LEFT_MIN);
                    self.left_w = (x as f32 / self.scale).clamp(LEFT_MIN, LEFT_MAX.min(max));
                }
                Drag::SplitH => {
                    let top = self.s(HEADER_H) as f32;
                    let logical = (y as f32 - top) / self.scale;
                    let body_h = (self.ch as f32 - self.s(HEADER_H) as f32 - self.s(FOOTER_H) as f32) / self.scale;
                    let max = (body_h - DETAILS_MIN).max(REFS_MIN);
                    self.refs_h = logical.clamp(REFS_MIN.min(max), max);
                }
                Drag::SplitDiff => {
                    if g.diff_side {
                        let logical = (self.cw - x) as f32 / self.scale;
                        let left = self
                            .s(self.left_w)
                            .clamp(self.s(LEFT_MIN), self.s(LEFT_MAX));
                        let center_w = (self.cw - left) as f32;
                        let max = (center_w / self.scale - LIST_MIN_W).max(DIFF_MIN_W);
                        self.diff_w = logical.clamp(DIFF_MIN_W, max);
                    } else {
                        let bottom = (self.ch - self.s(FOOTER_H)) as f32;
                        let logical = (bottom - y as f32) / self.scale;
                        let body = (self.ch as f32
                            - self.s(HEADER_H) as f32
                            - self.s(FOOTER_H) as f32)
                            / self.scale;
                        let max = (body - 30.0 - 120.0).max(DIFF_MIN);
                        self.diff_h = logical.clamp(DIFF_MIN, max);
                    }
                    self.clamp_scroll();
                }
                Drag::ThumbMain { grab_y, scroll0, thumb_h } => {
                    let content = self.commits.len() as f32 * self.row_h();
                    if let Some((track, _)) = self.scrollbar(g.list, content, self.scroll) {
                        let range = (track.h - thumb_h).max(1) as f32;
                        let maxs = (content - g.list.h as f32).max(0.0);
                        let dy = (y - grab_y) as f32;
                        self.scroll = (scroll0 + dy * maxs / range).clamp(0.0, maxs);
                    }
                }
                Drag::ThumbRefs { grab_y, scroll0, thumb_h } => {
                    let content = self.refs_content_height();
                    if let Some((track, _)) = self.scrollbar(g.refs_list, content, self.refs_scroll) {
                        let range = (track.h - thumb_h).max(1) as f32;
                        let maxs = (content - g.refs_list.h as f32).max(0.0);
                        let dy = (y - grab_y) as f32;
                        self.refs_scroll = (scroll0 + dy * maxs / range).clamp(0.0, maxs);
                    }
                }
                Drag::ThumbDetails { grab_y, scroll0, thumb_h } => {
                    let view = self.details_view(&g);
                    if let Some((track, _)) = self.scrollbar(view, self.detail_h, self.detail_scroll) {
                        let range = (track.h - thumb_h).max(1) as f32;
                        let maxs = (self.detail_h - view.h as f32).max(0.0);
                        let dy = (y - grab_y) as f32;
                        self.detail_scroll = (scroll0 + dy * maxs / range).clamp(0.0, maxs);
                    }
                }
                Drag::ThumbDiff { grab_y, scroll0, thumb_h } => {
                    let content = self.diff_content_h();
                    if let Some((track, _)) = self.scrollbar(g.diff_body, content, self.diff_scroll) {
                        let range = (track.h - thumb_h).max(1) as f32;
                        let maxs = (content - g.diff_body.h as f32).max(0.0);
                        let dy = (y - grab_y) as f32;
                        self.diff_scroll = (scroll0 + dy * maxs / range).clamp(0.0, maxs);
                    }
                }
            }
            self.invalidate();
            return;
        }

        let h = self.hit_test(x, y);
        if h != self.hover {
            self.hover = h;
            self.invalidate();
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
        if self.hover != Hover::None {
            self.hover = Hover::None;
            self.invalidate();
        }
    }

    pub fn on_wheel(&mut self, x: i32, y: i32, delta: i32) {
        let g = self.geom();
        let step = self.row_h() * 3.0 * (delta as f32 / 120.0);
        if g.refs.contains(x, y) {
            let max = self.max_refs_scroll();
            self.refs_scroll = (self.refs_scroll - step).clamp(0.0, max);
        } else if g.details.contains(x, y) {
            let view = self.details_view(&g);
            let max = (self.detail_h - view.h as f32).max(0.0);
            self.detail_scroll = (self.detail_scroll - step).clamp(0.0, max);
        } else if g.diff.h > 0 && g.diff.contains(x, y) {
            let max = (self.diff_content_h() - g.diff_body.h as f32).max(0.0);
            self.diff_scroll = (self.diff_scroll - step).clamp(0.0, max);
        } else if g.list.contains(x, y) || g.center.contains(x, y) {
            let max = self.max_scroll(g.list.h);
            self.scroll = (self.scroll - step).clamp(0.0, max);
        }
        self.invalidate();
    }

    pub fn on_key(&mut self, vk: usize) {
        let n = self.commits.len();
        match vk {
            VK_F5 => self.reload(),
            VK_ESCAPE => self.close_diff(),
            VK_DOWN => {
                if n > 0 {
                    self.select((self.sel + 1).min(n - 1));
                }
            }
            VK_UP => self.select(self.sel.saturating_sub(1)),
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

    pub fn cursor_kind(&self) -> usize {
        match self.hover {
            Hover::SplitL => IDC_SIZEWE,
            Hover::SplitH => IDC_SIZENS,
            Hover::SplitDiff => {
                if self.geom().diff_side {
                    IDC_SIZEWE
                } else {
                    IDC_SIZENS
                }
            }
            Hover::BtnOpen
            | Hover::BtnRefresh
            | Hover::BtnMin
            | Hover::BtnMax
            | Hover::BtnClose
            | Hover::BtnDiffClose
            | Hover::EmptyOpen
            | Hover::AllRefs
            | Hover::RefRow(_)
            | Hover::FileRow(_)
            | Hover::CopyHash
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
                | Hover::BtnMin
                | Hover::BtnMax
                | Hover::BtnClose
        )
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

    fn copy_hash(&mut self) {
        let Some(hash) = self.sel_hash.clone() else { return };
        let wide = to_wide(&hash);
        unsafe {
            if OpenClipboard(self.hwnd) != 0 {
                EmptyClipboard();
                let bytes = wide.len() * 2;
                let mem = GlobalAlloc(0x0002, bytes);
                if mem != 0 {
                    let p = GlobalLock(mem) as *mut u16;
                    if !p.is_null() {
                        std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                        GlobalUnlock(mem);
                    }
                    SetClipboardData(13, mem);
                }
                CloseClipboard();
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
