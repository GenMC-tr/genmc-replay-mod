//! What the mod's screen is made of. Every frame the open page lists its [`Item`]s; the same list
//! is drawn and then answers clicks, so what is seen is what is hit.

use mod_api::{ClientHost, DrawContext, Text};

pub const WHITE: u32 = 0xFFFF_FFFF;
pub const GREY: u32 = 0xFFA0_A0A0;
pub const RED: u32 = 0xFFFF_6060;
pub const YELLOW: u32 = 0xFFFF_D54A;
pub const GREEN: u32 = 0xFF5B_E07A;
pub const PANEL: u32 = 0xD010_1218;

pub type Rect = [f32; 4];

pub fn inside(at: [f32; 2], r: Rect) -> bool {
    at[0] >= r[0] && at[0] < r[0] + r[2] && at[1] >= r[1] && at[1] < r[1] + r[3]
}

/// Something on the screen; `A` is what a click on it means.
#[derive(Clone, Debug, PartialEq)]
pub enum Item<A> {
    Fill(Rect, u32),
    Text([f32; 2], String, u32),
    Button {
        rect: Rect,
        label: String,
        active: bool,
        act: A,
        /// Shown beside the pointer.
        tip: Option<String>,
    },
    /// A part of the screen that takes clicks and draws nothing itself.
    Area(Rect, A),
    Field {
        rect: Rect,
        text: String,
        focused: bool,
        act: A,
    },
    Picture(Rect, String, [f32; 2]),
    Diamond([f32; 2], f32, u32),
}

/// A page being laid out.
pub struct Page<'a, A> {
    pub items: Vec<Item<A>>,
    pub size: [f32; 2],
    host: &'a dyn ClientHost,
}

impl<'a, A: Clone + PartialEq> Page<'a, A> {
    pub fn new(host: &'a dyn ClientHost, size: [f32; 2]) -> Self {
        Self {
            items: Vec::new(),
            size,
            host,
        }
    }

    pub fn tr(&self, key: &str) -> String {
        translate(self.host, key)
    }

    pub fn fmt(&self, key: &str, args: &[String]) -> String {
        fill(&self.tr(key), args)
    }

    pub fn fill(&mut self, r: Rect, color: u32) {
        self.items.push(Item::Fill(r, color));
    }

    pub fn text(&mut self, at: [f32; 2], text: impl Into<String>, color: u32) {
        self.items.push(Item::Text(at, text.into(), color));
    }

    pub fn label(&mut self, at: [f32; 2], key: &str) {
        let text = self.tr(key);
        self.text(at, text, WHITE);
    }

    pub fn button(&mut self, rect: Rect, label: impl Into<String>, active: bool, act: A) {
        self.items.push(Item::Button {
            rect,
            label: label.into(),
            active,
            act,
            tip: None,
        });
    }

    /// A button named by a translation key.
    pub fn named(&mut self, rect: Rect, key: &str, active: bool, act: A) {
        let label = self.tr(key);
        self.button(rect, label, active, act);
    }

    /// A small button whose name shows beside the pointer.
    pub fn icon(&mut self, rect: Rect, label: &str, key: &str, act: A) {
        let tip = Some(self.tr(key));
        self.items.push(Item::Button {
            rect,
            label: label.into(),
            active: true,
            act,
            tip,
        });
    }

    pub fn toggle(&mut self, rect: Rect, key: &str, on: bool, act: A) {
        let state = self.tr(if on { "options.on" } else { "options.off" });
        let label = format!("{}: {state}", self.tr(key));
        self.button(rect, label, true, act);
    }

    /// A panel in the middle, over everything else; where its content starts.
    pub fn panel(&mut self, w: f32, h: f32, title: &str) -> [f32; 2] {
        let (w, h) = (w.min(self.size[0] - 4.0), h.min(self.size[1] - 4.0));
        let x = ((self.size[0] - w) / 2.0).floor();
        let y = ((self.size[1] - h) / 2.0).floor();
        self.fill([0.0, 0.0, self.size[0], self.size[1]], 0x7000_0000);
        self.fill([x, y, w, h], 0xF014_161E);
        self.fill([x, y, w, 1.0], 0xFF3A_7BFF);
        self.label([x + 8.0, y + 7.0], title);
        [x + 8.0, y + 22.0]
    }
}

/// The topmost thing at `at` that takes clicks.
pub fn hit<A: Clone>(items: &[Item<A>], at: [f32; 2]) -> Option<A> {
    items.iter().rev().find_map(|i| match i {
        Item::Button {
            rect, active, act, ..
        } if inside(at, *rect) => Some(active.then(|| act.clone())),
        Item::Area(rect, act) | Item::Field { rect, act, .. } if inside(at, *rect) => {
            Some(Some(act.clone()))
        }
        _ => None,
    })?
}

