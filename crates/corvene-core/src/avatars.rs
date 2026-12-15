//! Avatar cache (GHD `ui/lib/avatar.tsx` + `AvatarStore`): commit authors
//! resolve through GitHub's e-mail avatar endpoint, signed-in accounts
//! through their API `avatar_url`. Images land in `~/Library/Caches/Corvene/avatars`
//! and are loaded from there afterwards. An Enterprise Server repository's
//! authors resolve through that server's endpoint, as in GHD.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::host::Host;
use crate::{AppState, HostEndpoint, HostKind, flags::ids};
use corvene_git::config::IdentityRule;
use tracing::debug;

use crate::dispatcher::Dispatcher;
use crate::remote::spawn_bg;

const IDENTITY_CACHE: &str = "git-identity-avatar-cache";

#[derive(Clone, Debug)]
pub struct GitIdentity {
    pub email: String,
    pub name: String,
    pub rules: Vec<IdentityRule>,
}

impl GitIdentity {
    pub fn gitea(&self) -> Option<(&str, &str)> {
        self.rules.iter().find_map(|r| {
            let login = r.login.as_deref()?;
            (r.host.starts_with("gitea.") && !login.is_empty()).then_some((r.host.as_str(), login))
        })
    }
}

#[derive(Default)]
pub struct GitIdentities {
    pub global: crate::Identity,
    pub groups: Vec<GitIdentity>,
    pub loading: bool,
    pub error: Option<String>,
    generation: u64,
    urls: HashMap<String, String>,
    pending: std::collections::HashSet<String>,
}

impl GitIdentities {
    /// Picture supplied by the Git rule or its host, before local edits.
    pub fn picture(&self, email: &str) -> Option<&str> {
        self.urls.get(email).map(String::as_str)
    }
}

fn grouped_rules(rules: Vec<IdentityRule>) -> Vec<GitIdentity> {
    let mut groups: Vec<GitIdentity> = Vec::new();
    let mut indices = HashMap::new();
    for rule in rules {
        let ix = indices
            .entry(rule.email.trim().to_lowercase())
            .or_insert_with(|| {
                let ix = groups.len();
                groups.push(GitIdentity {
                    email: rule.email.clone(),
                    name: rule.name.clone(),
                    rules: Vec::new(),
                });
                ix
            });
        let group = &mut groups[*ix];
        if rule.host.starts_with("gitea.")
            && !group.rules.iter().any(|r| r.host.starts_with("gitea."))
        {
            group.name = rule.name.clone();
            group.email = rule.email.clone();
        }
        group.rules.push(rule);
    }
    groups
}

pub fn picture_uri(path: &std::path::Path) -> Result<String, &'static str> {
    let ext = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp")
        || !path.is_file()
        || imagesize::size(path).is_err()
    {
        return Err(crate::i18n::tr("Choose a PNG, JPEG, GIF or WebP image."));
    }
    Ok(corvene_platform::file_url::file_uri(path))
}

pub fn local_picture(url: &str) -> Option<PathBuf> {
    let path = url.strip_prefix("file://")?;
    let path = path
        .strip_prefix("localhost/")
        .map(|p| format!("/{p}"))
        .unwrap_or_else(|| path.to_owned());
    if !path.starts_with('/') {
        return None;
    }
    let path = crate::app_url::percent_decode(&path, false);
    #[cfg(windows)]
    let path = path.trim_start_matches('/');
    let path = PathBuf::from(path);
    path.is_absolute().then_some(path)
}

/// Fetch the public Gitea profile using the existing host client and no app credentials.
fn gitea_picture_url(host: &str, login: &str) -> Result<String, String> {
    if !host.starts_with("gitea.") || login.is_empty() {
        return Err(crate::i18n::tr("Missing Gitea host or username.").to_owned());
    }
    let endpoint = HostEndpoint::parse(HostKind::Gitea, host, false).map_err(|e| e.to_string())?;
    corvene_hosts::gitea::Gitea::new(endpoint, "")
        .profile_avatar(login)
        .map_err(|err| match err.status() {
            Some(status) => format!("{host} (HTTP {status}) {err}"),
            None => format!("{host} · {err}"),
        })?
        .ok_or_else(|| crate::i18n::tr("The Gitea profile has no HTTPS avatar URL.").to_owned())
}

