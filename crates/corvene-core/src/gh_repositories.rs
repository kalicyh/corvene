//! The selected app account and the active CLI account may see different
//! repositories. Keep the CLI result out of the app account's on-disk cache.
use std::collections::{HashMap, HashSet};

use crate::{AppState, Dispatcher, Host, flags::ids, remote::host_of};
use corvene_github::{Client, Endpoint, api::ApiRepository};
use corvene_models::{Account, GitHubRepository};

#[derive(Default)]
pub struct GhLists {
    loading: HashMap<String, u64>,
    results: HashMap<String, CliRepositories>,
    generation: u64,
}

fn clone_key(url: &str) -> String {
    let key = url.trim_end_matches('/').to_ascii_lowercase();
    key.strip_suffix(".git").unwrap_or(&key).to_owned()
}

fn parse_pages(data: &[u8], account: &Account) -> Result<Vec<GitHubRepository>, serde_json::Error> {
    let pages: Vec<Vec<serde_json::Value>> = serde_json::from_slice(data)?;
    let host = account.host();
    let client = Client::new(Endpoint::from_api_base(&account.endpoint), "");
    let mut seen = HashSet::new();
    Ok(pages
        .into_iter()
        .flatten()
        .filter_map(|value| serde_json::from_value::<ApiRepository>(value).ok())
        .filter(|r| {
            !r.owner.login.is_empty()
                && !r.name.is_empty()
                && r.ssh_url.is_some()
                && r.clone_url.starts_with("https://")
                && host_of(&r.clone_url) == host
                && seen.insert(clone_key(&r.clone_url))
        })
        .map(|repo| client.convert(repo))
        .collect())
}

/// Rebuild only when one of the sources changes. Owner filtering, typing
/// and selection can all read the same slice without merging on each frame.
#[derive(Default)]
struct CliRepositories {
    failed: bool,
    cli: Vec<GitHubRepository>,
    combined: Option<Vec<GitHubRepository>>,
}

impl CliRepositories {
    fn merge(&mut self, native: &[GitHubRepository]) {
        self.combined = None;
        if self.cli.is_empty() || native.is_empty() {
            return;
        }
        let existing: HashSet<_> = native.iter().map(|r| clone_key(&r.clone_url)).collect();
        for repo in &self.cli {
            if !existing.contains(&clone_key(&repo.clone_url)) {
                self.combined
                    .get_or_insert_with(|| native.to_vec())
                    .push(repo.clone());
            }
        }
    }

    fn visible<'a>(&'a self, native: &'a [GitHubRepository]) -> &'a [GitHubRepository] {
        if native.is_empty() {
            &self.cli
        } else {
            self.combined.as_deref().unwrap_or(native)
        }
    }
}

impl AppState {
    pub(crate) fn set_api_repositories(&mut self, key: String, repos: Vec<GitHubRepository>) {
        if let Some(result) = self.gh_repositories.results.get_mut(&key) {
            result.merge(&repos);
        }
        self.api_repositories.insert(key, repos);
    }

    /// Reuse the existing list, owner picker, filtering and sorting for both sources.
    pub fn clone_list(&self, key: &str) -> Option<&[GitHubRepository]> {
        let native = self.api_repositories.get(key).map(Vec::as_slice);
        if self.flags.bool(ids::GH_CLONE_LIST)
            && let Some(extra) = self.gh_repositories.results.get(key)
        {
            return Some(extra.visible(native.unwrap_or_default()));
        }
        native
    }

    pub fn gh_list_failed(&self, key: &str) -> bool {
        self.flags.bool(ids::GH_CLONE_LIST)
            && !self.gh_repositories.loading.contains_key(key)
            && self
                .gh_repositories
                .results
                .get(key)
                .is_some_and(|result| result.failed)
    }

    pub fn clone_list_loading(&self, key: &str) -> bool {
        self.api_repositories_loading.contains(key)
            || self.gh_repositories.loading.contains_key(key)
    }

