//! Работа с git: всё через штатный `git.exe` (никаких библиотек).

use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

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
    pub added: i64,
    pub removed: i64,
    pub merge: bool,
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
    let mut added = 0i64;
    let mut removed = 0i64;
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
                let a: i64 = parts[0].parse().unwrap_or(0);
                let d: i64 = parts[1].parse().unwrap_or(0);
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
                added += a;
                removed += d;
                files.push(FileStat { path, old_path: old, status: st });
            }
        }
    }
    Ok(Detail { body, files, added, removed, merge })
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

/// Unified-diff одного файла в коммите. Для переименований передаём и старый
/// путь: pathspec по новому имени не всегда находит пару для `-M`.
///
/// По умолчанию запрашиваем файл целиком (`--unified` с огромным контекстом):
/// так в панели виден весь файл, а изменения лишь подсвечены. Для больших
/// файлов откатываемся к обычным трём строкам контекста.
pub fn diff(root: &str, hash: &str, path: &str, old_path: Option<&str>) -> Result<Diff, String> {
    let full = blob_size(root, &format!("{hash}:{path}"))
        .map(|n| n <= FULL_FILE_MAX)
        .unwrap_or(true);
    let limit = if full { DIFF_LIMIT_FULL } else { DIFF_LIMIT };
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
