//! The smallest useful plugin: `plc jot WORDS…` leaves them in today's note,
//! signed `jot`, or as `jot.sign` in `.plcrc` says. With no words it prints
//! where it would keep its state.

use std::env;
use std::process::ExitCode;

use plc_plugin::Shot;

fn main() -> ExitCode {
    plc_plugin::run("jot", |ctx| {
        let words: Vec<String> = env::args().skip(1).collect();
        if words.is_empty() {
            return Ok(ctx.state_dir()?.display().to_string());
        }
        let sign = ctx.setting("sign")?.unwrap_or("jot".to_string());
        let shot = Shot::daily().text(words.join(" ")).postfix(sign);
        Ok(ctx.shot(&shot)?.display().to_string())
    })
}
