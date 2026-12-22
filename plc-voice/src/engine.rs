//! The speech model: samples in, text out. The one place that knows which
//! library runs it.

use std::path::PathBuf;

use plc_plugin::{expand_tilde, Context};
use transcribe_cpp::{disable_logging, Model, RunOptions, Session};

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

    /// The model, loaded: it can hear any number of recordings.
    pub fn load(&self) -> Result<Ears, String> {
        disable_logging();
        let session = Model::load(&self.0).and_then(|m| m.session());
        let model = self.0.display().to_string();
        match session {
            Ok(session) => Ok(Ears { session, model }),
            Err(e) => Err(format!("{model}: {e}")),
        }
    }
}

/// A loaded speech model.
pub struct Ears {
    session: Session,
    model: String,
}

impl Ears {
    /// The speech in `samples`, as one paragraph; empty when there is none.
    pub fn hear(&mut self, samples: &[f32]) -> Result<String, String> {
        if samples.is_empty() {
            return Ok(String::new());
        }
        let heard = self.session.run(samples, &RunOptions::default());
        let text = heard.map_err(|e| format!("{}: {e}", self.model))?.text;
        Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}