/// A manual selection should only replace the previous picture once both
/// the profile and its actual image have loaded.
pub fn gitea_picture(host: &str, login: &str) -> Result<(String, PathBuf), String> {
    let url = gitea_picture_url(host, login)?;
    let path = fetch_image(&url)?;
    Ok((url, path))
}

impl AppState {
    pub fn identity_avatar(&self, key: &str) -> Option<&str> {
        self.settings
            .identity_avatars
            .get(key)
            .map(String::as_str)
            .or_else(|| self.identities.picture(key))
    }
}

impl Dispatcher {
    /// Refresh on startup, when Accounts opens, and when the flags change.
    pub fn load_identity_rules(cx: &mut dyn Host) {
        let task = Self::state(cx).update(cx, |s, cx| {
            s.identities.generation += 1;
            s.identities.pending.clear();
            s.identities.error = None;
            let pictures = s.flags.bool(ids::GIT_IDENTITY_AVATARS);
            if !pictures
                && !s.flags.bool(ids::GIT_IDENTITY_RULES)
                && !s.flags.bool(ids::COMMIT_AUTHOR_SWITCHER)
            {
                s.identities.global = crate::Identity::default();
                s.identities.groups.clear();
                s.identities.urls.clear();
                s.identities.loading = false;
                cx.notify();
                return None;
            }
            let Some(git) = s.git.clone() else {
                s.identities.loading = false;
                s.identities.error = Some(crate::i18n::tr("Git is not available").to_owned());
                cx.notify();
                return None;
            };
            s.identities.loading = true;
            cx.notify();
            Some((git, s.identities.generation, pictures))
        });
        let Some((git, generation, pictures)) = task else {
            return;
        };
        spawn_bg(
            cx,
            move || corvene_git::config::global_identities(git).map_err(|e| e.to_string()),
            move |result, cx| {
                let jobs = Self::state(cx).update(cx, |s, cx| {
                    let mut jobs = Vec::new();
                    if s.identities.generation != generation {
                        return jobs;
                    }
                    s.identities.loading = false;
                    cx.notify();
                    let (global, mut rules) = match result {
                        Ok(rules) => rules,
                        Err(error) => {
                            s.identities.error = Some(error);
                            s.identities.global = crate::Identity::default();
                            s.identities.groups.clear();
                            return jobs;
                        }
                    };
                    // Existing signed-in host metadata can fill in missing Desktop hints.
                    for rule in &mut rules {
                        if let Some(account) = s.host_accounts().find(|a| {
                            a.kind() == HostKind::Gitea
                                && a.endpoint.host() == rule.host
                                && a.emails.iter().any(|e| e.eq_ignore_ascii_case(&rule.email))
                        }) {
                            rule.login.get_or_insert_with(|| account.login.clone());
                            if rule.avatar.is_none() {
                                rule.avatar = account.avatar_url.clone();
                            }
                        }
                    }
                    let groups = grouped_rules(rules);
                    let cached = s
                        .store
                        .get::<HashMap<String, String>>(IDENTITY_CACHE)
                        .ok()
                        .flatten()
                        .unwrap_or_default();
                    let mut urls = HashMap::new();
                    for group in &groups {
                        let key = group.email.to_lowercase();
                        if let Some(url) = group.rules.iter().find_map(|r| r.avatar.as_ref()) {
                            urls.insert(key, url.clone());
                        } else if pictures && let Some((host, login)) = group.gitea() {
                            let cache_key = format!("{key}|{host}|{login}");
                            if let Some(url) = cached.get(&cache_key) {
                                urls.insert(key, url.clone());
                            } else if !s.settings.identity_avatars.contains_key(&key) {
                                s.identities.pending.insert(key.clone());
                                jobs.push((key, host.to_owned(), login.to_owned(), cache_key));
                            }
                        }
                    }
                    s.identities.global = global;
                    s.identities.groups = groups;
                    s.identities.urls = urls;
                    jobs
                });
                Self::sync_identity_avatars(cx);
                if jobs.is_empty() {
                    return;
                }
                spawn_bg(
                    cx,
                    move || {
                        jobs.into_iter()
                            .map(|(key, host, login, cache_key)| {
                                let url = gitea_picture_url(&host, &login)
                                    .inspect_err(|err| debug!(%err, "Gitea profile lookup failed"))
                                    .ok();
                                (key, cache_key, url)
                            })
                            .collect::<Vec<_>>()
                    },
                    move |results, cx| {
                        Self::state(cx).update(cx, |s, cx| {
                            if s.identities.generation != generation {
                                return;
                            }
                            let mut cached = s
                                .store
                                .get::<HashMap<String, String>>(IDENTITY_CACHE)
                                .ok()
                                .flatten()
                                .unwrap_or_default();
                            for (key, cache_key, url) in results {
                                s.identities.pending.remove(&key);
                                if let Some(url) = url {
                                    cached.insert(cache_key, url.clone());
                                    s.identities.urls.insert(key, url);
                                }
                            }
                            if let Err(err) = s.store.set(IDENTITY_CACHE, &cached) {
                                tracing::warn!(%err, "could not cache identity pictures");
                            }
                            cx.notify();
                        });
                        Self::sync_identity_avatars(cx);
                    },
                );
            },
        );
    }

