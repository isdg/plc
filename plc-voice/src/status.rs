//! What the bar says of a recording: how far it is, and which keys end it.

use plc_bar::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use plc_bar::style::Stylize as _;
use plc_bar::Span;

/// Where a recording has got to.
#[derive(Clone, Copy, PartialEq)]
pub enum Stage {
    Opening,
    Recording,
    Transcribing,
    Saved,
    Failed,
}

#[derive(Debug, PartialEq)]
pub enum Key {
    Save,
    Cancel,
}

impl Key {
    pub fn of(event: &Event) -> Option<Key> {
        let Event::Key(key) = event else { return None };
        if key.kind != KeyEventKind::Press {
            return None;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Enter => Some(Key::Save),
            KeyCode::Esc => Some(Key::Cancel),
            KeyCode::Char('c' | 'd') if ctrl => Some(Key::Cancel),
            _ => None,
        }
    }
}

impl Stage {
    /// The keys that do something now.
    pub fn keys(self) -> &'static str {
        match self {
            Stage::Opening | Stage::Recording => "enter save · esc cancel",
            _ => "",
        }
    }
}

/// The status after `seconds` of sound, going `into` a note; `levels` is
/// how loud the last moments were, each in [0, 1].
pub fn line(
    stage: Stage,
    seconds: usize,
    levels: &[f32],
    into: &str,
) -> Vec<Span> {
    let time = format!(" {}:{:02}", seconds / 60, seconds % 60);
    let plain = |s: String| s.stylize();
    let mark = |s: &str| format!("  {s}");
    match stage {
        Stage::Opening => {
            vec![mark("◌ opening the microphone…").dim()]
        }
        Stage::Recording => vec![
            mark("●").red(),
            plain(time),
            format!("  {}", meter(levels)).green(),
            format!("   {}", into).dim(),
        ],
        Stage::Transcribing => vec![
            mark("◌").yellow(),
            plain(time),
            "  transcribing the whole recording…".to_string().dim(),
        ],
        Stage::Saved => vec![
            mark("✓").green(),
            plain(time),
            format!("  saved to {}", into).dim(),
        ],
        Stage::Failed => vec![
            mark("✗").red(),
            plain(time),
            "  not saved".to_string().dim(),
        ],
    }
}

fn meter(levels: &[f32]) -> String {
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let bar = |l: &f32| BARS[(l.clamp(0.0, 1.0) * 7.0).round() as usize];
    levels.iter().map(bar).collect()
}

#[cfg(test)]
mod tests {
    use plc_bar::event::KeyEvent;

    use super::*;

    #[test]
    fn a_recording_shows_its_time_level_and_note() {
        let says = |stage| -> String {
            let line = line(stage, 74, &[0.0, 0.5, 1.0], "daily · voice");
            line.iter().map(|s| s.content().as_str()).collect()
        };
        assert_eq!(says(Stage::Recording), "  ● 1:14  ▁▅█   daily · voice");
        assert_eq!(says(Stage::Saved), "  ✓ 1:14  saved to daily · voice");
        assert_eq!(says(Stage::Failed), "  ✗ 1:14  not saved");
    }

    #[test]
    fn enter_saves_and_escape_or_ctrl_c_cancels() {
        let key = |code, mods| {
            Key::of(&Event::Key(KeyEvent::new(code, mods)))
        };
        let (none, ctrl) = (KeyModifiers::NONE, KeyModifiers::CONTROL);
        assert_eq!(key(KeyCode::Enter, none), Some(Key::Save));
        assert_eq!(key(KeyCode::Esc, none), Some(Key::Cancel));
        assert_eq!(key(KeyCode::Char('c'), ctrl), Some(Key::Cancel));
        assert_eq!(key(KeyCode::Char('c'), none), None);
        assert_eq!(Key::of(&Event::Resize(80, 24)), None);
    }
}
