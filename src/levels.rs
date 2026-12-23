//! The sign of a Steam level: a ring whose colour changes every ten levels, from level 100 on - the
//! pictures of Steam, a new one every hundred.

use crate::theme::QuietImage;
use eframe::egui::{self, Color32};

/// Pictures of levels 100, 200, 300...: ten signs of 32 points one under another, one for each ten.
#[rustfmt::skip]
const SHEETS: &[&str] = &[
    "hexagons", "shields", "books", "chevrons", "circle2", "angle", "flag", "wings", "arrows", "crystals", "space",
    "waterelement", "fireelement", "earthelement", "airelement_1-2", "airelement_3-4", "airelement_5-6",
    "airelement_7-8", "airelement_9-10", "geo_1-2", "geo_3-4", "geo_5-6", "geo_7-8", "geo_9-10", "mandala_1-2",
    "mandala_3-4", "mandala_5-6", "mandala_7-8", "mandala_9-10", "spiro_1-2", "spiro_3-4", "spiro_5-6", "spiro_7-8",
    "spiro_9-10", "patterns_1-2", "patterns_3-4", "patterns_5-6", "patterns_7-8", "patterns_9-10", "shapes_1",
    "shapes_2", "shapes_3", "shapes_4", "shapes_5", "grunge_1", "grunge_2", "grunge_3", "grunge_4", "grunge_5",
    "halftone_1", "halftone_2", "halftone_3", "5300_dashes", "5400_crosshatch", "5500_spiral", "5600_leaves",
    "5700_mountain", "5800_rain", "5900_tornado", "6000_snowflake", "6100_crown",
];

/// Colours of levels 0-9, 10-19... 90-99.
const RINGS: [[u8; 3]; 10] = [
    [155, 155, 155],
    [192, 41, 66],
    [217, 91, 67],
    [254, 204, 35],
    [70, 122, 60],
    [78, 141, 219],
    [118, 82, 201],
    [194, 82, 201],
    [84, 36, 55],
    [153, 124, 82],
];

/// The address of the picture of a level and which of its ten signs to take; None - a plain ring.
fn sheet(level: u32) -> Option<(String, u32)> {
    let n = (level / 100).checked_sub(1)?.min(SHEETS.len() as u32 - 1);
    Some((format!("https://community.fastly.steamstatic.com/public/shared/images/community/levels_{}.png", SHEETS[n as usize]), level % 100 / 10))
}

/// Level of a given size.
pub fn badge(ui: &mut egui::Ui, level: u32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    paint(ui, rect, level);
}

/// The same drawn in a given place.
pub fn paint(ui: &egui::Ui, rect: egui::Rect, level: u32) {
    let k = rect.width() / 32.0;
    match sheet(level) {
        Some((url, row)) => {
            let top = row as f32 / 10.0;
            egui::Image::new(url).uv(egui::Rect::from_min_max(egui::pos2(0.0, top), egui::pos2(1.0, top + 0.1))).paint_quiet(ui, rect);
        }
        None => {
            let c = RINGS[(level / 10).min(9) as usize];
            ui.painter().circle_stroke(rect.center(), rect.width() / 2.0 - k, egui::Stroke::new(2.0 * k, Color32::from_rgb(c[0], c[1], c[2])));
        }
    }
    let font = egui::FontId::proportional(if level > 999 { 14.5 } else { 16.0 } * k);
    // Over a bright picture the number needs a shadow.
    if level > 99 {
        ui.painter().text(rect.center() + egui::vec2(1.0, 1.0), egui::Align2::CENTER_CENTER, level.to_string(), font.clone(), Color32::from_black_alpha(200));
    }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, level.to_string(), font, Color32::from_rgb(229, 229, 229));
}

#[cfg(test)]
mod tests {
    use super::sheet;

    #[test]
    fn pictures_of_levels() {
        assert!(sheet(0).is_none() && sheet(99).is_none());
        assert!(sheet(100).is_some_and(|s| s.0.ends_with("levels_hexagons.png") && s.1 == 0));
        assert!(sheet(203).is_some_and(|s| s.0.ends_with("levels_shields.png")));
        assert!(sheet(1551).is_some_and(|s| s.0.ends_with("levels_airelement_1-2.png") && s.1 == 5));
        assert!(sheet(5001).is_some_and(|s| s.0.ends_with("levels_halftone_1.png")));
        assert!(sheet(u32::MAX).is_some_and(|s| s.0.ends_with("levels_6100_crown.png") && s.1 == 9));
    }
}
