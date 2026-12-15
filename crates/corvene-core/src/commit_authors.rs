//! Saved profiles are shortcuts. Git's repository config remains the source
//! of truth, including when a profile is subsequently edited or removed.

use corvene_git::config::{
    LocalAuthor, RepositoryAuthors, repository_authors, set_repository_author,
};
use serde::{Deserialize, Serialize};

use crate::avatars::GitIdentities;
use crate::i18n::tr;
use crate::remote::spawn_bg;
use crate::{AppState, Dispatcher, GitAuthor, Host, HostAccount, HostKind};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorProfile {
    pub label: String,
    pub author: GitAuthor,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && crate::git_author_name_is_valid(name)
        && !name.contains(['<', '>', '\n', '\r', '\0'])
}

fn valid_email(email: &str) -> bool {
    email.split_once('@').is_some_and(|(user, domain)| {
        !user.is_empty() && !domain.is_empty() && !domain.contains('@')
    }) && !email.contains(['<', '>', '\0'])
        && !email.contains(char::is_whitespace)
}

impl AuthorProfile {
    pub fn matches(&self, name: &str, email: &str) -> bool {
        self.author.name == name && self.author.email.eq_ignore_ascii_case(email)
    }

    pub fn validate(&self, others: &[Self], editing: Option<usize>) -> Result<(), &'static str> {
        let GitAuthor { name, email } = &self.author;
        if self.label.trim().is_empty() || name.trim().is_empty() || email.trim().is_empty() {
            return Err(tr("Enter a label, name and email."));
        }
        if !valid_name(name) {
            return Err(tr("Enter a valid Git author name."));
        }
        if !valid_email(email) {
            return Err(tr("Enter a valid email address."));
        }
        if others
            .iter()
            .enumerate()
            .any(|(i, other)| Some(i) != editing && other.matches(name, email))
        {
            return Err(tr("This name and email are already saved."));
        }
        Ok(())
    }
}

/// Read through the live account list, without copying sign-ins into saved authors.
pub struct GiteaAuthor<'a> {
    pub account: &'a HostAccount,
    pub name: &'a str,
    pub email: Option<&'a str>,
}

impl<'a> GiteaAuthor<'a> {
    fn from_account(account: &'a HostAccount) -> Option<Self> {
        if account.kind() != HostKind::Gitea || account.needs_reauth {
            return None;
        }
        let name = account
            .name
            .as_deref()
            .into_iter()
            .chain([account.login.as_str()])
            .map(str::trim)
            .find(|name| valid_name(name))?;
        // Gitea::current_user puts the preferred address first.
        let email = account
            .emails
            .iter()
            .map(|e| e.trim())
            .find(|e| valid_email(e));
        Some(Self {
            account,
            name,
            email,
        })
    }

    pub fn label(&self) -> String {
        let site = HostKind::Gitea.site_name(&self.account.endpoint.api_base);
        if self.name == self.account.login {
            site.to_owned()
        } else {
            format!("{site} @{}", self.account.login)
        }
    }

    /// Suppress the reminder for a saved shortcut without assigning its email
    /// to an account that never returned one.
    pub fn needs_email(&self, saved: &[AuthorProfile]) -> bool {
        self.email.is_none()
            && !saved
                .iter()
                .any(|p| p.author.name == self.name && p.label == self.label())
    }

    fn profile(&self) -> Option<AuthorProfile> {
        Some(AuthorProfile {
            author: GitAuthor {
                name: self.name.to_owned(),
                email: self.email?.to_owned(),
            },
            label: self.label(),
        })
    }
}

fn rule_label(host: &str) -> &str {
    match host {
        "github.com" => "GitHub",
        host if host.starts_with("gitea.") => "Gitea",
        "" => tr("Git rule"),
        host => host,
    }
}

