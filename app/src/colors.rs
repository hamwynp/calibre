//! Colors: Google's event palette, the theme, and mixing.

use crate::types::{CalEvent, Calendar, Priority};
use slint::Color;

pub struct EventColor {
    pub id: &'static str,
    pub name: &'static str,
    pub hex: &'static str,
}

/// Google Calendar's event colors as calendar.google.com draws them.
pub const EVENT_COLORS: [EventColor; 11] = [
    EventColor { id: "1", name: "Lavender", hex: "#7986cb" },
    EventColor { id: "2", name: "Sage", hex: "#33b679" },
    EventColor { id: "3", name: "Grape", hex: "#8e24aa" },
    EventColor { id: "4", name: "Flamingo", hex: "#e67c73" },
    EventColor { id: "5", name: "Banana", hex: "#f6bf26" },
    EventColor { id: "6", name: "Tangerine", hex: "#f4511e" },
    EventColor { id: "7", name: "Peacock", hex: "#039be5" },
    EventColor { id: "8", name: "Graphite", hex: "#616161" },
    EventColor { id: "9", name: "Blueberry", hex: "#3f51b5" },
    EventColor { id: "10", name: "Basil", hex: "#0b8043" },
    EventColor { id: "11", name: "Tomato", hex: "#d50000" },
];

pub fn hex(s: &str) -> Color {
    let h = s.trim_start_matches('#');
    if h.len() == 6
        && let Ok(n) = u32::from_str_radix(h, 16)
    {
        return Color::from_rgb_u8((n >> 16) as u8, (n >> 8) as u8, n as u8);
    }
    Color::from_rgb_u8(0x8b, 0x93, 0xa7)
}

/// `pct`% of `a`, the rest `b` (CSS color-mix in srgb).
pub fn mix(a: Color, pct: f32, b: Color) -> Color {
    let p = pct / 100.0;
    let ch = |x: u8, y: u8| (x as f32 * p + y as f32 * (1.0 - p)).round() as u8;
    let alpha = a.alpha() as f32 * p + b.alpha() as f32 * (1.0 - p);
    Color::from_argb_u8(alpha.round() as u8, ch(a.red(), b.red()), ch(a.green(), b.green()), ch(a.blue(), b.blue()))
}

pub fn with_alpha(c: Color, pct: f32) -> Color {
    Color::from_argb_u8((255.0 * pct / 100.0).round() as u8, c.red(), c.green(), c.blue())
}

/// The event's own color if it has one, else its calendar's.
pub fn event_color(ev: &CalEvent, calendars: &[Calendar]) -> Color {
    if let Some(c) = ev.color_id.as_deref().and_then(|id| EVENT_COLORS.iter().find(|c| c.id == id)) {
        return hex(c.hex);
    }
    hex(calendars.iter().find(|c| c.id == ev.calendar_id).map(|c| c.color.as_str()).unwrap_or("#8b93a7"))
}

/// Text on a solid color: white or near-black, whichever reads better.
pub fn text_on(c: Color) -> Color {
    let l = 0.299 * c.red() as f32 + 0.587 * c.green() as f32 + 0.114 * c.blue() as f32;
    if l > 153.0 { hex("#11131a") } else { Color::from_rgb_u8(255, 255, 255) }
}

/// The colors the Rust side needs for computed colors (the .slint Theme has the rest).
#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color,
    pub text: Color,
    pub accent: Color,
    pub prio_h: Color,
    pub prio_m: Color,
    pub prio_l: Color,
    pub prio_none: Color,
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Palette { bg: hex("#11131a"), text: hex("#e8ebf3"), accent: hex("#a2cffe"), prio_h: hex("#ed8796"), prio_m: hex("#eed49f"), prio_l: hex("#a6da95"), prio_none: hex("#7a8aa0") }
        } else {
            Palette { bg: hex("#ffffff"), text: hex("#1b2030"), accent: hex("#1a68c7"), prio_h: hex("#c22f4a"), prio_m: hex("#b57a00"), prio_l: hex("#3d8a35"), prio_none: hex("#66748c") }
        }
    }
    pub fn task(&self, p: Priority) -> Color {
        match p {
            Priority::H => self.prio_h,
            Priority::M => self.prio_m,
            Priority::L => self.prio_l,
            Priority::None => self.prio_none,
        }
    }
}