    pub(crate) fn sync_identity_avatars(cx: &mut dyn Host) {
        let emails = Self::state(cx).update(cx, |s, cx| {
            let mut urls = HashMap::new();
            if s.flags.bool(ids::GIT_IDENTITY_AVATARS) {
                urls.clone_from(&s.identities.urls);
                urls.extend(s.settings.identity_avatars.clone());
            }
            // Leave ordinary GitHub avatars alone unless a custom image took
            // their place. A stale in-flight download cannot overwrite it.
            s.avatars.retain(|email, entry| {
                if email.starts_with("url:") {
                    return true;
                }
                let selected = urls.get(email);
                if entry.custom || selected.is_some() {
                    return entry.custom
                        && selected.is_some()
                        && entry.source.as_ref() == selected
                        && (entry.loading || entry.path.is_some());
                }
                true
            });
            cx.notify();
            urls.into_keys().collect::<Vec<_>>()
        });
        for email in emails {
            Self::request_avatar_for_email(&email, cx);
        }
    }
}

/// One cached (or in-flight) avatar, keyed by lower-case e-mail or `url:<url>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AvatarEntry {
    pub path: Option<PathBuf>,
    pub loading: bool,
    /// Reject late results from a previous identity picture.
    source: Option<String>,
    custom: bool,
}

pub type Avatars = HashMap<String, AvatarEntry>;

const AVATAR_SIZE: u32 = 64;

/// `getAvatarUrlCandidates` for a commit author e-mail. `api_base` is the
/// selected repository's GitHub endpoint: an Enterprise Server answers on
/// its own `enterprise/avatars/u/e`, a ghe.com host only with an avatar
/// token (which Corvene does not fetch), anything else on GitHub.com's
/// (`getEmailAvatarUrl`).
fn candidates_for_email(
    email: &str,
    accounts: &[corvene_models::Account],
    api_base: Option<&str>,
) -> Vec<String> {
    let mut out = Vec::new();
    for account in accounts {
        if account.emails.iter().any(|e| e.eq_ignore_ascii_case(email))
            && let Some(url) = &account.avatar_url
        {
            out.push(with_size(url));
        }
    }
    let endpoint = api_base.map(corvene_github::Endpoint::from_api_base);
    let query = format!("email={}&s={AVATAR_SIZE}", urlencode(email));
    match endpoint.filter(|e| !e.is_dotcom()) {
        // `isGHE`: needs `api.getAvatarToken()`
        Some(e) if e.host().to_ascii_lowercase().ends_with(".ghe.com") => {}
        // `isGHES`
        Some(e) => out.push(format!("{}/enterprise/avatars/u/e?{query}", e.api_base)),
        // GitHub's e-mail avatar endpoint falls back to Gravatar server-side.
        None => out.push(format!("https://avatars.githubusercontent.com/u/e?{query}")),
    }
    out
}

fn with_size(url: &str) -> String {
    if url.contains('?') {
        format!("{url}&s={AVATAR_SIZE}")
    } else {
        format!("{url}?s={AVATAR_SIZE}")
    }
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn cache_file(url: &str) -> PathBuf {
    // FNV-1a keeps the file name short and stable per URL.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in url.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    corvene_platform::paths::cache_dir()
        .join("avatars")
        .join(format!("{hash:016x}"))
}

fn fetch_image(url: &str) -> Result<PathBuf, String> {
    let file = cache_file(url);
    if file.is_file() && imagesize::size(&file).is_ok() {
        return Ok(file);
    }
    let bytes = corvene_github::download_avatar(url).map_err(|err| err.to_string())?;
    // Some hosts return a sign-in page with HTTP 200.
    imagesize::blob_size(&bytes)
        .map_err(|_| crate::i18n::tr("The server did not return an image."))?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|err| err.to_string())?;
    }
    std::fs::write(&file, bytes).map_err(|err| err.to_string())?;
    Ok(file)
}

