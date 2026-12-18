//! The repository list and the Favorites sidebar share group memberships.
//! Keep the original string-based membership so older stores remain readable.
use std::collections::{BTreeMap, HashSet};

use crate::dispatcher::persist_repositories;
use crate::flags::ids;
use crate::{AppState, Dispatcher, Host, Repository, Settings};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupEdit {
    Create { repo: Option<u64> },
    Rename(String),
    Delete(String),
}

impl AppState {
    pub fn favorites_sidebar_visible(&self) -> bool {
        self.settings.favorites_sidebar_visible(&self.flags)
    }
}

pub fn managed(state: &AppState) -> bool {
    state.flags.bool(ids::CUSTOM_REPOSITORY_GROUPS)
        && state.flags.bool(ids::MANAGE_REPOSITORY_GROUPS)
}

pub fn group_favorites(state: &AppState) -> bool {
    state.flags.bool(ids::FAVORITES_SIDEBAR) && state.flags.bool(ids::REPOSITORY_GROUP_FAVORITES)
}

fn names(saved: &[String], repositories: &[Repository]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut groups = Vec::new();
    for name in saved {
        if !name.is_empty() && seen.insert(name.to_lowercase()) {
            groups.push(name.clone());
        }
    }
    // Preserve alphabetical order for groups from before the first edit.
    let mut legacy = BTreeMap::new();
    for name in repositories.iter().filter_map(|repo| repo.group.as_ref()) {
        let key = name.to_lowercase();
        if !name.is_empty() && !seen.contains(&key) {
            legacy.entry(key).or_insert_with(|| name.clone());
        }
    }
    groups.extend(legacy.into_values());
    groups
}

pub fn custom_groups(state: &AppState) -> Vec<String> {
    let saved = if managed(state) {
        state.settings.repository_groups.as_slice()
    } else {
        &[]
    };
    names(saved, &state.repositories)
}

fn unique_name(base: &str, groups: &[String]) -> String {
    let used: HashSet<_> = groups.iter().map(|g| g.to_lowercase()).collect();
    let mut name = base.to_string();
    let mut n = 2;
    while used.contains(&name.to_lowercase()) {
        name = format!("{base} {n}");
        n += 1;
    }
    name
}

pub fn valid_edit(edit: &GroupEdit, value: &str, groups: &[String]) -> bool {
    let original = match edit {
        GroupEdit::Delete(name) => return groups.contains(name),
        GroupEdit::Rename(name) if name == value || !groups.contains(name) => return false,
        GroupEdit::Rename(name) => Some(name),
        GroupEdit::Create { .. } => None,
    };
    !value.is_empty()
        && !groups
            .iter()
            .any(|g| Some(g) != original && g.to_lowercase() == value.to_lowercase())
}

fn move_group_key(settings: &mut Settings, old: &str, new: Option<&str>) {
    let old = format!("group:{}", old.to_lowercase());
    let new = new.map(|name| format!("group:{}", name.to_lowercase()));
    if settings.favorite_repository_groups.remove(&old)
        && let Some(key) = &new
    {
        settings.favorite_repository_groups.insert(key.clone());
    }
    if settings.collapsed_repository_groups.contains(&old) {
        settings
            .collapsed_repository_groups
            .retain(|key| key != &old);
        if let Some(key) = new {
            settings.collapsed_repository_groups.push(key);
        }
    }
}

fn change_repositories(cx: &mut dyn Host, mut change: impl FnMut(&mut Repository) -> bool) {
    Dispatcher::state(cx).update(cx, |s, cx| {
        let mut dirty = false;
        for repo in &mut s.repositories {
            dirty |= change(repo);
        }
        if dirty {
            persist_repositories(s);
            cx.notify();
        }
    });
}

impl Dispatcher {
    pub fn set_repository_group(id: u64, group: Option<String>, cx: &mut dyn Host) {
        Self::move_repositories(&[id], group, false, cx);
    }

    pub fn create_group_from_section(ids: &[u64], title: &str, cx: &mut dyn Host) {
        if !ids.is_empty() && managed(Self::state(cx).read(cx)) {
            Self::move_repositories(ids, Some(title.to_owned()), true, cx);
        }
    }