    pub fn needs_gh_list(&self, key: &str) -> bool {
        self.flags.bool(ids::GH_CLONE_LIST)
            && !self.gh_repositories.loading.contains_key(key)
            && !self.gh_repositories.results.contains_key(key)
    }
}

impl Dispatcher {
    pub(crate) fn clear_gh_lists(cx: &mut dyn Host) {
        Self::state(cx).update(cx, |s, cx| {
            s.gh_repositories.results.clear();
            s.gh_repositories.loading.clear();
            cx.notify();
        });
    }

    pub(crate) fn load_gh_list(account: Account, cx: &mut dyn Host) {
        let key = account.key();
        let Some(request) = Self::state(cx).update(cx, |s, cx| {
            if !s.flags.bool(ids::GH_CLONE_LIST) || s.gh_repositories.loading.contains_key(&key) {
                return None;
            }
            let lists = &mut s.gh_repositories;
            lists.generation += 1;
            lists.loading.insert(key.clone(), lists.generation);
            cx.notify();
            Some(lists.generation)
        }) else {
            return;
        };
        crate::remote::spawn_bg(
            cx,
            move || {
                let pages = corvene_platform::gh_cli::repository_pages(&account.host())
                    .map_err(|e| e.to_string())?;
                parse_pages(&pages, &account).map_err(|e| e.to_string())
            },
            move |result, cx| {
                Self::state(cx).update(cx, |s, cx| {
                    let lists = &mut s.gh_repositories;
                    if lists.loading.get(&key) != Some(&request) {
                        return;
                    }
                    lists.loading.remove(&key);
                    if s.accounts.iter().any(|account| account.key() == key) {
                        let mut result = match result {
                            Ok(cli) => CliRepositories {
                                cli,
                                ..Default::default()
                            },
                            Err(err) => {
                                tracing::warn!(%err, "could not load GitHub CLI repositories");
                                CliRepositories {
                                    failed: true,
                                    ..Default::default()
                                }
                            }
                        };
                        if let Some(native) = s.api_repositories.get(&key) {
                            result.merge(native);
                        }
                        lists.results.insert(key, result);
                    }
                    cx.notify();
                })
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gh_clone_pages_ignore_bad_rows_other_hosts_and_repeated_urls() {
        let account = Account {
            endpoint: "https://api.github.com".into(),
            login: "me".into(),
            id: 1,
            name: None,
            avatar_url: None,
            emails: vec![],
            scopes: vec![],
            plan: None,
            private_primary_email: false,
            from_gh_cli: false,
        };
        let repo = |url: &str| {
            serde_json::json!({"name":"Project","owner":{"login":"Me"},
            "html_url":"https://github.com/Me/Project", "ssh_url":"git@github.com:Me/Project.git", "clone_url": url})
        };
        let pages = serde_json::json!([
            [null, repo("https://github.com/Me/Project.git")],
            [
                repo("https://github.com/me/PROJECT/"),
                repo("https://other.test/me/project.git")
            ]
        ]);
        let parsed = parse_pages(&serde_json::to_vec(&pages).unwrap(), &account).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].clone_url, "https://github.com/Me/Project.git");
        assert_eq!(parsed[0].endpoint, account.endpoint);

        let mut native = parsed.clone();
        let mut source = CliRepositories {
            cli: parsed,
            ..Default::default()
        };
        assert_eq!(source.visible(&[]).len(), 1);
        native[0].clone_url = "https://github.com/me/PROJECT/".into();
        source.merge(&native);
        assert!(source.combined.is_none());
        assert!(std::ptr::eq(source.visible(&native), native.as_slice()));
        native[0].clone_url = "https://github.com/me/other".into();
        source.merge(&native);
        let combined = source.visible(&native);
        assert_eq!(combined.len(), 2);
        assert_eq!(combined[0].clone_url, native[0].clone_url);
        assert!(std::ptr::eq(combined, source.visible(&native)));
        assert_eq!(native.len(), 1);
        source.merge(&[]);
        assert!(source.combined.is_none());
    }
}
