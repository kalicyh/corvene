//! Git config reads and writes for the Settings dialogs - GHD `lib/git/config.ts`
//! (`getConfigValue`, `getGlobalConfigValue`, `getBooleanConfigValue`,
//! `getGlobalBooleanConfigValue`, `getGlobalConfigPath`, `setConfigValue`,
//! `setGlobalConfigValue`, `addSafeDirectory`, `removeConfigValue`,
//! `setDefaultBranch`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use corvene_models::{GitAuthor, Identity};

use crate::detect::GitBinary;
use crate::error::Result;
use crate::process::GitCommand;

fn value_of(cmd: GitCommand) -> Option<String> {
    cmd.allow_exit_code(1)
        .run()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| o.stdout_string().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// An identity selected by Git's conditional remote URL includes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentityRule {
    pub name: String,
    pub email: String,
    pub pattern: String,
    pub config: PathBuf,
    pub host: String,
    pub login: Option<String>,
    pub avatar: Option<String>,
}

/// Keep the unconditional identity separate from includeIf rules, even when
/// the current working directory matches a rule.
pub fn global_identities(git: Arc<GitBinary>) -> Result<(Identity, Vec<IdentityRule>)> {
    let output = GitCommand::new(git.clone())
        .args(["config", "--global", "--no-includes", "--show-origin", "-z", "--get-regexp",
            r"^(user\.(name|email)|includeif\.hasconfig:remote\.\*\.url:.*\.path|desktopaccount\..*\.(login|avatarurl)|desktopidentity\..*\.avatarurl)$"])
        .allow_exit_code(1).run()?.stdout_string()?;
    let mut fields = output.split_terminator('\0');
    let mut global = Identity::default();
    let mut hints = std::collections::HashMap::new();
    let mut includes = Vec::new();
    while let (Some(origin), Some(entry)) = (fields.next(), fields.next()) {
        let Some((key, value)) = entry.split_once('\n') else {
            continue;
        };
        let value = value.trim();
        if key == "user.name" || key == "user.email" {
            let dest = if key == "user.name" {
                &mut global.name
            } else {
                &mut global.email
            };
            *dest = (!value.is_empty()).then(|| value.to_owned());
            continue;
        }
        if value.is_empty() {
            continue;
        }
        if let Some(pattern) = key
            .strip_prefix("includeif.hasconfig:remote.*.url:")
            .and_then(|s| s.strip_suffix(".path"))
        {
            let origin = Path::new(origin.strip_prefix("file:").unwrap_or(origin));
            let path = if let Some(relative) = value.strip_prefix("~/") {
                let Some(home) = std::env::home_dir() else {
                    continue;
                };
                home.join(relative)
            } else {
                origin.parent().unwrap_or(Path::new("")).join(value)
            };
            includes.push((pattern.to_owned(), path));
        } else {
            hints.insert(key.to_lowercase(), value.to_owned());
        }
    }
    let mut files = std::collections::HashMap::new();
    let mut rules = Vec::new();
    for (pattern, config) in includes {
        let Some((name, email)) = files
            .entry(config.clone())
            .or_insert_with(|| {
                if !config.is_file() {
                    return None;
                }
                let values = GitCommand::new(git.clone())
                    .args(["config", "--no-includes", "-z", "--file"])
                    .arg(&config)
                    .args(["--get-regexp", r"^user\.(name|email)$"])
                    .run()
                    .ok()?
                    .stdout_string()
                    .ok()?;
                let mut name = None;
                let mut email = None;
                for entry in values.split_terminator('\0') {
                    match entry.split_once('\n') {
                        Some(("user.name", v)) => name = Some(v.trim().to_owned()),
                        Some(("user.email", v)) => email = Some(v.trim().to_owned()),
                        _ => {}
                    }
                }
                Some((
                    name.filter(|s| !s.is_empty())?,
                    email.filter(|s| !s.is_empty())?,
                ))
            })
            .clone()
        else {
            continue;
        };
        let authority = pattern
            .split_once("://")
            .map_or(pattern.as_str(), |(_, rest)| rest)
            .split('/')
            .next()
            .unwrap_or_default();
        let host = authority
            .rsplit('@')
            .next()
            .unwrap_or_default()
            .split(':')
            .next()
            .unwrap_or_default()
            .to_lowercase();
        let login = hints.get(&format!("desktopaccount.{host}.login")).cloned();
        let avatar = hints
            .get(&format!(
                "desktopidentity.{}.avatarurl",
                email.to_lowercase()
            ))
            .or_else(|| hints.get(&format!("desktopaccount.{host}.avatarurl")))
            .cloned();
        rules.push(IdentityRule {
            name,
            email,
            pattern,
            config,
            host,
            login,
            avatar,
        });
    }
    Ok((global, rules))
}

