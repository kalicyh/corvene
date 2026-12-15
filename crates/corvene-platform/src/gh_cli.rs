//! Corvene (`529-gh-cli-account`): the token the GitHub CLI (`gh`) is
//! signed in with. GitHub Desktop never looks at `gh`.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// `gh`, looked up once: `PATH`, then the Homebrew and MacPorts prefixes
/// (an app started from Finder has a short `PATH`).
pub fn program() -> Option<&'static PathBuf> {
    static GH: OnceLock<Option<PathBuf>> = OnceLock::new();
    GH.get_or_init(|| {
        let name = if cfg!(windows) { "gh.exe" } else { "gh" };
        let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_default();
        for extra in [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/opt/local/bin",
            "/usr/bin",
        ] {
            dirs.push(PathBuf::from(extra));
        }
        dirs.into_iter()
            .filter(|d| d.is_absolute())
            .map(|d| d.join(name))
            .find(|p| p.is_file())
    })
    .as_ref()
}

/// `gh auth token --hostname <host> [--user <login>]`: the token `gh` uses
/// for `host` (its active account, or `login`'s). `None` when `gh` is not
/// installed or not signed in there.
pub fn token(host: &str, login: Option<&str>) -> Option<String> {
    let mut cmd = Command::new(program()?);
    cmd.args(["auth", "token", "--hostname", host]);
    if let Some(login) = login {
        cmd.args(["--user", login]);
    }
    cmd.stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let token = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (!token.is_empty()).then_some(token)
}

/// Fetch all pages using the active CLI account. Never copy its credentials
/// or expose stderr (which may contain account information) to the caller.
pub fn repository_pages(host: &str) -> std::io::Result<Vec<u8>> {
    let gh = program().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "GitHub CLI is not installed")
    })?;
    pages_with(gh, host)
}

fn pages_with(gh: &std::path::Path, host: &str) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, ErrorKind, Read};
    use std::time::{Duration, Instant};
    const LIMIT: u64 = 50 * 1024 * 1024;
    let mut cmd = Command::new(gh);
    cmd.args([
        "api",
        "user/repos?affiliation=owner,collaborator,organization_member&per_page=100",
        "--hostname",
        host,
        "--paginate",
        "--slurp",
    ])
    .env("GH_PROMPT_DISABLED", "1")
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut data = Vec::new();
        stdout.take(LIMIT + 1).read_to_end(&mut data)?;
        if data.len() as u64 > LIMIT {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "GitHub CLI repository list is too large",
            ));
        }
        Ok(data)
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let data = reader
                    .join()
                    .map_err(|_| Error::other("Cannot read GitHub CLI output"))??;
                return if status.success() {
                    Ok(data)
                } else {
                    Err(Error::other("GitHub CLI could not list repositories"))
                };
            }
            Ok(None) if start.elapsed() < Duration::from_secs(60) => {
                std::thread::sleep(Duration::from_millis(50))
            }
            status => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(status
                    .err()
                    .unwrap_or_else(|| Error::new(ErrorKind::TimedOut, "GitHub CLI timed out")));
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn gh_clone_pages_use_the_requested_host_and_pagination() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("mock gh");
        std::fs::write(&exe, r#"#!/bin/sh
test "$1" = api && test "$2" = 'user/repos?affiliation=owner,collaborator,organization_member&per_page=100' &&
test "$3" = --hostname && test "$4" = example.test && test "$5" = --paginate && test "$6" = --slurp &&
test "$GH_PROMPT_DISABLED" = 1 || exit 1
printf '[[],[]]'
"#).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(pages_with(&exe, "example.test").unwrap(), b"[[],[]]");
        assert!(pages_with(&exe, "unrelated.test").is_err());
    }
}
