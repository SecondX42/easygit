//! Работа с git: всё через штатный `git.exe` (никаких библиотек).

use std::collections::HashMap;
use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use crate::win32::{
    BitmapData, GpRect, PropertyItem, SHCreateMemStream, GdipBitmapLockBits,
    GdipBitmapUnlockBits, GdipCreateBitmapFromStream, GdipDisposeImage,
    GdipGetImageHeight, GdipGetImageWidth, GdipGetPropertyItem, GdipGetPropertyItemSize,
    GdipImageGetFrameCount, GdipImageSelectActiveFrame, IMAGE_LOCK_READ,
    PIXELFORMAT_32BPP_ARGB, PROP_TAG_FRAME_DELAY,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Repo {
    pub root: String,
    pub name: String,
    pub branch: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RefKind {
    Head,
    Remote,
    Tag,
}

#[derive(Clone)]
pub struct RefInfo {
    pub display: String,
    pub kind: RefKind,
    pub current: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChipKind {
    Local,
    Remote,
    Tag,
}

#[derive(Clone)]
pub struct Chip {
    pub text: String,
    pub kind: ChipKind,
}

#[derive(Clone)]
pub struct Commit {
    pub hash: String,
    pub short: String,
    pub parents: Vec<String>,
    pub author: String,
    pub time: i64,
    pub subject: String,
    pub chips: Vec<Chip>,
    pub is_head: bool,
    // раскладка графа
    pub lane: usize,
    pub above: Vec<usize>,
    pub below: Vec<usize>,
    pub pass: Vec<usize>,
}

#[derive(Clone)]
pub struct FileStat {
    pub path: String,
    pub old_path: Option<String>,
    /// Статус из `git show --name-status`: `A`, `M`, `D`, `R`, `T` и т.п.
    pub status: char,
}

#[derive(Clone)]
pub struct Detail {
    pub body: String,
    pub files: Vec<FileStat>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DiffKind {
    Meta,
    Hunk,
    Add,
    Del,
    Ctx,
}

#[derive(Clone)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
    /// Номер строки в старой версии (для `-` и контекста).
    pub old: Option<u32>,
    /// Номер строки в новой версии (для `+` и контекста).
    pub new: Option<u32>,
}

#[derive(Clone, Default)]
pub struct Diff {
    pub lines: Vec<DiffLine>,
    pub added: i64,
    pub removed: i64,
    pub truncated: bool,
    /// Для файлов-картинок: декодированные превью вместо текстового diff.
    pub image: Option<ImageDiff>,
}

/// Уменьшенная копия одной версии картинки: BGRA (32bpp ARGB), готовый к показу.
#[derive(Clone)]
pub struct ImageFrame {
    pub pixels: Vec<u8>,
    /// Длительность кадра в мс (0 — статичная картинка).
    pub delay_ms: u32,
}

#[derive(Clone)]
pub struct ImagePreview {
    /// Исходные размеры файла.
    pub src_w: u32,
    pub src_h: u32,
    /// Размеры превью (не больше лимита по длинной стороне).
    pub w: u32,
    pub h: u32,
    /// Размер blob-а в байтах.
    pub bytes: u64,
    /// Кадры анимации; у статичной картинки ровно один.
    pub frames: Vec<ImageFrame>,
}

/// Картинка в diff: до и после. `*_error` — файл есть, но не декодировался.
#[derive(Clone, Default)]
pub struct ImageDiff {
    pub old: Option<ImagePreview>,
    pub new: Option<ImagePreview>,
    pub old_error: Option<String>,
    pub new_error: Option<String>,
    /// Содержимое не изменилось (например, переименование).
    pub unchanged: bool,
}

fn run(dir: Option<&str>, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("git");
    if let Some(d) = dir {
        cmd.arg("-C").arg(d);
    }
    cmd.args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_PAGER", "cat")
        .env("LC_ALL", "en_US.UTF-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let out = cmd
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("не удалось запустить git: {e}"))?;
    if !out.status.success() {
        let err = decode(&out.stderr);
        let msg = err.lines().next().unwrap_or("").trim().to_string();
        return Err(if msg.is_empty() { "git завершился с ошибкой".into() } else { msg });
    }
    Ok(out.stdout)
}

/// UTF-8, при неудаче — cp1251 (частый случай для старых русских репозиториев).
pub fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => decode_cp1251(bytes),
    }
}

fn decode_cp1251(bytes: &[u8]) -> String {
    const HI: [u16; 128] = [
        0x0402, 0x0403, 0x201A, 0x0453, 0x201E, 0x2026, 0x2020, 0x2021, 0x20AC, 0x2030, 0x0409,
        0x2039, 0x040A, 0x040C, 0x040B, 0x040F, 0x0452, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022,
        0x2013, 0x2014, 0x0000, 0x2122, 0x0459, 0x203A, 0x045A, 0x045C, 0x045B, 0x045F, 0x00A0,
        0x040E, 0x045E, 0x0408, 0x00A4, 0x0490, 0x00A6, 0x00A7, 0x0401, 0x00A9, 0x0404, 0x00AB,
        0x00AC, 0x00AD, 0x00AE, 0x0407, 0x00B0, 0x00B1, 0x0406, 0x0456, 0x0491, 0x00B5, 0x00B6,
        0x00B7, 0x0451, 0x2116, 0x0454, 0x00BB, 0x0458, 0x0405, 0x0455, 0x0457, 0x0410, 0x0411,
        0x0412, 0x0413, 0x0414, 0x0415, 0x0416, 0x0417, 0x0418, 0x0419, 0x041A, 0x041B, 0x041C,
        0x041D, 0x041E, 0x041F, 0x0420, 0x0421, 0x0422, 0x0423, 0x0424, 0x0425, 0x0426, 0x0427,
        0x0428, 0x0429, 0x042A, 0x042B, 0x042C, 0x042D, 0x042E, 0x042F, 0x0430, 0x0431, 0x0432,
        0x0433, 0x0434, 0x0435, 0x0436, 0x0437, 0x0438, 0x0439, 0x043A, 0x043B, 0x043C, 0x043D,
        0x043E, 0x043F, 0x0440, 0x0441, 0x0442, 0x0443, 0x0444, 0x0445, 0x0446, 0x0447, 0x0448,
        0x0449, 0x044A, 0x044B, 0x044C, 0x044D, 0x044E, 0x044F,
    ];
    let mut s = String::with_capacity(bytes.len());
    for &b in bytes {
        if b < 0x80 {
            s.push(b as char);
        } else {
            let cp = HI[(b - 0x80) as usize];
            if cp != 0 {
                if let Some(c) = char::from_u32(cp as u32) {
                    s.push(c);
                }
            }
        }
    }
    s
}

pub fn open(path: &str) -> Result<Repo, String> {
    let mut path = path.trim().trim_matches('"').trim_end_matches(['\\', '/']).to_string();
    // Перетащили файл, а не папку — берём его каталог.
    if let Ok(m) = std::fs::metadata(&path) {
        if m.is_file() {
            if let Some(p) = std::path::Path::new(&path).parent() {
                path = p.to_string_lossy().to_string();
            }
        }
    }
    let root = String::from_utf8_lossy(&run(None, &["-C", &path, "rev-parse", "--show-toplevel"])?)
        .trim()
        .replace('/', "\\");
    if root.is_empty() {
        return Err("это не git-репозиторий".into());
    }
    let name = root
        .trim_end_matches('\\')
        .rsplit('\\')
        .next()
        .unwrap_or(&root)
        .to_string();
    let branch = run(None, &["-C", &root, "symbolic-ref", "--short", "-q", "HEAD"])
        .map(|b| decode(&b).trim().to_string())
        .unwrap_or_default();
    let branch = if branch.is_empty() {
        run(None, &["-C", &root, "rev-parse", "--short", "HEAD"])
            .map(|b| decode(&b).trim().to_string())
            .unwrap_or_else(|_| "—".into())
    } else {
        branch
    };
    Ok(Repo { root, name, branch })
}

pub fn refs(root: &str) -> Result<Vec<RefInfo>, String> {
    let out = run(
        Some(root),
        &[
            "-c", "core.quotepath=false", "for-each-ref",
            "--format=%(refname)%1f%(HEAD)%1f%(objectname)%1e",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )?;
    let text = decode(&out);
    let mut list = Vec::new();
    for rec in text.split('\u{1e}') {
        let rec = rec.trim_matches('\n');
        if rec.trim().is_empty() {
            continue;
        }
        let mut it = rec.split('\u{1f}');
        let full = it.next().unwrap_or("").trim().to_string();
        let head = it.next().unwrap_or("").trim() == "*";
        let _ = it.next(); // objectname больше не нужен
        let (kind, display) = if let Some(n) = full.strip_prefix("refs/heads/") {
            (RefKind::Head, n.to_string())
        } else if let Some(n) = full.strip_prefix("refs/remotes/") {
            if n.ends_with("/HEAD") {
                continue;
            }
            (RefKind::Remote, n.to_string())
        } else if let Some(n) = full.strip_prefix("refs/tags/") {
            (RefKind::Tag, n.to_string())
        } else {
            continue;
        };
        list.push(RefInfo { display, kind, current: head });
    }
    list.sort_by(|a, b| {
        let rank = |k: RefKind| match k {
            RefKind::Head => 0,
            RefKind::Remote => 1,
            RefKind::Tag => 2,
        };
        rank(a.kind)
            .cmp(&rank(b.kind))
            .then_with(|| b.current.cmp(&a.current))
            .then_with(|| a.display.to_lowercase().cmp(&b.display.to_lowercase()))
    });
    Ok(list)
}

pub fn log(root: &str, spec: Option<&str>, refs: &[RefInfo], limit: usize) -> Result<Vec<Commit>, String> {
    let mut args: Vec<String> = vec![
        "-c".into(),
        "core.quotepath=false".into(),
        "log".into(),
        "--date-order".into(),
        "--no-color".into(),
        "--no-show-signature".into(),
        format!("--max-count={limit}"),
        "--format=%H%x1f%P%x1f%an%x1f%at%x1f%D%x1f%s%x1e".into(),
    ];
    match spec {
        Some(s) => args.push(s.to_string()),
        None => args.push("--all".into()),
    }
    let sa: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let out = match run(Some(root), &sa) {
        Ok(o) => o,
        // Пустой репозиторий — коммитов ещё нет, это не ошибка.
        Err(e) if e.contains("does not have any commits") => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let text = decode(&out);

    let mut map: HashMap<&str, RefKind> = HashMap::new();
    for r in refs {
        map.insert(r.display.as_str(), r.kind);
    }

    let mut commits = Vec::new();
    for rec in text.split('\u{1e}') {
        let rec = rec.trim_start_matches(['\n', '\r']);
        if rec.is_empty() {
            continue;
        }
        let f: Vec<&str> = rec.split('\u{1f}').collect();
        if f.len() < 6 {
            continue;
        }
        let hash = f[0].to_string();
        let parents: Vec<String> = f[1].split_whitespace().map(|s| s.to_string()).collect();
        let subject = f[5].lines().next().unwrap_or("").to_string();

        let mut chips: Vec<Chip> = Vec::new();
        let mut is_head = false;
        for part in f[4].split(", ") {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            if part == "HEAD" {
                is_head = true;
                continue;
            }
            if let Some(name) = part.strip_prefix("HEAD -> ") {
                is_head = true;
                chips.push(Chip { text: name.to_string(), kind: ChipKind::Local });
                continue;
            }
            if let Some(name) = part.strip_prefix("tag: ") {
                chips.push(Chip { text: name.to_string(), kind: ChipKind::Tag });
                continue;
            }
            let kind = match map.get(part) {
                Some(RefKind::Head) => ChipKind::Local,
                Some(RefKind::Remote) => ChipKind::Remote,
                Some(RefKind::Tag) => ChipKind::Tag,
                None => {
                    if part.contains('/') {
                        ChipKind::Remote
                    } else {
                        ChipKind::Local
                    }
                }
            };
            chips.push(Chip { text: part.to_string(), kind });
        }
        chips.dedup_by(|a, b| a.text == b.text);

        commits.push(Commit {
            short: hash.chars().take(7).collect(),
            hash,
            parents,
            author: f[2].to_string(),
            time: f[3].parse().unwrap_or(0),
            subject,
            chips,
            is_head,
            lane: 0,
            above: Vec::new(),
            below: Vec::new(),
            pass: Vec::new(),
        });
    }
    Ok(commits)
}

pub fn details(root: &str, hash: &str, merge: bool) -> Result<Detail, String> {
    let body = run(
        Some(root),
        &["-c", "core.quotepath=false", "show", "-s", "--no-color", "--format=%B", hash],
    )
    .map(|b| decode(&b).trim_end().to_string())
    .unwrap_or_default();

    let mut files = Vec::new();
    if !merge {
        // Статус файла (A/M/D/R…) берём из отдельного вывода: numstat его не даёт.
        let mut status: HashMap<String, char> = HashMap::new();
        if let Ok(out) = run(
            Some(root),
            &[
                "-c", "core.quotepath=false", "show", "--name-status", "--format=", "--no-color",
                "-M", hash,
            ],
        ) {
            for line in decode(&out).lines() {
                let mut it = line.split('\t');
                let st = it.next().unwrap_or("").chars().next().unwrap_or('M');
                let first = it.next().unwrap_or("").trim();
                let second = it.next().map(|s| s.trim());
                let key = second.unwrap_or(first);
                if !key.is_empty() {
                    status.insert(key.to_string(), st);
                }
            }
        }
        if let Ok(out) = run(
            Some(root),
            &["-c", "core.quotepath=false", "show", "--numstat", "--format=", "--no-color", "-M", hash],
        ) {
            for line in decode(&out).lines() {
                let parts: Vec<&str> = line.split('\t').collect();
                if parts.len() < 3 {
                    continue;
                }
                let (mut path, mut old) = if parts.len() >= 4 {
                    (parts[3].to_string(), Some(parts[2].to_string()))
                } else {
                    (parts[2].to_string(), None)
                };
                // Упрощённая запись переименования: "old => new"
                if old.is_none() {
                    if let Some((a, b)) = path.split_once(" => ") {
                        old = Some(a.trim().to_string());
                        path = b.trim().to_string();
                    }
                }
                let st = status.get(&path).copied().unwrap_or('M');
                files.push(FileStat { path, old_path: old, status: st });
            }
        }
    } else {
        // У merge-коммита numstat не даёт списка файлов. Сначала пробуем
        // combined-diff (`--cc`), а если он пуст — diff к первому родителю.
        let cc_names = run(
            Some(root),
            &[
                "-c", "core.quotepath=false", "show", "--cc", "--name-only", "--format=", hash,
            ],
        )
        .map(|b| decode(&b))
        .unwrap_or_default();
        let first_parent = run(
            Some(root),
            &[
                "-c", "core.quotepath=false", "show", "-m", "--first-parent",
                "--name-status", "--format=", "--no-color", "-M", hash,
            ],
        )
        .map(|b| parse_name_status(&decode(&b)))
        .unwrap_or_default();
        let names: Vec<&str> = cc_names
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect();
        if names.is_empty() {
            files = first_parent;
        } else {
            // Статусы и старые пути переименований берём из name-status.
            let mut by_path: HashMap<&str, (char, Option<&str>)> = HashMap::new();
            for f in &first_parent {
                by_path.insert(f.path.as_str(), (f.status, f.old_path.as_deref()));
            }
            for name in names {
                if files.iter().any(|f| f.path == name) {
                    continue;
                }
                let (status, old) = by_path.get(name).copied().unwrap_or(('M', None));
                files.push(FileStat {
                    path: name.to_string(),
                    old_path: old.map(|p| p.to_string()),
                    status,
                });
            }
        }
    }
    Ok(Detail { body, files })
}

/// Разбор `--name-status`: `A\tpath`, `R100\told\tnew`, `M\tpath`.
fn parse_name_status(text: &str) -> Vec<FileStat> {
    let mut files = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let mut it = line.split('\t');
        let status = it.next().unwrap_or("").chars().next().unwrap_or('M');
        let first = it.next().unwrap_or("").trim();
        let second = it.next().map(|s| s.trim());
        let (path, old) = match second {
            Some(p) if !p.is_empty() => (p.to_string(), Some(first.to_string())),
            _ => (first.to_string(), None),
        };
        if !path.is_empty() {
            files.push(FileStat { path, old_path: old, status });
        }
    }
    files
}

const DIFF_LIMIT: usize = 8000;
const DIFF_LIMIT_FULL: usize = 20000;
/// Файлы больше этого (в байтах) показываем только с контекстом: полный текст
/// такого файла не нужен, а память и время на его разбор уже заметны.
const FULL_FILE_MAX: u64 = 1_500_000;

fn blob_size(root: &str, spec: &str) -> Option<u64> {
    let out = run(Some(root), &["cat-file", "-s", spec]).ok()?;
    decode(&out).trim().parse().ok()
}

/// Форматы, которые показываем картинкой. WebP идёт через WIC, остальные —
/// через GDI+. SVG намеренно не здесь: это текст, у него обычный diff с
/// XML-подсветкой.
const IMAGE_EXTS: [&str; 9] = ["png", "jpg", "jpeg", "gif", "bmp", "ico", "tif", "tiff", "webp"];
/// Больше этого blob не читаем даже ради превью.
const IMAGE_MAX_BYTES: u64 = 24 * 1024 * 1024;
/// Ограничение исходного растра: 25 Мп ≈ 100 МБ в BGRA — уже перебор.
const IMAGE_MAX_PIXELS: u64 = 25_000_000;
/// Длинная сторона статичного превью: панель diff всё равно уже.
const IMAGE_PREVIEW_MAX: u32 = 1100;
/// Для анимации кадров много — превью мельче, чтобы память не росла.
const ANIM_PREVIEW_MAX: u32 = 720;
/// Больше этого кадров — считаем GIF «слишком длинным» и показываем первый кадр.
const ANIM_MAX_FRAMES: u32 = 300;
/// Общий бюджет пикселей всех кадров анимации (BGRA).
const ANIM_MAX_BYTES: u64 = 48 * 1024 * 1024;
/// GUID `FrameDimensionTime` — ось времени GIF.
const FRAME_DIMENSION_TIME: [u8; 16] = [
    0x6D, 0xBD, 0xED, 0x6A, 0xB5, 0x3F, 0x8A, 0x41, 0x83, 0xA6, 0x7F, 0x45, 0x22, 0x9D, 0xC8,
    0x72,
];

pub fn is_image(path: &str) -> bool {
    path.rsplit('.')
        .next()
        .map(|ext| IMAGE_EXTS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
        .unwrap_or(false)
}

/// Картинки показываем превью, а не текстовым diff: `git show` для бинарника
/// бесполезен. Ищем обе версии — добавленный/удалённый файл даст только одну.
fn image_diff(root: &str, hash: &str, path: &str, old_path: Option<&str>) -> Diff {
    let new_spec = format!("{hash}:{path}");
    let old_name = old_path.filter(|p| *p != path).unwrap_or(path);
    let old_spec = format!("{hash}^:{old_name}");
    let old = image_blob(root, &old_spec, is_webp_path(old_name));
    let new = image_blob(root, &new_spec, is_webp_path(path));

    let mut img = ImageDiff {
        old_error: old.as_ref().and_then(|r| r.as_ref().err().cloned()),
        new_error: new.as_ref().and_then(|r| r.as_ref().err().cloned()),
        old: old.and_then(|r| r.ok()),
        new: new.and_then(|r| r.ok()),
        unchanged: false,
    };
    img.unchanged = match (&img.old, &img.new) {
        (Some(a), Some(b)) => {
            a.src_w == b.src_w
                && a.src_h == b.src_h
                && a.frames.len() == b.frames.len()
                && a.frames.iter().zip(&b.frames).all(|(x, y)| {
                    x.delay_ms == y.delay_ms && x.pixels == y.pixels
                })
        }
        _ => false,
    };
    if img.old.is_none() && img.new.is_none() && img.old_error.is_none() && img.new_error.is_none() {
        img.new_error = Some("Не удалось прочитать изображение".into());
    }

    Diff { image: Some(img), ..Diff::default() }
}

fn is_webp_path(path: &str) -> bool {
    path.rsplit('.')
        .next()
        .map(|ext| ext.eq_ignore_ascii_case("webp"))
        .unwrap_or(false)
}

fn has_webp_magic(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

/// `None` — версии нет; `Some(Err)` — есть, но не читается/не декодируется.
fn image_blob(root: &str, spec: &str, webp: bool) -> Option<Result<ImagePreview, String>> {
    let size = blob_size(root, spec)?;
    if size > IMAGE_MAX_BYTES {
        return Some(Err(format!(
            "Файл слишком велик для предпросмотра ({})",
            crate::util::human_size(size)
        )));
    }
    let bytes = match run(Some(root), &["cat-file", "blob", spec]) {
        Ok(b) => b,
        Err(_) => return Some(Err("Не удалось прочитать файл".into())),
    };
    Some(decode_image(&bytes, webp))
}

unsafe fn stream_release(stream: *mut c_void) {
    if stream.is_null() {
        return;
    }
    // IUnknown::Release — третий слот vtable.
    let vtbl = *(stream as *const *const *const c_void);
    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
        std::mem::transmute(*vtbl.add(2));
    release(stream);
}

/// Декодирует blob: WebP — через WIC (только первый кадр), остальные форматы —
/// средствами GDI+, включая кадры анимированного GIF.
fn decode_image(bytes: &[u8], webp: bool) -> Result<ImagePreview, String> {
    if bytes.is_empty() {
        return Err("Пустой файл".into());
    }
    if webp || has_webp_magic(bytes) {
        return decode_webp_image(bytes);
    }
    unsafe {
        let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
        if stream.is_null() {
            return Err("Не удалось открыть поток изображения".into());
        }
        let mut src: *mut c_void = std::ptr::null_mut();
        if GdipCreateBitmapFromStream(stream, &mut src) != 0 || src.is_null() {
            stream_release(stream);
            return Err("Формат изображения не поддерживается".into());
        }
        let mut src_w = 0u32;
        let mut src_h = 0u32;
        GdipGetImageWidth(src, &mut src_w);
        GdipGetImageHeight(src, &mut src_h);
        if src_w == 0 || src_h == 0 || src_w as u64 * src_h as u64 > IMAGE_MAX_PIXELS {
            GdipDisposeImage(src);
            stream_release(stream);
            return Err("Слишком большое изображение".into());
        }

        // Сколько кадров на оси времени? Для png/jpeg вернётся 1 или ошибка.
        let mut total = 0u32;
        let timed = GdipImageGetFrameCount(src, FRAME_DIMENSION_TIME.as_ptr(), &mut total) == 0
            && total > 1;
        let frame_count = if timed && total <= ANIM_MAX_FRAMES {
            total as usize
        } else {
            1
        };
        let delays = if frame_count > 1 {
            frame_delays(src, total)
        } else {
            Vec::new()
        };
        let (w, h) = if frame_count > 1 {
            anim_preview_dims(src_w, src_h, frame_count)
        } else {
            preview_dims(src_w, src_h, IMAGE_PREVIEW_MAX)
        };

        let rect = GpRect { x: 0, y: 0, width: src_w as i32, height: src_h as i32 };
        let mut frames: Vec<ImageFrame> = Vec::with_capacity(frame_count);
        for i in 0..frame_count {
            if frame_count > 1
                && GdipImageSelectActiveFrame(src, FRAME_DIMENSION_TIME.as_ptr(), i as u32) != 0
            {
                break;
            }
            let mut data = BitmapData::default();
            let lock = GdipBitmapLockBits(
                src,
                &rect,
                IMAGE_LOCK_READ,
                PIXELFORMAT_32BPP_ARGB,
                &mut data,
            );
            if lock != 0 || data.scan0.is_null() {
                break;
            }
            let pixels =
                scale_bgra(data.scan0, src_w as usize, src_h as usize, data.stride, w, h);
            GdipBitmapUnlockBits(src, &mut data);
            let delay_ms = if frame_count > 1 {
                delays.get(i).copied().unwrap_or(100)
            } else {
                0
            };
            frames.push(ImageFrame { pixels, delay_ms });
        }
        GdipDisposeImage(src);
        stream_release(stream);
        if frames.is_empty() {
            return Err("Не удалось прочитать пиксели".into());
        }

        Ok(ImagePreview {
            src_w,
            src_h,
            w: w as u32,
            h: h as u32,
            bytes: bytes.len() as u64,
            frames,
        })
    }
}

/// WebP декодируется через WIC. Анимированный WebP показываем первым кадром:
/// покадровая поддержка тянет за собой метаданные и таймеры, а выгода мала.
fn decode_webp_image(bytes: &[u8]) -> Result<ImagePreview, String> {
    let src = crate::imagedecode::decode_webp(bytes, IMAGE_MAX_PIXELS)?;
    let (w, h) = preview_dims(src.width, src.height, IMAGE_PREVIEW_MAX);
    // WIC отдаёт BGRA с плотным stride; scale_bgra ждёт именно его.
    let stride = (src.width as usize * 4) as i32;
    let pixels = scale_bgra(
        src.pixels.as_ptr(),
        src.width as usize,
        src.height as usize,
        stride,
        w,
        h,
    );
    Ok(ImagePreview {
        src_w: src.width,
        src_h: src.height,
        w: w as u32,
        h: h as u32,
        bytes: bytes.len() as u64,
        frames: vec![ImageFrame { pixels, delay_ms: 0 }],
    })
}

/// Задержки кадров GIF (PropertyTagFrameDelay, единицы — 1/100 с).
fn frame_delays(image: *mut c_void, count: u32) -> Vec<u32> {
    unsafe {
        let mut size = 0u32;
        if GdipGetPropertyItemSize(image, PROP_TAG_FRAME_DELAY, &mut size) != 0 || size < 8 {
            return Vec::new();
        }
        // PropertyItem содержит указатель, поэтому буфер должен быть выровнен.
        let mut buf = vec![0u64; (size as usize + 7) / 8];
        let raw = buf.as_mut_ptr() as *mut u8;
        if GdipGetPropertyItem(image, PROP_TAG_FRAME_DELAY, size, raw) != 0 {
            return Vec::new();
        }
        let item = &*(raw as *const PropertyItem);
        if item.value.is_null() || item.length < 4 {
            return Vec::new();
        }
        let n = (item.length as usize / 4).min(count as usize);
        std::slice::from_raw_parts(item.value as *const u32, n)
            .iter()
            .map(|cs| {
                let ms = (*cs as u64) * 10;
                // 0 в GIF трактуют как 100 мс; слишком быстрые кадры не гоняем.
                if ms == 0 { 100 } else { ms.clamp(20, 10_000) as u32 }
            })
            .collect()
    }
}

fn preview_dims(w: u32, h: u32, max: u32) -> (usize, usize) {
    let longest = w.max(h) as f32;
    if longest <= max as f32 {
        return (w as usize, h as usize);
    }
    let k = max as f32 / longest;
    (
        ((w as f32 * k).round() as usize).max(1),
        ((h as f32 * k).round() as usize).max(1),
    )
}

/// Превью анимации: мельче статичного и вписанное в общий бюджет памяти.
fn anim_preview_dims(w: u32, h: u32, frames: usize) -> (usize, usize) {
    let (mut pw, mut ph) = preview_dims(w, h, ANIM_PREVIEW_MAX);
    while pw as u64 * ph as u64 * 4 * frames as u64 > ANIM_MAX_BYTES
        && (pw > 48 || ph > 48)
    {
        pw = ((pw as f64 * 0.85) as usize).max(1);
        ph = ((ph as f64 * 0.85) as usize).max(1);
        if pw < 48 && ph < 48 {
            break;
        }
    }
    (pw, ph)
}

/// Уменьшение BGRA с усреднением (до 4×4 выборок на пиксель). Без внешних
/// крейтов и без промежуточного полноразмерного Vec.
fn scale_bgra(src: *const u8, sw: usize, sh: usize, stride: i32, dw: usize, dh: usize) -> Vec<u8> {
    let mut out = vec![0u8; dw * dh * 4];
    let abs_stride = stride.unsigned_abs() as usize;
    let flip = stride < 0;
    let x_scale = sw as f32 / dw as f32;
    let y_scale = sh as f32 / dh as f32;
    for dy in 0..dh {
        let y0 = dy as f32 * y_scale;
        let y1 = (dy + 1) as f32 * y_scale;
        let ny = ((y1 - y0).ceil() as usize).clamp(1, 4);
        for dx in 0..dw {
            let x0 = dx as f32 * x_scale;
            let x1 = (dx + 1) as f32 * x_scale;
            let nx = ((x1 - x0).ceil() as usize).clamp(1, 4);
            let (mut b, mut g, mut r, mut a) = (0u32, 0u32, 0u32, 0u32);
            for sy in 0..ny {
                let fy = y0 + (y1 - y0) * (sy as f32 + 0.5) / ny as f32;
                let row = (fy as usize).min(sh - 1);
                let row = if flip { sh - 1 - row } else { row };
                for sx in 0..nx {
                    let fx = x0 + (x1 - x0) * (sx as f32 + 0.5) / nx as f32;
                    let col = (fx as usize).min(sw - 1);
                    let off = row * abs_stride + col * 4;
                    // Строки буфера GDI+ валидны на время блокировки.
                    let (pb, pg, pr, pa) = unsafe {
                        let p = src.add(off);
                        (p.read(), p.add(1).read(), p.add(2).read(), p.add(3).read())
                    };
                    b += pb as u32;
                    g += pg as u32;
                    r += pr as u32;
                    a += pa as u32;
                }
            }
            let n = (nx * ny) as u32;
            let o = (dy * dw + dx) * 4;
            out[o] = (b / n) as u8;
            out[o + 1] = (g / n) as u8;
            out[o + 2] = (r / n) as u8;
            out[o + 3] = (a / n) as u8;
        }
    }
    out
}

/// Unified-diff одного файла в коммите. Для переименований передаём и старый
/// путь: pathspec по новому имени не всегда находит пару для `-M`.
///
/// По умолчанию запрашиваем файл целиком (`--unified` с огромным контекстом):
/// так в панели виден весь файл, а изменения лишь подсвечены. Для больших
/// файлов откатываемся к обычным трём строкам контекста.
///
/// У merge-коммита строим combined-diff (`--cc`), а для файлов, изменённых
/// только одной стороной, — обычный diff к первому родителю.
pub fn diff(
    root: &str,
    hash: &str,
    path: &str,
    old_path: Option<&str>,
    merge: bool,
) -> Result<Diff, String> {
    if is_image(path) {
        return Ok(image_diff(root, hash, path, old_path));
    }
    let full = blob_size(root, &format!("{hash}:{path}"))
        .map(|n| n <= FULL_FILE_MAX)
        .unwrap_or(true);
    let limit = if full { DIFF_LIMIT_FULL } else { DIFF_LIMIT };
    if merge {
        return diff_merge(root, hash, path, old_path, full, limit);
    }
    let out = match diff_raw(root, hash, path, old_path, full) {
        Ok(o) if !o.is_empty() => o,
        other => {
            if let Some(old) = old_path.filter(|o| *o != path) {
                if let Ok(o) = diff_raw(root, hash, old, None, full) {
                    if !o.is_empty() {
                        return Ok(parse_diff(&decode(&o), limit));
                    }
                }
            }
            other?
        }
    };
    Ok(parse_diff(&decode(&out), limit))
}

fn diff_merge(
    root: &str,
    hash: &str,
    path: &str,
    old_path: Option<&str>,
    full: bool,
    limit: usize,
) -> Result<Diff, String> {
    // `--cc` показывает изменения сразу относительно всех родителей. Если
    // хунков нет (файл изменён только одной стороной), берём diff к первому.
    if let Ok(out) = combined_raw(root, hash, path, old_path, full) {
        if !out.is_empty() {
            let d = parse_combined_diff(&decode(&out), limit);
            if d.lines.iter().any(|l| l.kind == DiffKind::Hunk) {
                return Ok(d);
            }
        }
    }
    let out = match diff_raw_first_parent(root, hash, path, old_path, full) {
        Ok(o) if !o.is_empty() => o,
        other => {
            if let Some(old) = old_path.filter(|o| *o != path) {
                if let Ok(o) = diff_raw_first_parent(root, hash, old, None, full) {
                    if !o.is_empty() {
                        return Ok(parse_diff(&decode(&o), limit));
                    }
                }
            }
            other?
        }
    };
    Ok(parse_diff(&decode(&out), limit))
}

fn diff_raw(
    root: &str,
    hash: &str,
    path: &str,
    old_path: Option<&str>,
    full: bool,
) -> Result<Vec<u8>, String> {
    let mut args: Vec<String> = vec![
        "-c".into(),
        "core.quotepath=false".into(),
        "show".into(),
        "--no-color".into(),
        "--no-ext-diff".into(),
        "--format=".into(),
        format!("--unified={}", if full { 1_000_000 } else { 3 }),
        "-M".into(),
        hash.into(),
        "--".into(),
        path.into(),
    ];
    if let Some(old) = old_path {
        if old != path {
            args.push(old.into());
        }
    }
    let sa: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run(Some(root), &sa)
}

/// Combined-diff merge-коммита для одного файла.
fn combined_raw(
    root: &str,
    hash: &str,
    path: &str,
    old_path: Option<&str>,
    full: bool,
) -> Result<Vec<u8>, String> {
    let mut args: Vec<String> = vec![
        "-c".into(),
        "core.quotepath=false".into(),
        "show".into(),
        "--cc".into(),
        "--no-color".into(),
        "--no-ext-diff".into(),
        "--format=".into(),
        format!("--unified={}", if full { 1_000_000 } else { 3 }),
        "-M".into(),
        hash.into(),
        "--".into(),
        path.into(),
    ];
    if let Some(old) = old_path {
        if old != path {
            args.push(old.into());
        }
    }
    let sa: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run(Some(root), &sa)
}

/// Diff merge-коммита только к первому родителю (fallback, если `--cc` пуст).
fn diff_raw_first_parent(
    root: &str,
    hash: &str,
    path: &str,
    old_path: Option<&str>,
    full: bool,
) -> Result<Vec<u8>, String> {
    let mut args: Vec<String> = vec![
        "-c".into(),
        "core.quotepath=false".into(),
        "show".into(),
        "-m".into(),
        "--first-parent".into(),
        "--no-color".into(),
        "--no-ext-diff".into(),
        "--format=".into(),
        format!("--unified={}", if full { 1_000_000 } else { 3 }),
        "-M".into(),
        hash.into(),
        "--".into(),
        path.into(),
    ];
    if let Some(old) = old_path {
        if old != path {
            args.push(old.into());
        }
    }
    let sa: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run(Some(root), &sa)
}

fn parse_hunk_header(line: &str) -> Option<(u32, u32)> {
    let mut nums = Vec::new();
    for tok in line.split_whitespace() {
        if let Some(body) = tok.strip_prefix('-').or_else(|| tok.strip_prefix('+')) {
            let n = body.split(',').next().unwrap_or("").parse::<u32>().ok()?;
            nums.push(n);
            if nums.len() == 2 {
                return Some((nums[0], nums[1]));
            }
        }
    }
    None
}

fn parse_diff(text: &str, limit: usize) -> Diff {
    let mut d = Diff::default();
    let mut in_hunk = false;
    let (mut old_n, mut new_n) = (0u32, 0u32);

    for raw in text.lines() {
        if d.lines.len() >= limit {
            d.truncated = true;
            break;
        }
        let line = raw.trim_end_matches('\r');
        if line.starts_with("diff --git ") {
            in_hunk = false;
        }
        // Служебный заголовок файла уже виден в шапке панели — не дублируем.
        if !in_hunk
            && (line.starts_with("diff --git ")
                || line.starts_with("index ")
                || line.starts_with("--- ")
                || line.starts_with("+++ "))
        {
            continue;
        }

        let (kind, old, new, body) = if line.starts_with("@@") {
            in_hunk = true;
            if let Some((o, n)) = parse_hunk_header(line) {
                old_n = o;
                new_n = n;
            }
            (DiffKind::Hunk, None, None, line.to_string())
        } else if in_hunk && line.starts_with('+') {
            let n = new_n;
            new_n += 1;
            d.added += 1;
            (DiffKind::Add, None, Some(n), line[1..].to_string())
        } else if in_hunk && line.starts_with('-') {
            let n = old_n;
            old_n += 1;
            d.removed += 1;
            (DiffKind::Del, Some(n), None, line[1..].to_string())
        } else if in_hunk && line.starts_with(' ') {
            let o = old_n;
            let n = new_n;
            old_n += 1;
            new_n += 1;
            (DiffKind::Ctx, Some(o), Some(n), line[1..].to_string())
        } else {
            (DiffKind::Meta, None, None, line.to_string())
        };

        d.lines.push(DiffLine { kind, text: body, old, new });
    }

    d
}

/// Номера строк из combined-заголовка `@@@ -a,b -c,d +e,f @@@`:
/// берём первый диапазон старой версии и диапазон новой.
fn parse_combined_hunk_header(line: &str) -> Option<(u32, u32)> {
    let mut old = None;
    let mut new = None;
    for tok in line.split_whitespace() {
        if tok.starts_with("@@") {
            continue;
        }
        if let Some(body) = tok.strip_prefix('-') {
            if old.is_none() {
                old = body.split(',').next().unwrap_or("").parse::<u32>().ok();
            }
        } else if let Some(body) = tok.strip_prefix('+') {
            if new.is_none() {
                new = body.split(',').next().unwrap_or("").parse::<u32>().ok();
            }
        }
    }
    Some((old?, new?))
}

/// Число родителей в combined-диффе — количество диапазонов `-` в заголовке.
fn combined_prefix_len(line: &str) -> usize {
    let mut n = 0;
    for tok in line.split_whitespace().skip(1) {
        if tok.starts_with('-') {
            n += 1;
        } else {
            break;
        }
    }
    n.max(1)
}

/// Разбор combined-диффа merge-коммита: у каждой строки тела префикс из N
/// символов (N — число родителей). Плюс в префиксе — добавление (хотя бы к
/// одному родителю), минус — удаление, иначе контекст. Номера ведём по первому
/// родителю и новой версии, последовательно и приблизительно — этого хватает
/// для подсветки и счётчиков.
fn parse_combined_diff(text: &str, limit: usize) -> Diff {
    let mut d = Diff::default();
    let mut in_hunk = false;
    let mut parents = 2usize;
    let (mut old_n, mut new_n) = (0u32, 0u32);

    for raw in text.lines() {
        if d.lines.len() >= limit {
            d.truncated = true;
            break;
        }
        let line = raw.trim_end_matches('\r');
        if line.starts_with("diff --cc ") || line.starts_with("diff --combined ") {
            in_hunk = false;
        }
        // Служебный заголовок файла уже виден в шапке панели — не дублируем.
        if !in_hunk
            && (line.starts_with("diff --cc ")
                || line.starts_with("diff --combined ")
                || line.starts_with("index ")
                || line.starts_with("--- ")
                || line.starts_with("+++ "))
        {
            continue;
        }
        if line.starts_with("@@@") {
            in_hunk = true;
            parents = combined_prefix_len(line);
            if let Some((o, n)) = parse_combined_hunk_header(line) {
                old_n = o;
                new_n = n;
            }
            d.lines.push(DiffLine {
                kind: DiffKind::Hunk,
                text: line.to_string(),
                old: None,
                new: None,
            });
            continue;
        }
        if !in_hunk {
            d.lines.push(DiffLine {
                kind: DiffKind::Meta,
                text: line.to_string(),
                old: None,
                new: None,
            });
            continue;
        }
        // Строка короче префикса — служебная, а не тело хунка.
        if line.len() < parents {
            d.lines.push(DiffLine {
                kind: DiffKind::Meta,
                text: line.to_string(),
                old: None,
                new: None,
            });
            continue;
        }
        let prefix = &line.as_bytes()[..parents];
        // Не служебная ли это строка (`\ No newline…` и т.п.)?
        if !prefix.iter().all(|&b| b == b'+' || b == b'-' || b == b' ') {
            d.lines.push(DiffLine {
                kind: DiffKind::Meta,
                text: line.to_string(),
                old: None,
                new: None,
            });
            continue;
        }
        let body = line[parents..].to_string();
        let (kind, old, new) = if prefix.contains(&b'+') {
            let n = new_n;
            new_n += 1;
            d.added += 1;
            (DiffKind::Add, None, Some(n))
        } else if prefix.contains(&b'-') {
            let o = old_n;
            old_n += 1;
            d.removed += 1;
            (DiffKind::Del, Some(o), None)
        } else {
            let o = old_n;
            let n = new_n;
            old_n += 1;
            new_n += 1;
            (DiffKind::Ctx, Some(o), Some(n))
        };
        d.lines.push(DiffLine { kind, text: body, old, new });
    }

    d
}
