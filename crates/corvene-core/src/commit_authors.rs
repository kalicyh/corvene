//! Saved profiles are shortcuts. Git's repository config remains the source
//! of truth, including when a profile is subsequently edited or removed.

use corvene_git::config::{
    LocalAuthor, RepositoryAuthors, repository_authors, set_repository_author,
};
use serde::{Deserialize, Serialize};

use crate::avatars::GitIdentities;
use crate::i18n::tr;
use crate::remote::spawn_bg;
use crate::{Dispatcher, GitAuthor, Host};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorProfile {
    pub label: String,
    pub author: GitAuthor,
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
        if !crate::git_author_name_is_valid(name) || name.contains(['<', '>', '\n', '\r']) {
            return Err(tr("Enter a valid Git author name."));
        }
        if !email.split_once('@').is_some_and(|(user, domain)| {
            !user.is_empty() && !domain.is_empty() && !domain.contains('@')
        }) || email.contains(['<', '>'])
            || email.contains(char::is_whitespace)
        {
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

fn rule_label(host: &str) -> &str {
    match host {
        "github.com" => "GitHub",
        host if host.starts_with("gitea.") => "Gitea",
        "" => tr("Git rule"),
        host => host,
    }
}

impl GitIdentities {
    pub fn author_label<'a>(
        &'a self,
        saved: &'a [AuthorProfile],
        name: &str,
        email: &str,
    ) -> Option<&'a str> {
        if let Some(profile) = saved.iter().find(|p| p.matches(name, email)) {
            return Some(&profile.label);
        }
        if email
            .to_ascii_lowercase()
            .ends_with("@users.noreply.github.com")
        {
            return Some("GitHub");
        }
        self.groups
            .iter()
            .flat_map(|g| &g.rules)
            .find(|rule| rule.name == name && rule.email.eq_ignore_ascii_case(email))
            .map(|rule| rule_label(&rule.host))
    }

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
    pub fn author_profiles(&self, saved: &[AuthorProfile]) -> Vec<AuthorProfile> {
        let mut profiles = saved.to_vec();
        if let Some(global) = self.global_profile()
            && !profiles
                .iter()
                .any(|p| p.matches(&global.author.name, &global.author.email))
        {
            profiles.push(global);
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

    #[test]
    fn saved_authors_round_trip_and_keep_distinct_names_for_one_address() {
        let personal = profile("GitHub", "Public", "me@example.test");
        let work = profile("Gitea", "Team", "me@example.test");
        let saved = vec![personal.clone(), work.clone()];
        let mut identities = GitIdentities::default();
        identities.global.name = Some("Public".into());
        identities.global.email = Some("ME@example.test".into());
        assert_eq!(identities.author_profiles(&saved), saved);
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
