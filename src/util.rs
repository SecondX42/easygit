//! Мелкие утилиты: время, числа, конфиг.

use crate::win32::*;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// «00:29» — время суток для отметки «обновлено».
pub fn clock(t: SystemTime) -> String {
    let ts = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let st = local_time(ts);
    format!("{:02}:{:02}", st.wHour, st.wMinute)
}

pub fn plural(n: i64, one: &str, few: &str, many: &str) -> String {
    let n_abs = n.abs() % 100;
    let n1 = n.abs() % 10;
    let word = if n_abs >= 11 && n_abs <= 14 {
        many
    } else if n1 == 1 {
        one
    } else if (2..=4).contains(&n1) {
        few
    } else {
        many
    };
    format!("{n} {word}")
}


/// Размер файла для шапки превью: «840 Б», «245 КБ», «3.1 МБ».
pub fn human_size(n: u64) -> String {
    const KB: f64 = 1024.0;
    if n < 1024 {
        return format!("{n} Б");
    }
    let kb = n as f64 / KB;
    if kb < 1024.0 {
        return format!("{kb:.0} КБ");
    }
    format!("{:.1} МБ", kb / KB)
}

/// Короткое относительное время для списка: «5 мин», «3 дн».
pub fn relative_short(ts: i64) -> String {
    let d = now_unix() - ts;
    if d < 60 {
        "сейчас".into()
    } else if d < 3600 {
        format!("{} мин", d / 60)
    } else if d < 86_400 {
        format!("{} ч", d / 3600)
    } else if d < 86_400 * 30 {
        format!("{} дн", d / 86_400)
    } else if d < 86_400 * 365 {
        format!("{} мес", d / (86_400 * 30))
    } else {
        format!("{} г", d / (86_400 * 365))
    }
}

/// Компактная метка для колонки времени: «12.03 14:22», а для другого года —
/// «12.03.24» (коммиты годовалой давности редко нужны по минутам).
pub fn compact_time(ts: i64) -> String {
    let st = local_time(ts);
    if st.wYear == local_time(now_unix()).wYear {
        format!("{:02}.{:02} {:02}:{:02}", st.wDay, st.wMonth, st.wHour, st.wMinute)
    } else {
        format!("{:02}.{:02}.{:02}", st.wDay, st.wMonth, st.wYear % 100)
    }
}

pub fn local_time(ts: i64) -> SYSTEMTIME {
    // unix -> FILETIME
    let ft_ticks: u64 = (ts as u64 + 11_644_473_600) * 10_000_000;
    let mut ft = FILETIME {
        dwLowDateTime: (ft_ticks & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (ft_ticks >> 32) as u32,
    };
    let mut sys = SYSTEMTIME::default();
    unsafe {
        FileTimeToSystemTime(&mut ft, &mut sys);
        let mut local = SYSTEMTIME::default();
        if SystemTimeToTzSpecificLocalTime(std::ptr::null(), &sys, &mut local) != 0 {
            return local;
        }
    }
    sys
}

#[link(name = "kernel32")]
extern "system" {
    fn FileTimeToSystemTime(ft: *const FILETIME, st: *mut SYSTEMTIME) -> BOOL;
}

fn appdata_dir() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    let dir = std::path::PathBuf::from(base).join("EasyGit");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir)
}

pub fn load_last_repo() -> Option<String> {
    let p = appdata_dir()?.join("last_repo.txt");
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn save_last_repo(path: &str) {
    if let Some(dir) = appdata_dir() {
        let _ = std::fs::write(dir.join("last_repo.txt"), path);
    }
}

/// Настройки интерфейса. Хранятся простым текстом в `%APPDATA%\EasyGit`;
/// неизвестные ключи игнорируются, поэтому файл можно править руками.
#[derive(Clone, Copy)]
pub struct Settings {
    pub wrap: bool,
    pub syntax: bool,
    pub minimap: bool,
    pub tooltips: bool,
    /// Анимации интерфейса: плавная прокрутка и мигание каретки.
    pub animations: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { wrap: true, syntax: true, minimap: true, tooltips: true, animations: true }
    }
}

pub fn load_settings() -> Settings {
    let mut s = Settings::default();
    let Some(dir) = appdata_dir() else { return s };
    let Ok(text) = std::fs::read_to_string(dir.join("settings.txt")) else { return s };
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let on = matches!(value.trim(), "1" | "true" | "on");
        match key.trim() {
            "wrap" => s.wrap = on,
            "syntax" => s.syntax = on,
            "minimap" => s.minimap = on,
            "tooltips" => s.tooltips = on,
            // `smooth` — старое имя ключа, читаем для совместимости.
            "animations" | "smooth" => s.animations = on,
            _ => {}
        }
    }
    s
}

pub fn save_settings(s: &Settings) {
    if let Some(dir) = appdata_dir() {
        let text = format!(
            "wrap={}\nsyntax={}\nminimap={}\ntooltips={}\nanimations={}\n",
            s.wrap as u8, s.syntax as u8, s.minimap as u8, s.tooltips as u8, s.animations as u8
        );
        let _ = std::fs::write(dir.join("settings.txt"), text);
    }
}
