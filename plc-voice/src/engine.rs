//! The speech model: samples in, text out. The one place that knows which
//! library runs it.

use std::path::{Path, PathBuf};

use plc_plugin::{expand_tilde, Context};
use transcribe_cpp::{disable_logging, Error, Model, RunOptions};

use crate::audio;

const MODEL: &str = "gigaam-v4-e2e-rnnt-Q8_0.gguf";
const FROM: &str = "https://huggingface.co/handy-computer/\
                    gigaam-v4-e2e-rnnt-gguf/resolve/main";

/// The file of a speech model.
pub struct Engine(PathBuf);

impl Engine {
    /// The one `voice.model` names, which must be there.
    pub fn of(ctx: &Context) -> Result<Engine, String> {
        let get = format!(
            "\n\n    curl -L --fail --create-dirs \\\n      \
             -o ~/.local/share/plc/{MODEL} \\\n      {FROM}/{MODEL}\n\n\
             then in .plcrc:\n\n    \
             voice.model = ~/.local/share/plc/{MODEL}"
        );
        let Some(model) = ctx.setting("model")? else {
            return Err(format!("no speech model is set. Get one:{get}"));
        };
        let path = expand_tilde(&model);
        if !path.is_file() {
            return Err(format!("voice.model: no {model}. Get one:{get}"));
        }
        Ok(Engine(path))
    }

    /// The speech in `wav`, as one paragraph; empty when there is none.
    pub fn hear(&self, wav: &Path) -> Result<String, String> {
        let samples = audio::samples(wav)?;
        if samples.is_empty() {
            return Ok(String::new());
        }
        disable_logging();
        let text = self
            .run(&samples)
            .map_err(|e| format!("{}: {e}", self.0.display()))?;
        Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    fn run(&self, samples: &[f32]) -> Result<String, Error> {
        let mut session = Model::load(&self.0)?.session()?;
        Ok(session.run(samples, &RunOptions::default())?.text)
    }
}
