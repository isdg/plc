//! A throwaway `$HOME` with a vault to run the built `plc-ledger` in.

#![allow(dead_code)]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

pub struct Home(pub PathBuf);

impl Home {
    pub fn new(tag: &str) -> Home {
        let name = format!("plc-ledger-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Home(dir)
    }

    /// A home whose vault is `palace`.
    pub fn with_vault(tag: &str) -> Home {
        let home = Home::new(tag);
        home.vault("palace");
        home.write(".plc/.plcrc", "vault = ~/palace\nsign = isg\n");
        home
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    /// Write `text` to `rel`, creating its parent directories.
    pub fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    /// A minimal valid vault at `rel`, with an empty ledger tree.
    pub fn vault(&self, rel: &str) -> PathBuf {
        let root = self.path(rel);
        fs::create_dir_all(root.join("notes/management/daily")).unwrap();
        root
    }

    /// `plc ledger args…`, with no preference inherited from the test's env.
    pub fn ledger(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_plc-ledger"));
        cmd.args(args).env("HOME", &self.0);
        for var in [
            "PALACE_DIR", "PLC_HOME", "PLC_CURRENCY", "PLC_PLUGIN_API",
            "NO_COLOR", "CLICOLOR", "CLICOLOR_FORCE", "CI", "TERM",
        ] {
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

pub fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).trim_end().to_string()
}

pub fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).trim_end().to_string()
}

/// Run to success and return stdout.
pub fn ok(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    stdout(&out)
}

/// Run to failure and return stderr.
pub fn fail(cmd: &mut Command) -> String {
    let out = cmd.output().unwrap();
    assert!(!out.status.success(), "{}", stdout(&out));
    assert!(out.stdout.is_empty());
    stderr(&out)
}