pub fn global_identity_rules(git: Arc<GitBinary>) -> Result<Vec<IdentityRule>> {
    global_identities(git).map(|(_, rules)| rules)
}

/// Both keys are optional: an existing repository may override just one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalAuthor {
    pub name: Option<String>,
    pub email: Option<String>,
}

impl From<GitAuthor> for LocalAuthor {
    fn from(author: GitAuthor) -> Self {
        Self {
            name: Some(author.name),
            email: Some(author.email),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepositoryAuthors {
    pub inherited: Identity,
    pub local: LocalAuthor,
    pub effective: Identity,
}

/// Ask Git in this worktree so hasconfig, gitdir and onbranch rules are
/// evaluated even when the repository currently overrides both fields.
pub fn repository_authors(git: Arc<GitBinary>, workdir: &Path) -> Result<RepositoryAuthors> {
    let config = crate::handle::open(workdir)?.common_dir().join("config");
    let config = dunce::canonicalize(&config).unwrap_or(config);
    let output = GitCommand::new(git)
        .current_dir(workdir)
        .args([
            "config",
            "--includes",
            "--show-scope",
            "--show-origin",
            "-z",
            "--get-regexp",
            r"^user\.(name|email)$",
        ])
        .allow_exit_code(1)
        .run()?
        .stdout_string()?;
    let mut fields = output.split_terminator('\0');
    let mut result = RepositoryAuthors::default();
    while let (Some(scope), Some(origin), Some(entry)) =
        (fields.next(), fields.next(), fields.next())
    {
        let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
        let (effective, inherited, local) = match key {
            "user.name" => (
                &mut result.effective.name,
                &mut result.inherited.name,
                &mut result.local.name,
            ),
            "user.email" => (
                &mut result.effective.email,
                &mut result.inherited.email,
                &mut result.local.email,
            ),
            _ => continue,
        };
        *effective = Some(value.to_owned());
        // Git reports files included by .git/config as "local" too. Only
        // values in the actual config file belong to the switcher.
        let direct = scope == "local"
            && origin.strip_prefix("file:").is_some_and(|file| {
                let path = workdir.join(file);
                path == config || dunce::canonicalize(path).is_ok_and(|path| path == config)
            });
        if direct {
            *local = effective.clone();
            result.effective.local = true;
        } else {
            *inherited = effective.clone();
        }
    }
    Ok(result)
}

/// Share the repository settings writer with the commit form. Never change
/// the global config. Restore the first key if the second write fails.
pub fn set_repository_author(
    git: Arc<GitBinary>,
    workdir: &Path,
    before: &LocalAuthor,
    after: &LocalAuthor,
) -> Result<()> {
    let write = |key: &str, value: &Option<String>| match value {
        Some(v) => set_local_config_value(git.clone(), workdir, key, v),
        None => remove_local_config_value(git.clone(), workdir, key),
    };
    if before.name != after.name {
        write("user.name", &after.name)?;
    }
    if before.email != after.email
        && let Err(error) = write("user.email", &after.email)
    {
        if before.name != after.name {
            write("user.name", &before.name)?;
        }
        return Err(error);
    }
    Ok(())
}

/// `git config --local --get <key>` inside `workdir`.
pub fn local_config_value(git: Arc<GitBinary>, workdir: &Path, key: &str) -> Option<String> {
    value_of(
        GitCommand::new(git)
            .args(["config", "--local", "--get", key])
            .current_dir(workdir),
    )
}

/// Corvene (`1211-issuetracker-links`): an `[issuetracker "<name>"]`
/// section of a repository's `.issuetracker` file (the format GitLens and
/// Git Extensions read): `regex` finds references, `url` links them with
/// `$1`… for the regex's groups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IssueTracker {
    pub name: String,
    pub regex: String,
    pub url: String,
}

/// The trackers of `workdir`'s `.issuetracker` with both a `regex` and a
/// `url` (`git config -f .issuetracker -z --get-regexp ^issuetracker\.`);
/// none when there is no such file.
pub fn issue_trackers(git: Arc<GitBinary>, workdir: &Path) -> Vec<IssueTracker> {
    if !workdir.join(".issuetracker").is_file() {
        return Vec::new();
    }
    GitCommand::new(git)
        .args([
            "config",
            "-f",
            ".issuetracker",
            "-z",
            "--get-regexp",
            r"^issuetracker\.",
        ])
        .current_dir(workdir)
        .allow_any_exit_code()
        .run()
        .ok()
        .map(|out| parse_issue_trackers(&String::from_utf8_lossy(&out.stdout)))
        .unwrap_or_default()
}

/// `git config -z --get-regexp` output (`<key>\n<value>\0` per entry) as
/// trackers, in the order they first appear.
fn parse_issue_trackers(output: &str) -> Vec<IssueTracker> {
    let mut trackers: Vec<IssueTracker> = Vec::new();
    for entry in output.split('\0') {
        let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
        let Some(rest) = key.strip_prefix("issuetracker.") else {
            continue;
        };
        let Some((name, variable)) = rest.rsplit_once('.') else {
            continue;
        };
        let at = match trackers.iter().position(|t| t.name == name) {
            Some(at) => at,
            None => {
                trackers.push(IssueTracker {
                    name: name.to_string(),
                    ..IssueTracker::default()
                });
                trackers.len() - 1
            }
        };
        match variable {
            "regex" => trackers[at].regex = value.to_string(),
            "url" => trackers[at].url = value.to_string(),
            _ => {}
        }
    }
    trackers.retain(|t| !t.regex.is_empty() && !t.url.is_empty());
    trackers
}

/// `git config --global --get <key>`.
pub fn global_config_value(git: Arc<GitBinary>, key: &str) -> Option<String> {
    value_of(GitCommand::new(git).args(["config", "--global", "--get", key]))
}

/// `git config --global --get-all <key>`: every value of a multi-valued key.
pub fn global_config_values(git: Arc<GitBinary>, key: &str) -> Vec<String> {
    GitCommand::new(git)
        .args(["config", "--global", "--get-all", key])
        .allow_exit_code(1)
        .run()
        .ok()
        .and_then(|out| out.stdout_string().ok())
        .map(|out| out.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

/// GHD `getConfigValueInPath(.., 'bool')`: `git config -z [--global |
/// --local] --type bool <key>`, `None` when unset (exit 1), else whether
/// git's canonical value differs from `false` (`off`, `no` and `0` are
/// false; `on`, `yes` and `1` true).
fn boolean_value_of(cmd: GitCommand) -> Option<bool> {
    let out = cmd.allow_exit_code(1).run().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.split('\0').next().unwrap_or_default() != "false")
}

/// GHD `getBooleanConfigValue`: `key` as git reads it in `workdir` (every
/// scope, or the repository's own with `only_local`), canonicalised as a
/// boolean.
pub fn boolean_config_value(
    git: Arc<GitBinary>,
    workdir: &Path,
    key: &str,
    only_local: bool,
) -> Option<bool> {
    let mut cmd = GitCommand::new(git)
        .args(["config", "-z"])
        .current_dir(workdir);
    if only_local {
        cmd = cmd.arg("--local");
    }
    boolean_value_of(cmd.args(["--type", "bool", key]))
}

/// GHD `getGlobalBooleanConfigValue`: the global `key` canonicalised as a
/// boolean.
pub fn global_boolean_config_value(git: Arc<GitBinary>, key: &str) -> Option<bool> {
    boolean_value_of(GitCommand::new(git).args(["config", "-z", "--global", "--type", "bool", key]))
}

/// GHD `getGlobalConfigPath`: the global config file as git sees it
/// (`GIT_CONFIG_GLOBAL`, `~/.gitconfig` or the XDG file), the path `git
/// config --edit --global` hands its editor (`GIT_EDITOR='printf %s'`),
/// normalised. git creates the file when it does not exist yet.
pub fn global_config_path(git: Arc<GitBinary>) -> Result<PathBuf> {
    let out = GitCommand::new(git)
        .args(["config", "--edit", "--global"])
        .env("GIT_EDITOR", "printf %s")
        .run()?;
    let path = PathBuf::from(out.stdout_string()?);
    // `path.normalize`: drop `.` components and resolve `..` lexically
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir
                if matches!(
                    normalized.components().next_back(),
                    Some(std::path::Component::Normal(_))
                ) =>
            {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    Ok(normalized)
}

/// The branch `branch` was created from, as VS Code records it
/// (`branch.<branch>.vscode-merge-base`; Corvene writes it too, flag
/// `1202-update-from-parent-branch`).
pub fn branch_merge_base(git: Arc<GitBinary>, workdir: &Path, branch: &str) -> Option<String> {
    crate::config_value(git, workdir, &format!("branch.{branch}.vscode-merge-base"))
}

/// Records `parent` as the branch `branch` was created from
/// ([`branch_merge_base`]).
pub fn set_branch_merge_base(
    git: Arc<GitBinary>,
    workdir: &Path,
    branch: &str,
    parent: &str,
) -> Result<()> {
    set_local_config_value(
        git,
        workdir,
        &format!("branch.{branch}.vscode-merge-base"),
        parent,
    )
}

/// GHD `setConfigValue`: `git config --replace-all <key> <value>` in
/// `workdir`'s own config, so a key with several values ends up with one.
pub fn set_local_config_value(
    git: Arc<GitBinary>,
    workdir: &Path,
    key: &str,
    value: &str,
) -> Result<()> {
    GitCommand::new(git)
        .args(["config", "--local", "--replace-all", key, value])
        .current_dir(workdir)
        .run()?;
    Ok(())
}

/// GHD `setGlobalConfigValue`: `git config --global --replace-all <key>
/// <value>`.
pub fn set_global_config_value(git: Arc<GitBinary>, key: &str, value: &str) -> Result<()> {
    GitCommand::new(git)
        .args(["config", "--global", "--replace-all", key, value])
        .run()?;
    Ok(())
}

/// GHD `addSafeDirectory` (`addGlobalConfigValueIfMissing`): `git config
/// --global --add safe.directory <path>` unless the value is already there
/// ("Trust Repository" for a repository git considers unsafe). On Windows a
/// UNC path (`//server/share`) gets git's `%(prefix)/` in front.
pub fn add_safe_directory(git: Arc<GitBinary>, path: &Path) -> Result<()> {
    let mut value = path.to_string_lossy().into_owned();
    if cfg!(windows) && value.starts_with('/') {
        value = format!("%(prefix)/{value}");
    }
    let out = GitCommand::new(git.clone())
        .args(["config", "--global", "-z", "--get-all", "safe.directory"])
        .allow_exit_code(1)
        .run()?;
    let present = out.status.success()
        && String::from_utf8_lossy(&out.stdout)
            .split('\0')
            .any(|v| v == value);
    if !present {
        GitCommand::new(git)
            .args(["config", "--global", "--add", "safe.directory"])
            .arg(&value)
            .run()?;
    }
    Ok(())
}

/// Flag `explain-trust-failure`: whether git still refuses `path` as an
/// unsafe repository (checked with `rev-parse --git-dir`). `Some` carries
/// the `safe.directory` value git suggests in its refusal, when it names one.
pub fn still_unsafe(git: Arc<GitBinary>, path: &Path) -> Option<Option<String>> {
    match GitCommand::new(git)
        .args(["rev-parse", "--git-dir"])
        .current_dir(path)
        .run()
    {
        Err(crate::error::GitError::Failed { stderr, .. })
            if crate::error::dubious_ownership_path(&stderr).is_some() =>
        {
            Some(suggested_safe_directory(&stderr))
        }
        _ => None,
    }
}

/// The value in git's "git config --global --add safe.directory <value>"
/// advice, unquoted.
fn suggested_safe_directory(stderr: &str) -> Option<String> {
    const MARKER: &str = "--add safe.directory ";
    let line = stderr.lines().find(|l| l.contains(MARKER))?;
    let value = line[line.find(MARKER)? + MARKER.len()..].trim();
    let value = value
        .strip_prefix('\'')
        .and_then(|v| v.strip_suffix('\''))
        .unwrap_or(value);
    (!value.is_empty()).then(|| value.to_string())
}

/// GHD `removeConfigValue`: `git config --local --unset-all <key>`; a
/// missing key (exit 5) is not an error (GHD's is).
/// `git config --global --unset-all <key>` (nothing to remove is fine).
pub fn remove_global_config_value(git: Arc<GitBinary>, key: &str) -> Result<()> {
    GitCommand::new(git)
        .args(["config", "--global", "--unset-all", key])
        .allow_exit_code(5)
        .run()?;
    Ok(())
}

pub fn remove_local_config_value(git: Arc<GitBinary>, workdir: &Path, key: &str) -> Result<()> {
    GitCommand::new(git)
        .args(["config", "--local", "--unset-all", key])
        .current_dir(workdir)
        .allow_exit_code(5)
        .run()?;
    Ok(())
}

/// GHD `setDefaultBranch`: `init.defaultBranch` in the global config.
pub fn set_default_branch(git: Arc<GitBinary>, name: &str) -> Result<()> {
    set_global_config_value(git, "init.defaultBranch", name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::find_git;

    #[test]
    fn global_identity_rules_follow_relative_includes_and_email_precedence() {
        let dir = tempfile::tempdir().unwrap();
        let global = dir.path().join("gitconfig");
        std::fs::write(
            &global,
            r#"
[includeIf "hasconfig:remote.*.url:https://gitea.example.test/**"]
    path = work identity
[includeIf "hasconfig:remote.*.url:git@github.com:team/**"]
    path = work identity
[includeIf "hasconfig:remote.*.url:https://missing.example.test/**"]
    path = missing
[desktopAccount "gitea.example.test"]
    login = me
    avatarURL = https://gitea.example.test/old
[desktopIdentity "work@example.test"]
    avatarURL = file:///my%20image.png
"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("work identity"),
            "[user]\nname = Work Name\nemail = Work@Example.test\n",
        )
        .unwrap();
        let git = Arc::new(crate::find_git().unwrap());
        let rules =
            crate::process::with_env(&[("GIT_CONFIG_GLOBAL", global.to_str().unwrap())], || {
                global_identity_rules(git)
            })
            .unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].host, "gitea.example.test");
        assert_eq!(rules[1].host, "github.com");
        assert_eq!(rules[0].login.as_deref(), Some("me"));
        assert_eq!(rules[0].name, "Work Name");
        assert_eq!(rules[0].avatar.as_deref(), Some("file:///my%20image.png"));
        assert_eq!(rules[1].avatar, rules[0].avatar);
    }

    #[test]
    fn reads_the_suggested_safe_directory() {
        let stderr = "fatal: detected dubious ownership in repository at '//server/share/repo'\n\
                      To add an exception for this directory, call:\n\n\
                      \tgit config --global --add safe.directory '%(prefix)///server/share/repo'\n";
        assert_eq!(
            suggested_safe_directory(stderr).as_deref(),
            Some("%(prefix)///server/share/repo")
        );
        assert_eq!(
            suggested_safe_directory("fatal: not a git repository"),
            None
        );
    }

    #[test]
    fn reads_issue_trackers() {
        let git = Arc::new(find_git().expect("git"));
        let dir = tempfile::tempdir().unwrap();
        assert!(issue_trackers(git.clone(), dir.path()).is_empty());
        std::fs::write(
            dir.path().join(".issuetracker"),
            "[issuetracker \"Jira.Main\"]\n\tregex = \"(PROJ-\\\\d+)\"\n\
             \turl = \"https://jira.example/browse/$1\"\n\
             [issuetracker \"half\"]\n\tregex = x\n",
        )
        .unwrap();
        assert_eq!(
            issue_trackers(git, dir.path()),
            vec![IssueTracker {
                name: "Jira.Main".into(),
                regex: r"(PROJ-\d+)".into(),
                url: "https://jira.example/browse/$1".into(),
            }]
        );
    }

    #[test]
    fn repository_authors_follow_includes_and_only_override_the_selected_repo() {
        let dir = tempfile::tempdir().unwrap();
        let global = dir.path().join("gitconfig");
        let raw = "[user]\nname = Public\nemail = public@example.test\n\
                   [includeIf \"hasconfig:remote.*.url:https://gitea.example.test/**\"]\npath = team\n";
        std::fs::write(&global, raw).unwrap();
        std::fs::write(
            dir.path().join("team"),
            "[user]\nname = 团队\nemail = team@example.test\n",
        )
        .unwrap();
        let git = Arc::new(find_git().unwrap());
        let public = dir.path().join("public");
        let team = dir.path().join("team-repo");
        crate::process::with_env(
            &[
                ("GIT_CONFIG_GLOBAL", global.to_str().unwrap()),
                ("GIT_CONFIG_NOSYSTEM", "1"),
            ],
            || {
                let run = |dir: &Path, args: &[&str]| {
                    GitCommand::new(git.clone())
                        .current_dir(dir)
                        .args(args.iter().copied())
                        .run()
                        .unwrap()
                        .stdout_string()
                        .unwrap()
                };
                for path in [&public, &team] {
                    std::fs::create_dir(path).unwrap();
                    run(path, &["init", "-q"]);
                }
                run(
                    &team,
                    &[
                        "remote",
                        "add",
                        "origin",
                        "https://gitea.example.test/team/project",
                    ],
                );
                run(&team, &["config", "user.signingkey", "keep"]);
                let (base, rules) = global_identities(git.clone()).unwrap();
                assert_eq!(base.name.as_deref(), Some("Public"));
                assert_eq!(rules[0].name, "团队");
                let read = |path: &Path| repository_authors(git.clone(), path).unwrap();
                let automatic = read(&team);
                assert!(!automatic.effective.local);
                assert_eq!(automatic.inherited.name.as_deref(), Some("团队"));
                assert_eq!(automatic.effective, automatic.inherited);
                let custom = LocalAuthor {
                    name: base.name.clone(),
                    email: base.email.clone(),
                };
                set_repository_author(git.clone(), &team, &automatic.local, &custom).unwrap();
                let current = read(&team);
                assert_eq!(current.local, custom);
                assert!(current.effective.local);
                assert_eq!(current.inherited, automatic.inherited);
                assert_eq!(read(&public).effective, base);
                for message in ["One", "Two"] {
                    run(&team, &["commit", "--allow-empty", "-qm", message]);
                }
                assert_eq!(
                    run(&team, &["log", "--format=%an <%ae>"]),
                    "Public <public@example.test>\nPublic <public@example.test>\n"
                );
                let partial = LocalAuthor {
                    name: None,
                    email: Some("me@example.test".into()),
                };
                set_repository_author(git.clone(), &team, &custom, &partial).unwrap();
                assert_eq!(read(&team).local, partial);
                assert_eq!(read(&team).effective.name.as_deref(), Some("团队"));
                set_repository_author(git.clone(), &team, &partial, &LocalAuthor::default())
                    .unwrap();
                assert_eq!(read(&team), automatic);
                run(
                    &public,
                    &["config", "--local", "include.path", "../../team"],
                );
                let included = read(&public);
                assert_eq!(included.local, LocalAuthor::default());
                assert_eq!(included.inherited.name.as_deref(), Some("团队"));
                assert_eq!(included.effective, included.inherited);
                set_repository_author(git.clone(), &public, &included.local, &custom).unwrap();
                assert_eq!(read(&public).local, custom);
                set_repository_author(git.clone(), &public, &custom, &LocalAuthor::default())
                    .unwrap();
                assert_eq!(read(&public), included);
                assert_eq!(
                    run(&team, &["config", "--local", "--get", "user.signingkey"]).trim(),
                    "keep"
                );
                assert_eq!(std::fs::read_to_string(&global).unwrap(), raw);
            },
        );
    }

    #[test]
    fn local_values_round_trip() {
        let git = Arc::new(find_git().expect("git"));
        let dir = tempfile::tempdir().unwrap();
        GitCommand::new(git.clone())
            .args(["init", "-q"])
            .current_dir(dir.path())
            .run()
            .unwrap();
        assert_eq!(
            local_config_value(git.clone(), dir.path(), "user.name"),
            None
        );
        set_local_config_value(git.clone(), dir.path(), "user.name", "Local Ada").unwrap();
        assert_eq!(
            local_config_value(git.clone(), dir.path(), "user.name").as_deref(),
            Some("Local Ada")
        );
        remove_local_config_value(git.clone(), dir.path(), "user.name").unwrap();
        remove_local_config_value(git.clone(), dir.path(), "user.name").unwrap();
        assert_eq!(local_config_value(git, dir.path(), "user.name"), None);
    }
}