impl AppState {
    pub fn gitea_authors(&self) -> impl Iterator<Item = GiteaAuthor<'_>> {
        self.host_accounts().filter_map(GiteaAuthor::from_account)
    }

    pub fn gitea_author(&self, name: &str, email: &str) -> Option<GiteaAuthor<'_>> {
        self.gitea_authors()
            .find(|a| a.name == name && a.email.is_some_and(|e| e.eq_ignore_ascii_case(email)))
    }

    pub fn author_label(&self, name: &str, email: &str) -> Option<String> {
        if let Some(profile) = self
            .settings
            .commit_authors
            .iter()
            .find(|p| p.matches(name, email))
        {
            return Some(profile.label.clone());
        }
        if let Some(author) = self.gitea_author(name, email) {
            return Some(author.label());
        }
        if email
            .to_ascii_lowercase()
            .ends_with("@users.noreply.github.com")
        {
            return Some("GitHub".to_owned());
        }
        self.identities
            .groups
            .iter()
            .flat_map(|g| &g.rules)
            .find(|rule| rule.name == name && rule.email.eq_ignore_ascii_case(email))
            .map(|rule| rule_label(&rule.host).to_owned())
    }
}

impl GitIdentities {
    pub fn global_profile(&self) -> Option<AuthorProfile> {
        let name = self.global.name.as_ref()?;
        let email = self.global.email.as_ref()?;
        let label = if email
            .to_ascii_lowercase()
            .ends_with("@users.noreply.github.com")
        {
            "GitHub"
        } else {
            tr("Global default")
        };
        Some(AuthorProfile {
            label: label.to_owned(),
            author: GitAuthor {
                name: name.clone(),
                email: email.clone(),
            },
        })
    }

    /// Avatar groups are keyed by email. Author selection must retain two
    /// names sharing an email and combine duplicate URL patterns.
    pub fn author_profiles<'a>(
        &self,
        saved: &[AuthorProfile],
        accounts: impl Iterator<Item = GiteaAuthor<'a>>,
    ) -> Vec<AuthorProfile> {
        let mut profiles = saved.to_vec();
        for profile in accounts
            .filter_map(|a| a.profile())
            .chain(self.global_profile())
        {
            if !profiles
                .iter()
                .any(|p| p.matches(&profile.author.name, &profile.author.email))
            {
                profiles.push(profile);
            }
        }
        for rule in self.groups.iter().flat_map(|g| &g.rules) {
            if profiles.iter().any(|p| p.matches(&rule.name, &rule.email)) {
                continue;
            }
            profiles.push(AuthorProfile {
                label: rule_label(&rule.host).to_owned(),
                author: GitAuthor {
                    name: rule.name.clone(),
                    email: rule.email.clone(),
                },
            });
        }
        profiles
    }
}

#[derive(Clone, Debug, Default)]
pub struct AuthorSwitch {
    pub config: Option<RepositoryAuthors>,
    pub saving: bool,
    pub reading: bool,
    // Keep the exact keys, including a missing name or email, for one undo.
    undo: Option<(LocalAuthor, LocalAuthor)>,
}

impl AuthorSwitch {
    pub fn can_undo(&self) -> bool {
        self.undo.is_some()
    }

    fn loaded(&mut self, config: RepositoryAuthors) {
        if self
            .undo
            .as_ref()
            .is_some_and(|(_, applied)| *applied != config.local)
        {
            self.undo = None;
        }
        self.config = Some(config);
    }
}

#[derive(Clone, Debug)]
pub enum AuthorSelection {
    Inherit,
    Profile(GitAuthor),
    Undo,
}