pub fn draw<A>(items: &[Item<A>], d: &mut dyn DrawContext, mouse: [f32; 2], blink: bool) {
    let mut tip = None;
    for item in items {
        match item {
            Item::Fill(r, color) => d.fill(*r, *color),
            Item::Text(at, text, color) => d.text(text, *at, *color, true),
            Item::Button {
                rect,
                label,
                active,
                tip: name,
                ..
            } => {
                let hover = inside(mouse, *rect);
                // A label the text boundary refuses is not drawn; the button still takes clicks.
                let _ = d.widget_button(*rect, &Text::literal(label), *active, *active && hover);
                if hover {
                    tip = name.as_ref();
                }
            }
            Item::Area(..) => {}
            Item::Field {
                rect: r,
                text,
                focused,
                ..
            } => {
                d.fill(*r, if *focused { WHITE } else { GREY });
                d.fill([r[0] + 1.0, r[1] + 1.0, r[2] - 2.0, r[3] - 2.0], 0xFF00_0000);
                let shown = if *focused && blink {
                    format!("{text}_")
                } else {
                    text.clone()
                };
                // The end of a long text is what is being typed.
                let mut from = 0;
                while d.text_width(&shown[from..]) > r[2] - 8.0 {
                    from += shown[from..].chars().next().map_or(1, char::len_utf8);
                }
                d.text(
                    &shown[from..],
                    [r[0] + 4.0, r[1] + (r[3] - 8.0) / 2.0],
                    WHITE,
                    true,
                );
            }
            Item::Picture(r, id, size) => {
                d.sprite(id, [0.0, 0.0, size[0], size[1]], *r, None);
            }
            Item::Diamond([x, y], size, color) => {
                let half = (size / 2.0).round() as i32;
                for row in -half..=half {
                    let w = ((half - row.abs()) * 2 + 1) as f32;
                    d.fill([x - w / 2.0, y + row as f32, w, 1.0], *color);
                }
            }
        }
    }
    if let Some(tip) = tip {
        let _ = d.gui_tooltip(&[Text::literal(tip)], mouse);
    }
}

pub fn translate(host: &dyn ClientHost, key: &str) -> String {
    host.translate(key).unwrap_or_else(|| key.to_owned())
}

/// Fills a language template's `%s` in order and `%1$s` by position, as vanilla does.
pub fn fill(template: &str, args: &[String]) -> String {
    let mut out = String::new();
    let (mut next, mut rest) = (0, template);
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let mut arg = |i: usize| out.push_str(args.get(i).map_or("", String::as_str));
        if let Some(tail) = rest.strip_prefix('%') {
            out.push('%');
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix('s') {
            arg(next);
            next += 1;
            rest = tail;
        } else if let Some((digits, tail)) = rest.split_once("$s")
            && let Ok(n) = digits.parse::<usize>()
        {
            arg(n.wrapping_sub(1));
            rest = tail;
        } else {
            out.push('%');
        }
    }
    out + rest
}

/// `m:ss`, or `h:mm:ss` from an hour on.
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// `m:ss.mmm`, as typed into a time field.
pub fn exact(ms: u32) -> String {
    format!("{}:{:02}.{:03}", ms / 60_000, ms / 1000 % 60, ms % 1000)
}

/// Reads `h:mm:ss.mmm`, `m:ss` or seconds, as milliseconds.
pub fn parse_time(text: &str) -> Option<u32> {
    let mut total = 0.0;
    for part in text.trim().split(':') {
        let part: f64 = part.trim().parse().ok().filter(|v: &f64| *v >= 0.0)?;
        total = total * 60.0 + part;
    }
    let ms = (total * 1000.0).round();
    (ms <= f64::from(u32::MAX)).then_some(ms as u32)
}

/// A size in KB, MB or GB.
pub fn bytes(n: u64) -> String {
    const MB: u64 = 1 << 20;
    match n {
        n if n < MB => format!("{} KB", n.div_ceil(1024)),
        n if n < 1024 * MB => format!("{:.1} MB", n as f64 / MB as f64),
        n => format!("{:.1} GB", n as f64 / (1024 * MB) as f64),
    }
}

/// `yyyy-mm-dd hh:mm` in UTC (a sandboxed mod knows no time zone), from ms since 1970.
pub fn date(ms: u64) -> String {
    let secs = ms / 1000;
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_they_are_written() {
        for ms in [0, 999, 61_230, 3_723_004] {
            assert_eq!(parse_time(&exact(ms)), Some(ms));
        }
        assert_eq!(parse_time("1:00:01"), Some(3_601_000));
        assert_eq!(parse_time("2.5"), Some(2500));
        assert_eq!(parse_time("-1"), None);
        assert_eq!(parse_time("x"), None);
    }

    #[test]
    fn texts_are_filled() {
        let args = ["a".to_owned(), "b".to_owned()];
        assert_eq!(fill("%s / %s 100%%", &args), "a / b 100%");
        assert_eq!(fill("%2$s %1$s %s", &args), "b a a");
    }

    #[test]
    fn dates_and_sizes_read() {
        assert_eq!(date(1_709_251_140_000), "2024-02-29 23:59");
        assert_eq!(bytes(1_572_864), "1.5 MB");
        assert_eq!(clock(3_723_000), "1:02:03");
    }

    #[test]
    fn the_top_item_takes_the_click() {
        let r = [0.0, 0.0, 10.0, 10.0];
        let mut items = vec![Item::Area(r, 1), Item::Fill(r, 0)];
        assert_eq!(hit(&items, [5.0, 5.0]), Some(1));
        items.push(Item::Button {
            rect: r,
            label: String::new(),
            active: false,
            act: 2,
            tip: None,
        });
        // A button that is off still covers what is under it.
        assert_eq!(hit(&items, [5.0, 5.0]), None);
        assert_eq!(hit(&items, [15.0, 5.0]), None);
    }
}
