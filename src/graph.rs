//! Раскладка графа коммитов по «дорожкам» (lanes).

use crate::git::Commit;

/// Заполняет lane/above/below/pass для списка коммитов (в порядке вывода git log).
/// Возвращает максимальное число дорожек.
pub fn layout(commits: &mut [Commit]) -> usize {
    let mut lanes: Vec<Option<String>> = Vec::new();
    let mut max_lane = 0usize;

    for i in 0..commits.len() {
        let hash = commits[i].hash.clone();

        // дорожки, которые ждут этот коммит (ветвление/слияние сверху)
        let above: Vec<usize> = lanes
            .iter()
            .enumerate()
            .filter(|(_, l)| l.as_deref() == Some(hash.as_str()))
            .map(|(idx, _)| idx)
            .collect();

        let primary = if above.is_empty() {
            // вершина новой ветки — берём свободную дорожку (входящей линии сверху нет)
            match lanes.iter().position(|l| l.is_none()) {
                Some(i) => i,
                None => {
                    lanes.push(None);
                    lanes.len() - 1
                }
            }
        } else {
            above[0]
        };

        // освобождаем занятые этим коммитом дорожки
        for &l in &above {
            lanes[l] = None;
        }

        // расставляем родителей
        let parents = commits[i].parents.clone();
        let mut below: Vec<usize> = Vec::with_capacity(parents.len());
        for (k, p) in parents.iter().enumerate() {
            if k == 0 {
                lanes[primary] = Some(p.clone());
                below.push(primary);
            } else if let Some(l) = lanes.iter().position(|x| x.as_deref() == Some(p.as_str())) {
                below.push(l);
            } else {
                let idx = match lanes.iter().position(|l| l.is_none()) {
                    Some(i) => i,
                    None => {
                        lanes.push(None);
                        lanes.len() - 1
                    }
                };
                lanes[idx] = Some(p.clone());
                below.push(idx);
            }
        }

        // сквозные дорожки: заняты и не относятся к этому коммиту
        let pass: Vec<usize> = lanes
            .iter()
            .enumerate()
            .filter(|(idx, l)| l.is_some() && !below.contains(idx))
            .map(|(idx, _)| idx)
            .collect();

        for &l in above.iter().chain(below.iter()).chain(pass.iter()) {
            max_lane = max_lane.max(l);
        }

        let c = &mut commits[i];
        c.lane = primary;
        c.above = above;
        c.below = below;
        c.pass = pass;

        // подрезаем хвост из пустых дорожек
        while lanes.last().map(|l| l.is_none()).unwrap_or(false) {
            lanes.pop();
        }
    }

    max_lane + 1
}