impl Dispatcher {
    /// Only resolve the layers while the menu is being used, never on the
    /// UI thread or on every status refresh.
    pub fn load_commit_authors(id: u64, cx: &mut dyn Host) {
        let Some((git, path)) = Self::repo_context(id, cx) else {
            return;
        };
        if !Self::state(cx).update(cx, |s, cx| {
            let switch = &mut s.repo_state_mut(id).author_switch;
            if switch.reading || switch.saving {
                return false;
            }
            switch.reading = true;
            switch.config = None;
            cx.notify();
            true
        }) {
            return;
        }
        spawn_bg(
            cx,
            move || repository_authors(git, &path),
            move |result, cx| {
                Self::state(cx).update(cx, |s, cx| {
                    let Some(rs) = s.repo_states.get_mut(&id) else {
                        return;
                    };
                    rs.author_switch.reading = false;
                    if let Ok(config) = &result {
                        if let Some(info) = &mut rs.info {
                            info.identity.clone_from(&config.effective);
                        }
                        rs.author_switch.loaded(config.clone());
                    }
                    cx.notify();
                });
                if let Err(err) = result {
                    Self::show_error(tr("Could not read the repository's Git config"), &err, cx);
                }
            },
        );
    }

    pub fn switch_commit_author(id: u64, selection: AuthorSelection, cx: &mut dyn Host) {
        let Some((git, path)) = Self::repo_context(id, cx) else {
            return;
        };
        let target = Self::state(cx).update(cx, |s, cx| {
            if s.selected != Some(id) {
                return None;
            }
            let rs = s.repo_states.get_mut(&id)?;
            let switch = &mut rs.author_switch;
            if rs.committing || switch.saving || switch.reading {
                return None;
            }
            let before = switch.config.as_ref()?.local.clone();
            let undoing = matches!(selection, AuthorSelection::Undo);
            let after = match selection {
                AuthorSelection::Inherit => LocalAuthor::default(),
                AuthorSelection::Profile(author) => LocalAuthor::from(author),
                AuthorSelection::Undo => switch.undo.as_ref()?.0.clone(),
            };
            if before == after {
                return None;
            }
            switch.saving = true;
            cx.notify();
            Some((before, after, undoing))
        });
        let Some((before, after, undoing)) = target else {
            return;
        };
        spawn_bg(
            cx,
            move || {
                let read = || repository_authors(git.clone(), &path).map_err(|err| err.to_string());
                if read()?.local != before {
                    return Err(tr(
                        "The repository author changed. Reopen the menu and try again.",
                    )
                    .to_owned());
                }
                set_repository_author(git.clone(), &path, &before, &after)
                    .map_err(|err| err.to_string())?;
                let config = read()?;
                if config.local != after {
                    return Err(tr("Git could not confirm the repository author.").to_owned());
                }
                // A later include or a worktree-specific config can override
                // a successfully written repository value.
                if !undoing
                    && (after.name.is_some() && after.name != config.effective.name
                        || after.email.is_some() && after.email != config.effective.email)
                {
                    set_repository_author(git, &path, &after, &before)
                        .map_err(|err| err.to_string())?;
                    return Err(tr("Another Git configuration overrides this author. The previous settings were restored.").to_owned());
                }
                Ok((config, (!undoing).then_some((before, after))))
            },
            move |result, cx| {
                let error = Self::state(cx).update(cx, |s, cx| {
                    let rs = s.repo_states.get_mut(&id)?;
                    let switch = &mut rs.author_switch;
                    switch.saving = false;
                    cx.notify();
                    match result {
                        Ok((config, undo)) => {
                            if let Some(info) = &mut rs.info {
                                info.identity.clone_from(&config.effective);
                            }
                            switch.config = Some(config);
                            switch.undo = undo;
                            None
                        }
                        Err(err) => {
                            switch.config = None;
                            switch.undo = None;
                            Some(err)
                        }
                    }
                });
                if let Some(error) = error {
                    Self::show_error(tr("Could not update your Git identity"), error, cx);
                }
                Self::refresh_repository(id, cx);
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(label: &str, name: &str, email: &str) -> AuthorProfile {
        AuthorProfile {
            label: label.into(),
            author: GitAuthor {
                name: name.into(),
                email: email.into(),
            },
        }
    }

    fn gitea_account() -> HostAccount {
        serde_json::from_value(serde_json::json!({
            "endpoint": crate::HostEndpoint::parse(HostKind::Gitea, "https://git.example.test", false).unwrap(),
            "id": "1", "login": "member", "name": "Team Member",
            "emails": ["member@example.test", "other@example.test"]
        })).unwrap()
    }

    #[test]
    fn signed_in_gitea_author_needs_no_git_rule_and_respects_saved_labels() {
        let account = gitea_account();
        let accounts = || GiteaAuthor::from_account(&account).into_iter();
        let mut identities = GitIdentities::default();
        let expected = profile("Gitea @member", "Team Member", "member@example.test");
        assert_eq!(
            identities.author_profiles(&[], accounts()),
            [expected.clone()]
        );
        identities.global.name = Some("Team Member".into());
        identities.global.email = Some("MEMBER@example.test".into());
        assert_eq!(identities.author_profiles(&[], accounts()), [expected]);
        let saved = [
            profile("Work", "Team Member", "MEMBER@example.test"),
            profile("Alias", "Another Name", "member@example.test"),
        ];
        assert_eq!(identities.author_profiles(&saved, accounts()), saved);
        assert_eq!(
            identities.author_profiles(&saved, std::iter::empty()),
            saved
        );
    }

    #[test]
    fn gitea_author_falls_back_to_login_but_never_guesses_an_email() {
        let mut account = gitea_account();
        account.name = Some("  ".into());
        account.emails = vec!["bad address".into(), " user@example.test ".into()];
        let author = GiteaAuthor::from_account(&account).unwrap();
        assert_eq!(
            author.profile(),
            Some(profile("Gitea", "member", "user@example.test"))
        );
        account.name = Some("Invalid\nName".into());
        account.emails.clear();
        let author = GiteaAuthor::from_account(&account).unwrap();
        assert_eq!(author.name, "member");
        assert!(author.email.is_none());
        assert!(author.profile().is_none());
        assert!(author.needs_email(&[]));
        assert!(!author.needs_email(&[profile("Gitea", "member", "manual@example.test")]));
        account.needs_reauth = true;
        assert!(GiteaAuthor::from_account(&account).is_none());
        account.needs_reauth = false;
        account.endpoint = crate::HostEndpoint::public(HostKind::GitLab);
        assert!(GiteaAuthor::from_account(&account).is_none());
    }

    #[test]
    fn saved_authors_round_trip_and_keep_distinct_names_for_one_address() {
        let personal = profile("GitHub", "Public", "me@example.test");
        let work = profile("Gitea", "Team", "me@example.test");
        let saved = vec![personal.clone(), work.clone()];
        let mut identities = GitIdentities::default();
        identities.global.name = Some("Public".into());
        identities.global.email = Some("ME@example.test".into());
        assert_eq!(
            identities.author_profiles(&saved, std::iter::empty()),
            saved
        );
        assert!(personal.validate(&saved, None).is_err());
        assert!(personal.validate(&saved, Some(0)).is_ok());
        assert!(
            profile("Team", "Me", "not an address")
                .validate(&saved, None)
                .is_err()
        );
        assert!(
            profile("Team", ">", "me@example.test")
                .validate(&saved, None)
                .is_err()
        );
        let settings = crate::Settings {
            commit_authors: saved.clone(),
            ..Default::default()
        };
        let loaded =
            crate::persistence::settings_from_value(serde_json::to_value(settings).unwrap());
        assert_eq!(loaded.commit_authors, saved);
        assert!(
            crate::persistence::settings_from_value(serde_json::json!({}))
                .commit_authors
                .is_empty()
        );
    }

    #[test]
    fn external_changes_invalidate_undo() {
        let applied = LocalAuthor {
            name: Some("Work".into()),
            email: None,
        };
        let mut switch = AuthorSwitch {
            undo: Some((LocalAuthor::default(), applied.clone())),
            ..Default::default()
        };
        switch.loaded(RepositoryAuthors {
            local: applied,
            ..Default::default()
        });
        assert!(switch.can_undo());
        switch.loaded(RepositoryAuthors::default());
        assert!(!switch.can_undo());
    }
}