/// Download the first candidate that answers; cached files win.
fn fetch(candidates: Vec<String>) -> Option<PathBuf> {
    for url in candidates {
        if url.starts_with("file://") {
            return local_picture(&url).filter(|path| path.is_file());
        }
        match fetch_image(&url) {
            Ok(file) => return Some(file),
            Err(err) => debug!(%url, %err, "avatar download failed"),
        }
    }
    None
}

impl Dispatcher {
    pub fn preview_identity_picture(email: &str, url: &str, path: PathBuf, cx: &mut dyn Host) {
        Self::state(cx).update(cx, |s, cx| {
            let entry = AvatarEntry {
                path: Some(path),
                source: Some(url.to_owned()),
                ..Default::default()
            };
            s.avatars.insert(format!("url:{url}"), entry.clone());
            if s.flags.bool(ids::GIT_IDENTITY_AVATARS) && s.identity_avatar(email) == Some(url) {
                s.avatars.insert(
                    email.to_owned(),
                    AvatarEntry {
                        custom: true,
                        ..entry
                    },
                );
            }
            cx.notify();
        });
    }

    fn request_avatar(key: String, candidates: Vec<String>, cx: &mut dyn Host) {
        let source = candidates.first().cloned();
        let started = Self::state(cx).update(cx, |s, cx| {
            if s.avatars.contains_key(&key) {
                return false;
            }
            s.avatars.insert(
                key.clone(),
                AvatarEntry {
                    path: None,
                    loading: true,
                    source: source.clone(),
                    custom: s.flags.bool(ids::GIT_IDENTITY_AVATARS)
                        && s.identity_avatar(&key).is_some(),
                },
            );
            cx.notify();
            true
        });
        if !started {
            return;
        }
        spawn_bg(
            cx,
            move || fetch(candidates),
            move |path, cx| {
                Self::state(cx).update(cx, |s, cx| {
                    let Some(entry) = s.avatars.get_mut(&key) else {
                        return;
                    };
                    if entry.source != source {
                        return;
                    }
                    entry.path = path;
                    entry.loading = false;
                    cx.notify();
                });
            },
        );
    }

    /// Commit author / committer avatar by e-mail (no-op once requested).
    pub fn request_avatar_for_email(email: &str, cx: &mut dyn Host) {
        let email = email.trim().to_lowercase();
        if email.is_empty() {
            return;
        }
        if Self::state(cx).read(cx).avatars.contains_key(&email) {
            return;
        }
        let s = Self::state(cx).read(cx);
        if s.flags.bool(ids::GIT_IDENTITY_AVATARS) {
            if let Some(url) = s.identity_avatar(&email) {
                // External pictures must not fall through to GitHub.
                return Self::request_avatar(email, vec![url.to_owned()], cx);
            }
            if s.identities.loading || s.identities.pending.contains(&email) {
                return;
            }
        }
        let api_base = s
            .selected_repository()
            .and_then(|r| r.github.as_ref())
            .map(|g| g.endpoint.clone());
        let candidates = candidates_for_email(&email, &s.accounts, api_base.as_deref());
        Self::request_avatar(email, candidates, cx);
    }

    /// An account's own `avatar_url`.
    pub fn request_avatar_url(url: &str, cx: &mut dyn Host) {
        let key = format!("url:{url}");
        if Self::state(cx).read(cx).avatars.contains_key(&key) {
            return;
        }
        Self::request_avatar(key, vec![with_size(url)], cx);
    }
}

/// Corvene `112-initials-avatars`: up to two upper-case initials of an
/// author name (first and last word), else of the e-mail's local part.
pub fn initials(name: &str, email: &str) -> String {
    let words: Vec<&str> = name
        .split(|c: char| c.is_whitespace() || c == '.' || c == '_' || c == '-')
        .filter(|w| w.chars().next().is_some_and(char::is_alphanumeric))
        .collect();
    let words = if words.is_empty() {
        email
            .split('@')
            .next()
            .unwrap_or("")
            .split(['.', '_', '-', '+'])
            .filter(|w| w.chars().next().is_some_and(char::is_alphanumeric))
            .collect()
    } else {
        words
    };
    let first = |w: &str| {
        w.chars()
            .next()
            .map(|c| c.to_uppercase().collect::<String>())
    };
    match words.as_slice() {
        [] => String::new(),
        [only] => first(only).unwrap_or_default(),
        [head, .., last] => first(head).unwrap_or_default() + &first(last).unwrap_or_default(),
    }
}

