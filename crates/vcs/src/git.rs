//! Running the `git` binary. Everything the crate does to a repository goes through here, with
//! prompts off and optional locks off, so reading never rewrites the user's index.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::contract::VcsError;

/// What a git command returned.
pub(crate) struct Out {
    pub ok: bool,
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl Out {
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).trim().to_string()
    }
}

/// Look for `git` on `PATH`.
pub(crate) fn find_on_path() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["git.exe", "git.cmd"]
    } else {
        &["git"]
    };
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// A git invocation in progress.
pub(crate) struct Git<'a> {
    pub binary: &'a Path,
    pub cwd: &'a Path,
    envs: Vec<(OsString, OsString)>,
    stdin: Option<Vec<u8>>,
}

impl<'a> Git<'a> {
    pub(crate) fn new(binary: &'a Path, cwd: &'a Path) -> Git<'a> {
        Git {
            binary,
            cwd,
            envs: Vec::new(),
            stdin: None,
        }
    }

    pub(crate) fn env(mut self, key: &str, value: impl Into<OsString>) -> Self {
        self.envs.push((OsString::from(key), value.into()));
        self
    }

    pub(crate) fn stdin(mut self, data: Vec<u8>) -> Self {
        self.stdin = Some(data);
        self
    }

    pub(crate) fn run(self, args: &[&str]) -> Result<Out, VcsError> {
        let mut cmd = Command::new(self.binary);
        cmd.current_dir(self.cwd)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_EDITOR", "true")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(if self.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });
        for (k, v) in &self.envs {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                VcsError::GitBinaryMissing(missing_hint())
            } else {
                VcsError::Io(e.to_string())
            }
        })?;
        if let Some(data) = self.stdin {
            if let Some(mut pipe) = child.stdin.take() {
                // A command that exits early closes the pipe; its own exit status says what happened.
                let _ = pipe.write_all(&data);
            }
        }
        let output = child
            .wait_with_output()
            .map_err(|e| VcsError::Io(e.to_string()))?;
        Ok(Out {
            ok: output.status.success(),
            code: output.status.code(),
            stdout: output.stdout,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        })
    }
}

/// What to tell a user whose machine has no `git`.
pub(crate) fn missing_hint() -> String {
    "The git program was not found. Install git (https://git-scm.com/downloads) to sync with a remote; \
     everything else keeps working."
        .to_string()
}

/// Turn a failed command into an error carrying git's own words.
pub(crate) fn failure(out: &Out, what: &str) -> VcsError {
    let msg = if out.stderr.is_empty() {
        format!("git {what} failed")
    } else {
        out.stderr.clone()
    };
    VcsError::Git(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hint_names_what_to_install() {
        assert!(missing_hint().contains("Install git"));
    }

    #[test]
    fn failures_carry_gits_words() {
        let out = Out {
            ok: false,
            code: Some(128),
            stdout: vec![],
            stderr: "fatal: nope".to_string(),
        };
        assert_eq!(failure(&out, "x"), VcsError::Git("fatal: nope".to_string()));
    }
}
