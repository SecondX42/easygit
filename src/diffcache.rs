//! Кеш уже просмотренных diff. Ключ — коммит, путь и старый путь
//! (переименование влияет на запрос), поэтому повторный клик по файлу
//! не запускает git и не показывает «Загрузка…».
//!
//! Записи живут ограниченное время: картинки и GIF занимают мегабайты, и
//! держать их в памяти, когда пользователь уже ушёл на другую задачу, незачем.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crate::git::Diff;

/// Больше этого diff-ов не держим: старые вытесняются по порядку вставки.
const LIMIT: usize = 24;
/// Текстовый diff без обращений живёт 5 минут.
const TTL_TEXT: Duration = Duration::from_secs(5 * 60);
/// Картинки (особенно многокадровые GIF) — 45 секунд.
const TTL_IMAGE: Duration = Duration::from_secs(45);
/// Общий бюджет памяти кеша.
const MAX_BYTES: usize = 24 * 1024 * 1024;

type Key = (String, String, Option<String>);

struct Entry {
    diff: Diff,
    bytes: usize,
    used: Instant,
    image: bool,
}

pub struct DiffCache {
    map: HashMap<Key, Entry>,
    order: VecDeque<Key>,
    bytes: usize,
}

impl DiffCache {
    pub fn new() -> DiffCache {
        DiffCache { map: HashMap::new(), order: VecDeque::new(), bytes: 0 }
    }

    /// Достать diff и продлить ему жизнь (вытесняется самый старый).
    pub fn get(&mut self, hash: &str, path: &str, old_path: Option<&str>) -> Option<Diff> {
        self.prune();
        let key = key(hash, path, old_path);
        let entry = self.map.get_mut(&key)?;
        entry.used = Instant::now();
        let diff = entry.diff.clone();
        if let Some(pos) = self.order.iter().position(|k| k == &key) {
            self.order.remove(pos);
        }
        self.order.push_back(key);
        Some(diff)
    }

    pub fn insert(&mut self, hash: &str, path: &str, old_path: Option<&str>, diff: Diff) {
        self.prune();
        let key = key(hash, path, old_path);
        let bytes = diff_bytes(&diff);
        let image = diff.image.is_some();
        if let Some(old) = self.map.remove(&key) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
            if let Some(pos) = self.order.iter().position(|k| k == &key) {
                self.order.remove(pos);
            }
        }
        self.map.insert(
            key.clone(),
            Entry { diff, bytes, used: Instant::now(), image },
        );
        self.order.push_back(key);
        self.bytes += bytes;
        self.trim();
    }

    /// Убрать просроченные записи и лишний вес. Вызывается при каждом
    /// обращении и по таймеру, чтобы память освобождалась и в простое.
    pub fn prune(&mut self) {
        let now = Instant::now();
        let mut dead: Vec<Key> = Vec::new();
        for (key, entry) in &self.map {
            let ttl = if entry.image { TTL_IMAGE } else { TTL_TEXT };
            if now.duration_since(entry.used) >= ttl {
                dead.push(key.clone());
            }
        }
        for key in dead {
            self.remove_key(&key);
        }
        self.trim();
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
        self.bytes = 0;
    }

    fn trim(&mut self) {
        while !self.order.is_empty() && (self.order.len() > LIMIT || self.bytes > MAX_BYTES) {
            let Some(old) = self.order.pop_front() else { break };
            if let Some(entry) = self.map.remove(&old) {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
            }
        }
    }

    fn remove_key(&mut self, key: &Key) {
        if let Some(entry) = self.map.remove(key) {
            self.bytes = self.bytes.saturating_sub(entry.bytes);
        }
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
    }
}

/// Приблизительный вес diff: текст строк и все пиксели превью картинок.
fn diff_bytes(d: &Diff) -> usize {
    let mut bytes = 256;
    for line in &d.lines {
        bytes += line.text.len() + 48;
    }
    if let Some(img) = &d.image {
        for preview in [&img.old, &img.new].into_iter().flatten() {
            bytes += 128;
            for frame in &preview.frames {
                bytes += frame.pixels.len() + 32;
            }
        }
    }
    bytes
}

fn key(hash: &str, path: &str, old_path: Option<&str>) -> Key {
    (hash.to_string(), path.to_string(), old_path.map(|p| p.to_string()))
}