/// Corvene `112-initials-avatars`: a stable hue (0–359) for an e-mail.
pub fn initials_hue(email: &str) -> u16 {
    let mut hash: u32 = 0x811c_9dc5;
    for b in email.trim().to_lowercase().bytes() {
        hash ^= b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    (hash % 360) as u16
}

/// Cached image path for an e-mail, if resolved.
pub fn avatar_for_email(avatars: &Avatars, email: &str) -> Option<PathBuf> {
    avatars
        .get(&email.trim().to_lowercase())
        .and_then(|e| e.path.clone())
}

/// Cached image path for an account `avatar_url`, if resolved.
pub fn avatar_for_url(avatars: &Avatars, url: &str) -> Option<PathBuf> {
    avatars
        .get(&format!("url:{url}"))
        .and_then(|e| e.path.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_rules_group_by_email_and_keep_all_matches() {
        let rule = |host: &str, email: &str, name: &str| IdentityRule {
            host: host.into(),
            email: email.into(),
            name: name.into(),
            pattern: format!("https://{host}/**"),
            config: "team".into(),
            avatar: None,
            login: Some("member".into()),
        };
        let groups = grouped_rules(vec![
            rule("github.com", "First@EXAMPLE.test", "First"),
            rule("gitea.example.test", "first@example.test", "Team"),
            rule("github.com", "separate@example.test", "Second"),
        ]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].rules.len(), 2);
        assert_eq!(groups[0].name, "Team");
        assert_eq!(groups[0].gitea(), Some(("gitea.example.test", "member")));
        assert_eq!(groups[1].gitea(), None);
    }

    #[test]
    fn identity_picture_uses_the_exact_local_file_and_no_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("头像 + # %20.png");
        std::fs::write(&path, b"not an image").unwrap();
        assert!(picture_uri(&path).is_err());
        let uri = corvene_platform::file_url::file_uri(&path);
        assert_eq!(local_picture(&uri).as_deref(), Some(path.as_path()));
        assert_eq!(fetch(vec![uri.clone()]), Some(path.clone()));
        std::fs::remove_file(&path).unwrap();
        assert!(fetch(vec![uri]).is_none());
        assert!(local_picture("file://remote/path").is_none());
    }

    #[test]
    fn author_initials() {
        assert_eq!(initials("Ada Lovelace", "a@x.io"), "AL");
        assert_eq!(initials("ada  b. king-lovelace", "a@x.io"), "AL");
        assert_eq!(initials("Mona", "a@x.io"), "M");
        assert_eq!(initials("", "jane.doe@x.io"), "JD");
        assert_eq!(initials(" ", ""), "");
        assert_eq!(initials("élodie", ""), "É");
        assert_eq!(initials_hue("A@x.io"), initials_hue("a@x.io "));
        assert!(initials_hue("a@x.io") < 360);
    }

    #[test]
    fn email_candidates_end_with_the_github_endpoint() {
        let c = candidates_for_email("a+b@example.com", &[], None);
        assert_eq!(
            c,
            vec!["https://avatars.githubusercontent.com/u/e?email=a%2Bb%40example.com&s=64"]
        );
        let dotcom = candidates_for_email("a@b.c", &[], Some("https://api.github.com"));
        assert_eq!(
            dotcom,
            vec!["https://avatars.githubusercontent.com/u/e?email=a%40b.c&s=64"]
        );
        // GHD `getEmailAvatarUrl` for an Enterprise Server
        let ghes = candidates_for_email("a@b.c", &[], Some("https://ghe.corp/api/v3"));
        assert_eq!(
            ghes,
            vec!["https://ghe.corp/api/v3/enterprise/avatars/u/e?email=a%40b.c&s=64"]
        );
        assert!(candidates_for_email("a@b.c", &[], Some("https://api.x.ghe.com")).is_empty());
        assert_ne!(cache_file("x"), cache_file("y"));
    }
}
