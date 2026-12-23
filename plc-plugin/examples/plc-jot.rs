//! The smallest useful plugin: `plc jot WORDS…` leaves them in today's note,
//! signed `jot`, or as `jot.sign` in `.plcrc` says. With no words it prints
//! where it would keep its state. `plc doctor` has it name its sign.

use std::env;
use std::process::ExitCode;

use plc_plugin::{Plugin, Shot};

fn main() -> ExitCode {
    let plugin = Plugin::new("jot").doctor(|ctx, fix| {
        let sign = ctx.setting("sign")?.unwrap_or("jot".to_string());
        Ok(format!("  Doctor — jot signs {sign}, fix {fix}"))
    });
    plugin.run(|ctx| {
        let words: Vec<String> = env::args().skip(1).collect();
        if words.is_empty() {
            return Ok(ctx.state_dir()?.display().to_string());
        }
        let sign = ctx.setting("sign")?.unwrap_or("jot".to_string());
        let shot = match ctx.setting("note")? {
            Some(name) => Shot::note(name),
            None => Shot::daily(),
        };
        let shot = shot.text(words.join(" ")).postfix(sign);
        Ok(ctx.shot(&shot)?.display().to_string())
    })
}
