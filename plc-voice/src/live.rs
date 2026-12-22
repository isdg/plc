//! The text while you speak: the recording so far, transcribed again and
//! again, as the model hears only whole recordings.

use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::audio::{Heard, RATE};
use crate::engine::{Ears, Engine};

/// The new sound a pass waits for, in samples.
const STEP: usize = RATE as usize / 2;
/// How often to look for it.
const LOOK: Duration = Duration::from_millis(50);

/// The latest text, and how much of it the pass before had too.
#[derive(Clone, Default)]
pub struct Guess {
    words: Vec<String>,
    settled: usize,
}

impl Guess {
    fn next(&mut self, text: &str) {
        let words: Vec<String> =
            text.split_whitespace().map(String::from).collect();
        let same = self.words.iter().zip(&words).take_while(|(a, b)| a == b);
        self.settled = same.count();
        self.words = words;
    }

    /// The words two passes agree on, and those after them.
    pub fn parts(&self) -> (String, String) {
        let (settled, tail) = self.words.split_at(self.settled);
        (settled.join(" "), tail.join(" "))
    }
}

/// The passes, on a thread of their own.
pub struct Live {
    guess: Arc<Mutex<Guess>>,
    stop: Sender<()>,
    thread: JoinHandle<Result<Ears, String>>,
}

impl Live {
    /// Load `engine`, then keep transcribing what `heard` has.
    pub fn start(engine: Engine, heard: Heard) -> Live {
        let guess = Arc::new(Mutex::new(Guess::default()));
        let (stop, stopped) = channel::<()>();
        let latest = Arc::clone(&guess);
        let thread = thread::spawn(move || {
            let mut ears = engine.load()?;
            let (mut done, mut rest) = (0, LOOK);
            while let Err(RecvTimeoutError::Timeout) =
                stopped.recv_timeout(rest)
            {
                rest = LOOK;
                if heard.len() < done + STEP {
                    continue;
                }
                let samples = heard.all();
                done = samples.len();
                let start = Instant::now();
                let text = ears.hear(&samples)?;
                latest
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .next(&text);
                // A long recording takes longer: leave half the time free.
                rest = start.elapsed().max(LOOK);
            }
            Ok(ears)
        });
        Live { guess, stop, thread }
    }

    pub fn guess(&self) -> Guess {
        self.guess.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// End the passes, and have the loaded model back for the last one.
    pub fn finish(self) -> Result<Ears, String> {
        drop(self.stop);
        let ended = self.thread.join();
        ended.unwrap_or_else(|_| Err("the speech model crashed".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_settle_once_two_passes_agree() {
        let mut guess = Guess::default();
        let mut next = |text: &str| {
            guess.next(text);
            guess.parts()
        };
        let parts = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(next("call an"), parts("", "call an"));
        assert_eq!(next("call Anna about"), parts("call", "Anna about"));
        assert_eq!(next("call Anna about"), parts("call Anna about", ""));
        assert_eq!(next("Call Anna"), parts("", "Call Anna"));
        assert_eq!(next(""), parts("", ""));
    }
}
