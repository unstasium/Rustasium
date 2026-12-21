// ui/screens/title.rs — layouts du menu principal (TitleScreen) et du menu pause.
use crate::ui::rect_u;

/// Layout du menu principal (TitleScreen) — coordonnées Vanilla exactes.
/// `l = height/4 + 48`, rangée du bas à `l + 72 + 12`.
pub struct MainMenuLayout {
    pub single: [f32; 4],
    pub multi: [f32; 4],
    pub realms: [f32; 4],
    pub options: [f32; 4],
    pub quit: [f32; 4],
    pub lang: [f32; 4],
    pub access: [f32; 4],
}

impl MainMenuLayout {
    pub fn new(gw: f32, gh: f32, scale: f32) -> Self {
        let cx = gw / 2.0;
        let l = gh / 4.0 + 48.0;
        let row_y = l + 72.0 + 12.0;
        Self {
            single: rect_u(cx - 100.0, l, 200.0, 20.0, scale),
            multi: rect_u(cx - 100.0, l + 24.0, 200.0, 20.0, scale),
            realms: rect_u(cx - 100.0, l + 48.0, 200.0, 20.0, scale),
            lang: rect_u(cx - 124.0, row_y, 20.0, 20.0, scale),
            options: rect_u(cx - 100.0, row_y, 98.0, 20.0, scale),
            quit: rect_u(cx + 2.0, row_y, 98.0, 20.0, scale),
            access: rect_u(cx + 104.0, row_y, 20.0, 20.0, scale),
        }
    }
}

/// Layout du menu pause
pub struct PauseLayout {
    pub back: [f32; 4],
    pub options: [f32; 4],
    pub quit: [f32; 4],
}

impl PauseLayout {
    pub fn new(gw: f32, gh: f32, scale: f32) -> Self {
        let cx = gw / 2.0;
        let i = gh / 4.0 + 48.0;
        let bw = 200.0;
        let bh = 20.0;
        Self {
            back: rect_u(cx - bw / 2.0, i, bw, bh, scale),
            options: rect_u(cx - bw / 2.0, i + 24.0, bw, bh, scale),
            quit: rect_u(cx - bw / 2.0, i + 48.0, bw, bh, scale),
        }
    }
}
