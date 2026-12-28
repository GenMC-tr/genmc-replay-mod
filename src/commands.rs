//! `/replay`: everything the buttons do, from chat.

use crate::store::{CUT_END, CUT_START};
use crate::ui::parse_time;

pub const USAGES: [&str; 28] = [
    "replay",
    "replay record start [name:text]",
    "replay record stop",
    "replay record pause",
    "replay record resume",
    "replay record status",
    "replay open <recording:text>",
    "replay close",
    "replay play",
    "replay pause",
    "replay speed <multiplier:number>",
    "replay seek <time:word>",
    "replay marker [name:text]",
    "replay camera free",
    "replay camera player",
    "replay keyframe position",
    "replay keyframe time",
    "replay keyframe both",
    "replay keyframe clear",
    "replay path play",
    "replay path stop",
    "replay cut start",
    "replay cut end",
    "replay thumbnail",
    "replay render start",
    "replay render cancel",
    "replay render settings",
    "replay queue render",
];

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Viewer,
    RecordStart(Option<String>),
    RecordStop,
    RecordPause(bool),
    RecordStatus,
    Open(String),
    Close,
    Pause(bool),
    Speed(f64),
    Seek(u32),
    Marker(Option<String>),
    FreeCamera,
    PlayerCamera,
    KeyPosition,
    KeyTime,
    KeyBoth,
    KeyClear,
    Path(bool),
    Thumbnail,
    Render,
    RenderCancel,
    RenderSettings,
    QueueRender,
    Usage,
}

/// Reads a command without its slash; None when it isn't `/replay`.
pub fn parse(line: &str) -> Option<Command> {
    use Command as C;
    let line = line.trim();
    let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
    if name != "replay" {
        return None;
    }
    let rest = rest.trim();
    let text = |prefix: &str| {
        let tail = rest.strip_prefix(prefix)?;
        (tail.is_empty() || tail.starts_with(' ')).then(|| tail.trim().to_owned())
    };
    let named = |t: String| (!t.is_empty()).then_some(t);
    if let Some(t) = text("record start") {
        return Some(C::RecordStart(named(t)));
    }
    if let Some(t) = text("marker") {
        return Some(C::Marker(named(t)));
    }
    if let Some(t) = text("open").and_then(named) {
        return Some(C::Open(t));
    }
    if let Some(t) = text("speed") {
        let speed = t.parse().ok().filter(|s: &f64| s.is_finite());
        return Some(speed.map_or(C::Usage, C::Speed));
    }
    if let Some(t) = text("seek") {
        return Some(parse_time(&t).map_or(C::Usage, C::Seek));
    }
    let words: Vec<&str> = rest.split_whitespace().collect();
    Some(match words.as_slice() {
        [] => C::Viewer,
        ["record", "stop"] => C::RecordStop,
        ["record", "pause"] => C::RecordPause(true),
        ["record", "resume"] => C::RecordPause(false),
        ["record", "status"] => C::RecordStatus,
        ["close"] => C::Close,
        ["play"] => C::Pause(false),
        ["pause"] => C::Pause(true),
        ["camera", "free"] => C::FreeCamera,
        ["camera", "player"] => C::PlayerCamera,
        ["keyframe", "position"] => C::KeyPosition,
        ["keyframe", "time"] => C::KeyTime,
        ["keyframe", "both"] => C::KeyBoth,
        ["keyframe", "clear"] => C::KeyClear,
        ["path", "play"] => C::Path(true),
        ["path", "stop"] => C::Path(false),
        ["cut", "start"] => C::Marker(Some(CUT_START.into())),
        ["cut", "end"] => C::Marker(Some(CUT_END.into())),
        ["thumbnail"] => C::Thumbnail,
        ["render", "start"] => C::Render,
        ["render", "cancel"] => C::RenderCancel,
        ["render", "settings"] => C::RenderSettings,
        ["queue", "render"] => C::QueueRender,
        _ => C::Usage,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_read() {
        assert_eq!(parse("time set day"), None);
        assert_eq!(parse("replayer"), None);
        assert_eq!(parse("replay"), Some(Command::Viewer));
        assert_eq!(parse("replay fly"), Some(Command::Usage));
        assert_eq!(parse("replay seek 1:05"), Some(Command::Seek(65_000)));
        assert_eq!(parse("replay speed x"), Some(Command::Usage));
        let name = Some("ada savaşı".to_owned());
        assert_eq!(
            parse("replay record start ada savaşı"),
            Some(Command::RecordStart(name))
        );
        assert_eq!(parse("replay marker"), Some(Command::Marker(None)));
        assert_eq!(parse("replay open a b"), Some(Command::Open("a b".into())));
    }
}
