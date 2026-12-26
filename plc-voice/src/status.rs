//! What the bar says of a recording: how far it is, and which keys end it.

use plc_bar::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use plc_bar::input::latin;
use plc_bar::style::Stylize as _;
use plc_bar::Span;

/// Where a recording has got to.
#[derive(Clone, Copy, PartialEq)]
pub enum Stage {
    Opening,
    Recording,
    Transcribing,
    Done,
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
        match latin(key) {
            KeyCode::Enter => Some(Key::Save),
            KeyCode::Esc => Some(Key::Cancel),
            KeyCode::Char('c' | 'd') if ctrl => Some(Key::Cancel),
            _ => None,
        }
    }
}

impl Stage {
    /// Which part of its [`line`] is the note's name.
    pub fn name(self) -> Option<usize> {
        match self {
            Stage::Recording | Stage::Done => Some(1),
            Stage::Opening | Stage::Transcribing => None,
        }
    }

    /// The keys that do something now.
    pub fn keys(self) -> &'static [&'static str] {
        match self {
            Stage::Opening | Stage::Recording => {
                &["enter save", "esc cancel"]
            }
            Stage::Transcribing | Stage::Done => &[],
        }
    }
}

/// The status after `seconds` of sound, going `into` a note; `levels` is
/// how loud the last moments were, each in [0, 1].
pub fn line(
    stage: Stage,
    seconds: usize,
    levels: &[f32],
    into: &[String],
) -> Vec<Vec<Span>> {
    let time = format!(" {}:{:02}", seconds / 60, seconds % 60).stylize();
    let say = |s: &str| vec![s.to_string().dim()];
    let to = |first| {
        let into = into.iter().map(|s| say(s));
        [first].into_iter().chain(into).collect()
    };
    match stage {
        Stage::Opening => vec![say("◌ opening the microphone…")],
        Stage::Recording => {
            let level = format!(" {}", meter(levels)).green();
            to(vec!["●".to_string().red(), time, level])
        }
        Stage::Transcribing => vec![
            vec!["◌".to_string().yellow(), time],
            say("transcribing the whole recording…"),
        ],
        Stage::Done => to(say(time.content().trim())),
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
        let into = ["daily", "voice"].map(String::from);
        let parts = line(Stage::Recording, 74, &[0.0, 0.5, 1.0], &into);
        let says = |part: &Vec<Span>| -> String {
            part.iter().map(|s| s.content().as_str()).collect()
        };
        let says: Vec<_> = parts.iter().map(says).collect();
        assert_eq!(says, ["● 1:14 ▁▅█", "daily", "voice"]);
    }

    #[test]
    fn the_name_is_the_part_said_to_be() {
        let into = ["idea", "voice"].map(String::from);
        for stage in [Stage::Recording, Stage::Done] {
            let parts = line(stage, 74, &[0.5], &into);
            let name = &parts[stage.name().unwrap()];
            assert_eq!(name[0].content(), "idea");
        }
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
        assert_eq!(key(KeyCode::Char('с'), ctrl), Some(Key::Cancel));
        assert_eq!(key(KeyCode::Char('c'), none), None);
        assert_eq!(Key::of(&Event::Resize(80, 24)), None);
    }
}
