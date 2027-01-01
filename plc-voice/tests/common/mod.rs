//! A throwaway `$HOME` with a vault to run the built `plc-voice` in.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use plc_core::notes;
use plc_plugin::API_ENV;

pub struct Home(pub PathBuf);

impl Home {
    pub fn new(tag: &str) -> Home {
        let name = format!("plc-voice-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("palace/notes")).unwrap();
        let home = Home(dir);
        home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
        home
    }

    pub fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    pub fn voice(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_plc-voice"));
        cmd.args(args).env("HOME", &self.0).stdin(Stdio::null());
        for var in ["PALACE_DIR", "PLC_HOME", API_ENV] {
            cmd.env_remove(var);
        }
        cmd
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Run `cmd` with `input` on its stdin.
pub fn pipe(mut cmd: Command, input: &[u8]) -> Output {
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    // One that fails on its arguments may close stdin unread.
    let _ = child.stdin.take().unwrap().write_all(input);
    child.wait_with_output().unwrap()
}

/// What a run that must succeed prints.
pub fn ok(out: Output) -> String {
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

/// What a run that must fail with exit code 1 says.
pub fn fail(out: Output) -> String {
    let shown = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{shown}");
    assert!(shown.is_empty(), "{shown}");
    String::from_utf8_lossy(&out.stderr).trim_end().to_string()
}

/// The note's lines, each stamp line cut to its signature.
pub fn shape(path: &str) -> Vec<String> {
    let text = fs::read_to_string(path).unwrap();
    let cut = |l: &str| match notes::stamp(l) {
        Some(_) => format!("{} <now>", l.split(' ').next().unwrap()),
        None => l.to_string(),
    };
    text.lines().map(cut).collect()
}
