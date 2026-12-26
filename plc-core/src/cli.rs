//! How plc and its plugins end: the output on stdout, an error on stderr.

use std::io::{self, Write as _};
use std::process::ExitCode;

/// Print what a command returned, and the exit code it ends with. A pager or
/// `head` closing the pipe early is not a failure.
pub fn finish(result: Result<String, String>) -> ExitCode {
    let out = match result {
        Ok(out) if out.is_empty() => return ExitCode::SUCCESS,
        Ok(out) => out,
        Err(e) => {
            // A closed terminal takes no error, and is no reason to panic.
            let _ = writeln!(io::stderr(), "{e}");
            return ExitCode::from(1);
        }
    };
    match writeln!(io::stdout().lock(), "{out}") {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => {
            eprintln!("plc: {e}");
            ExitCode::from(1)
        }
        _ => ExitCode::SUCCESS,
    }
}
