//! Цвета и метрики. Все цвета — ARGB (0xAARRGGBB).

pub const BG: u32 = 0xFF0F1216; // фон окна
pub const PANEL: u32 = 0xFF15191F; // боковые панели
pub const PANEL_2: u32 = 0xFF12161B; // центр
pub const PANEL_TOP: u32 = 0xFF171C23; // шапка/подвал
pub const LINE: u32 = 0xFF232A34;
pub const LINE_SOFT: u32 = 0xFF1B212A;

pub const TEXT: u32 = 0xFFE8ECF3;
pub const TEXT_DIM: u32 = 0xFF98A2B3;
pub const TEXT_FAINT: u32 = 0xFF68717F;

pub const ACCENT: u32 = 0xFF5B9DFF;
pub const ACCENT_SOFT: u32 = 0xFF27456F;

pub const SEL: u32 = 0xFF212936;
pub const HOVER: u32 = 0xFF191E26;
pub const BTN: u32 = 0xFF242C38;
pub const BTN_HOVER: u32 = 0xFF2E3848;

pub const GREEN: u32 = 0xFF69C983;
pub const RED: u32 = 0xFFE4737F;
pub const CLOSE_HOVER: u32 = 0xFFC42B1C;
pub const YELLOW: u32 = 0xFFDFC078;

pub const SCROLL_THUMB: u32 = 0xFF39424F;
pub const SCROLL_THUMB_HOVER: u32 = 0xFF4B5566;

/// Палитра веток (lane-ов).
pub const LANE: [u32; 8] = [
    0xFF6FA8FF, // синий
    0xFFE8A33D, // оранжевый
    0xFF7ED08A, // зелёный
    0xFFE07AC6, // розовый
    0xFFC9B44A, // жёлтый
    0xFF62CFC6, // бирюзовый
    0xFFB394F0, // фиолетовый
    0xFFE2703A, // красный
];

pub fn lane_color(lane: usize) -> u32 {
    LANE[lane % LANE.len()]
}

/// Линейное смешивание цветов: t=0 → a, t=1 → b.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |sh: u32| -> u32 {
        let x = ((a >> sh) & 0xFF) as f32;
        let y = ((b >> sh) & 0xFF) as f32;
        ((x + (y - x) * t).round() as u32) & 0xFF
    };
    let alpha = ((a >> 24) & 0xFF) as u32;
    (alpha << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// Полупрозрачный вариант цвета поверх фона (просто как сплошной).
pub fn tint(color: u32, bg: u32, alpha: f32) -> u32 {
    mix(bg, color, alpha)
}

// Метрики (логические пиксели при 100% масштабе)
pub const HEADER_H: f32 = 46.0;
pub const FOOTER_H: f32 = 24.0;
pub const ROW_H: f32 = 29.0;
pub const LANE_W: f32 = 17.0;
pub const LEFT_W: f32 = 240.0;
pub const LEFT_MIN: f32 = 190.0;
pub const LEFT_MAX: f32 = 420.0;
pub const DETAILS_W: f32 = 320.0;
pub const DETAILS_MIN_W: f32 = 260.0;
pub const DETAILS_MAX_W: f32 = 520.0;
pub const DIFF_MIN: f32 = 150.0;
pub const DIFF_DEFAULT: f32 = 340.0;
pub const DIFF_W_RATIO: f32 = 0.45;
pub const DIFF_MIN_W: f32 = 320.0;
pub const DIFF_MAX_W: f32 = 720.0;
pub const LIST_MIN_W: f32 = 300.0;
/// Минимальная ширина центра, при которой diff показывается справа, а не снизу.
pub const DIFF_SIDE_MIN: f32 = 900.0;
pub const PAD: f32 = 12.0;
