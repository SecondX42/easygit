//! Кеш уже просмотренных diff. Ключ — коммит, путь и старый путь
//! (переименование влияет на запрос), поэтому повторный клик по файлу
//! не запускает git и не показывает «Загрузка…».

use std::collections::{HashMap, VecDeque};

use crate::git::Diff;

/// Больше этого diff-ов не держим: старые вытесняются по порядку вставки.
const LIMIT: usize = 64;

type Key = (String, String, Option<String>);

pub struct DiffCache {
    map: HashMap<Key, Diff>,
    order: VecDeque<Key>,
}

impl DiffCache {
    pub fn new() -> DiffCache {
        DiffCache { map: HashMap::new(), order: VecDeque::new() }
    }

    /// Достать diff и продлить ему жизнь (вытесняется самый старый).
    pub fn get(&mut self, hash: &str, path: &str, old_path: Option<&str>) -> Option<Diff> {
        let key = key(hash, path, old_path);
        let diff = self.map.get(&key)?.clone();
        if let Some(pos) = self.order.iter().position(|k| k == &key) {
            self.order.remove(pos);
            self.order.push_back(key);
        }
        Some(diff)
    }

    pub fn insert(&mut self, hash: &str, path: &str, old_path: Option<&str>, diff: Diff) {
        let key = key(hash, path, old_path);
        if self.map.contains_key(&key) {
            self.map.insert(key, diff);
            return;
        }
        self.map.insert(key.clone(), diff);
        self.order.push_back(key);
        while self.order.len() > LIMIT {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

fn key(hash: &str, path: &str, old_path: Option<&str>) -> Key {
    (hash.to_string(), path.to_string(), old_path.map(|p| p.to_string()))
}
