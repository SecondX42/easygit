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


/// «5 минут назад», «вчера» и т.п.
pub fn relative(ts: i64) -> String {
    let now = now_unix();
    let d = now - ts;
    if d < 0 {
        return "только что".into();
    }
    let (n, one, few, many) = if d < 60 {
        (d, "секунду", "секунды", "секунд")
    } else if d < 3600 {
        (d / 60, "минуту", "минуты", "минут")
    } else if d < 86_400 {
        (d / 3600, "час", "часа", "часов")
    } else if d < 86_400 * 30 {
        (d / 86_400, "день", "дня", "дней")
    } else if d < 86_400 * 365 {
        (d / (86_400 * 30), "месяц", "месяца", "месяцев")
    } else {
        (d / (86_400 * 365), "год", "года", "лет")
    };
    if d < 60 {
        return "только что".into();
    }
    // «2 минуты назад» — родительный падеж после «назад» не нужен: «2 минуты назад»
    let word = {
        let a = n % 100;
        let b = n % 10;
        if a >= 11 && a <= 14 {
            many
        } else if b == 1 {
            one
        } else if (2..=4).contains(&b) {
            few
        } else {
            many
        }
    };
    format!("{n} {word} назад")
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

/// Локальное время: «12.03.2024, 14:22».
pub fn absolute(ts: i64) -> String {
    let st = local_time(ts);
    format!(
        "{:02}.{:02}.{}, {:02}:{:02}",
        st.wDay, st.wMonth, st.wYear, st.wHour, st.wMinute
    )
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