    fn move_repositories(ids: &[u64], group: Option<String>, unique: bool, cx: &mut dyn Host) {
        let group = group.map(|g| g.trim().to_owned()).filter(|g| !g.is_empty());
        let state = Self::state(cx).read(cx);
        if !ids.iter().any(|id| state.repository(*id).is_some()) {
            return;
        }
        let mut groups = custom_groups(state);
        let target = group.map(|name| {
            if unique {
                unique_name(&name, &groups)
            } else {
                groups
                    .iter()
                    .find(|g| g.to_lowercase() == name.to_lowercase())
                    .cloned()
                    .unwrap_or(name)
            }
        });
        if managed(state) {
            if let Some(name) = &target
                && !groups.contains(name)
            {
                groups.push(name.clone());
            }
            if state.settings.repository_groups != groups {
                Self::update_settings(cx, |s| s.repository_groups = groups);
            }
        }
        let ids: HashSet<_> = ids.iter().copied().collect();
        change_repositories(cx, |repo| {
            if !ids.contains(&repo.id) || repo.group == target {
                return false;
            }
            repo.group = target.clone();
            true
        });
    }

    pub fn edit_repository_group(edit: &GroupEdit, value: &str, cx: &mut dyn Host) {
        let state = Self::state(cx).read(cx);
        let mut groups = custom_groups(state);
        let value = value.trim();
        if !managed(state) || !valid_edit(edit, value, &groups) {
            return;
        }
        let old = match edit {
            GroupEdit::Create { repo: Some(id) } => {
                Self::set_repository_group(*id, Some(value.to_owned()), cx);
                return;
            }
            GroupEdit::Create { repo: None } => {
                groups.push(value.to_owned());
                None
            }
            GroupEdit::Rename(old) => {
                for g in &mut groups {
                    if g == old {
                        *g = value.to_owned();
                    }
                }
                Some(old)
            }
            GroupEdit::Delete(old) => {
                groups.retain(|g| g != old);
                Some(old)
            }
        };
        let new = (!matches!(edit, GroupEdit::Delete(_))).then_some(value);
        if let Some(old) = old {
            let key = old.to_lowercase();
            change_repositories(cx, |repo| {
                if !repo.group.as_ref().is_some_and(|g| g.to_lowercase() == key) {
                    return false;
                }
                repo.group = new.map(str::to_owned);
                true
            });
        }
        Self::update_settings(cx, |s| {
            s.repository_groups = groups;
            if let Some(old) = old {
                move_group_key(s, old, new);
            }
        });
    }

    pub fn set_repositories_favorite(ids: &[u64], favorite: bool, cx: &mut dyn Host) {
        let ids: HashSet<_> = ids.iter().copied().collect();
        change_repositories(cx, |repo| {
            if !ids.contains(&repo.id) || repo.favorite == favorite {
                return false;
            }
            repo.favorite = favorite;
            true
        });
        if favorite && !ids.is_empty() && !Self::state(cx).read(cx).favorites_sidebar_visible() {
            Self::update_settings(cx, |s| s.favorites_sidebar = Some(true));
        }
    }

    pub fn set_group_favorite(key: String, favorite: bool, cx: &mut dyn Host) {
        Self::update_settings(cx, |s| {
            if favorite {
                s.favorite_repository_groups.insert(key);
                s.favorites_sidebar = Some(true);
            } else {
                s.favorite_repository_groups.remove(&key);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_groups_merge_with_empty_ones_in_creation_order() {
        let mut repos = vec![
            Repository::new(1, "a"),
            Repository::new(2, "b"),
            Repository::new(3, "c"),
        ];
        for (repo, group) in repos.iter_mut().zip(["Alpha", "beta", "ZED"]) {
            repo.group = Some(group.to_owned());
        }
        let groups = names(&["Zed".into(), "Empty".into()], &repos);
        assert_eq!(groups, ["Zed", "Empty", "Alpha", "beta"]);
        assert_eq!(unique_name("zed", &groups), "zed 2");
        assert!(!valid_edit(
            &GroupEdit::Create { repo: None },
            "ALPHA",
            &groups
        ));
        assert!(valid_edit(&GroupEdit::Rename("Zed".into()), "ZED", &groups));
    }

    #[test]
    fn rename_then_delete_updates_only_the_matching_section() {
        let mut s = Settings::default();
        s.favorite_repository_groups
            .extend(["group:old".into(), ":recent".into()]);
        s.collapsed_repository_groups.push("group:old".into());
        move_group_key(&mut s, "Old", Some("New"));
        assert!(s.favorite_repository_groups.contains("group:new"));
        assert_eq!(s.collapsed_repository_groups, ["group:new"]);
        move_group_key(&mut s, "New", None);
        assert!(s.collapsed_repository_groups.is_empty());
        assert_eq!(
            s.favorite_repository_groups.into_iter().collect::<Vec<_>>(),
            [":recent"]
        );
    }
}
