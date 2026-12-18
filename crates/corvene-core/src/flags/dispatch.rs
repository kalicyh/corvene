//! `Dispatcher` half of the flags: the single write path, the dialog's
//! actions, and the live side effects core owns (the watcher, the crash
//! reports hook). `main.rs` owns the rest (menus, theme) through its
//! observer.

use crate::host::Host;
use serde::{Deserialize, Serialize};
use tracing::{error, info, warn};

use super::{Availability, FlagId, FlagOverrides, Flags, Preset, Value, def, ids};
use crate::dispatcher::Dispatcher;
use crate::persistence::StoreExt;
use crate::state::Popup;

/// What `import_flags_json` dropped.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportReport {
    /// Slugs this build does not know (kept out of the store).
    pub unknown: Vec<String>,
}

impl Dispatcher {
    /// Commit the whole edit, including the preset library, before publishing
    /// a new snapshot. A failed save leaves the previous selection intact.
    fn try_update_flags(
        cx: &mut dyn Host,
        edit: impl FnOnce(&mut FlagOverrides) -> Result<(), String>,
    ) -> Result<(), String> {
        let previous = Self::state(cx).update(cx, |s, cx| {
            let mut next = s.flag_overrides.clone();
            edit(&mut next)?;
            s.store.save_flags(&next).map_err(|e| e.to_string())?;
            let previous = std::mem::replace(&mut s.flags, Flags::resolve(&next, &s.flags_env));
            s.flag_overrides = next;
            cx.notify();
            Ok::<_, String>(previous)
        })?;
        Self::after_flags_changed(&previous, cx);
        Ok(())
    }

    pub fn update_flags(cx: &mut dyn Host, edit: impl FnOnce(&mut FlagOverrides)) {
        if let Err(err) = Self::try_update_flags(cx, |o| {
            edit(o);
            Ok(())
        }) {
            error!(?err, "could not save flags");
            Self::show_error(crate::i18n::tr("Could not save settings"), err, cx);
        }
    }

    /// Saving the current values makes them the new reset target. Importing
    /// adds a choice, leaving the active settings untouched until selected.
    pub fn save_flag_preset(
        name: &str,
        imported: Option<super::SavedPreset>,
        cx: &mut dyn Host,
    ) -> Result<(), String> {
        let locked = Self::state(cx).read(cx).flags.preset_from_env();
        Self::try_update_flags(cx, |o| {
            // A temporary base preset must not select a new default on restart.
            let snapshot = imported.or_else(|| locked.then(|| o.snapshot()));
            o.save_named(name, snapshot)
        })
    }

    pub fn apply_saved_preset(name: &str, cx: &mut dyn Host) -> Result<(), String> {
        if Self::state(cx).read(cx).flags.preset_from_env() {
            return Err(crate::i18n::tr("The preset is locked for this session.").to_owned());
        }
        Self::try_update_flags(cx, |o| o.select_named(name))
    }

    pub fn update_active_preset(cx: &mut dyn Host) -> Result<(), String> {
        let name = Self::state(cx)
            .read(cx)
            .flags
            .saved_preset_name()
            .map(str::to_owned)
            .ok_or_else(|| crate::i18n::tr("Preset not found.").to_owned())?;
        Self::try_update_flags(cx, |o| {
            o.saved_presets.insert(name, o.snapshot());
            Ok(())
        })
    }

    pub fn delete_flag_preset(name: &str, cx: &mut dyn Host) -> Result<(), String> {
        Self::try_update_flags(cx, |o| {
            o.remove_named(name);
            Ok(())
        })
    }

    pub fn set_flag(id: FlagId, value: Value, cx: &mut dyn Host) -> Result<(), String> {
        Self::set_flags([(id, value)], cx)
    }

    /// Validate the whole Settings draft before applying it. This also runs
    /// side effects once when a feature and its dependent options change.
    pub fn set_flags(
        edits: impl IntoIterator<Item = (FlagId, Value)>,
        cx: &mut dyn Host,
    ) -> Result<(), String> {
        let (preset, edits) = {
            let state = Self::state(cx);
            let flags = &state.read(cx).flags;
            let edits = checked_edits(flags, edits)?;
            (flags.preset(), edits)
        };
        if !edits.is_empty() {
            Self::try_update_flags(cx, |o| {
                apply_edits(o, preset, edits);
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Back to the preset's value.
    pub fn reset_flag(id: FlagId, cx: &mut dyn Host) {
        let slug = def(id).slug;
        Self::reset_flags_matching(cx, |key| key == slug);
    }

    fn reset_flags_matching(cx: &mut dyn Host, matches: impl Fn(&str) -> bool) {
        let named = Self::state(cx)
            .read(cx)
            .flags
            .saved_preset_name()
            .map(str::to_owned);
        Self::update_flags(cx, |o| o.reset_matching(named.as_deref(), matches));
    }

    /// Switch the base layer; the overrides go with it (picking "GitHub
    /// Desktop" has to give GitHub Desktop).
    pub fn apply_preset(preset: Preset, cx: &mut dyn Host) {
        info!(preset = preset.slug(), "flags preset applied");
        Self::update_flags(cx, |o| {
            o.active_preset = None;
            o.preset = preset;
            o.overrides.clear();
        });
    }

    /// Back to the preset's values for every flag of `category` (the Flags
    /// dialog's group header).
    pub fn reset_category_flags(category: super::Category, cx: &mut dyn Host) {
        Self::reset_flags_matching(cx, |slug| {
            super::by_slug(slug).is_some_and(|d| d.category() == category)
        });
    }

    /// Drop every override, keep the preset.
    pub fn reset_all_flags(cx: &mut dyn Host) {
        Self::reset_flags_matching(cx, |_| true);
    }

    /// The stored layer as pretty JSON (the dialog's "Copy as JSON").
    pub fn export_flags_json(cx: &dyn Host) -> String {
        Self::state(cx)
            .read(cx)
            .flag_overrides
            .current_file()
            .json()
    }

    /// The stored layer as a `CORVENE_FLAGS` spec.
    pub fn export_env_string(cx: &dyn Host) -> String {
        super::env::render(&Self::state(cx).read(cx).flag_overrides)
    }

    /// Replace the stored layer with `text` (the dialog's "Paste JSON"):
    /// unknown slugs are dropped and reported, an invalid value aborts.
    pub fn import_flags_json(text: &str, cx: &mut dyn Host) -> Result<ImportReport, String> {
        let (file, report) = super::PresetFile::parse(text)?;
        Self::try_update_flags(cx, |o| {
            o.use_snapshot(None, file.values);
            Ok(())
        })?;
        Ok(report)
    }

    /// Corvene › Flags… (also `CORVENE_POPUP=flags[:query]` and
    /// `x-corvene://flags?q=`).
    pub fn open_flags(query: Option<String>, cx: &mut dyn Host) {
        Self::show_popup(Popup::Flags { query }, cx);
    }

    /// The Flags dialog's Relaunch button: start Corvene again once this
    /// process has exited (the updater's path: `open -n` the bundle on
    /// macOS, the AppImage or executable on Linux), then quit.
    pub fn relaunch(cx: &mut dyn Host) {
        // Android: the activity starts itself again and ends the process
        #[cfg(target_os = "android")]
        {
            let _ = cx;
            info!("relaunching for flags");
            corvene_platform::android::relaunch();
        }
        #[cfg(not(target_os = "android"))]
        Self::relaunch_from_bundle(cx);
    }

    #[cfg(not(target_os = "android"))]
    fn relaunch_from_bundle(cx: &mut dyn Host) {
        let Some(bundle) = corvene_platform::app_location::relaunch_target() else {
            Self::show_error(
                "Could not relaunch Corvene",
                "Corvene is not running from an app bundle; quit and start it again.",
                cx,
            );
            return;
        };
        match corvene_platform::app_location::relaunch_after_exit(&bundle, std::process::id()) {
            Ok(()) => {
                info!(bundle = %bundle.display(), "relaunching for flags");
                cx.quit();
            }
            Err(err) => Self::show_error("Could not relaunch Corvene", err, cx),
        }
    }

    /// Sign in the way `307-sign-in-flow` says (the dialog's primary button,
    /// Welcome, re-authorization prompts).
    pub fn begin_sign_in(endpoint: corvene_github::Endpoint, cx: &mut dyn Host) {
        if Self::browser_sign_in_first(&endpoint, cx) {
            Self::sign_in_web_flow(endpoint, cx)
        } else {
            Self::sign_in_device_flow(endpoint, cx)
        }
    }

    /// Whether `307-sign-in-flow` starts `endpoint`'s sign-in in the browser.
    /// "auto" does on GitHub.com when the build has a client secret (GitHub
    /// refuses the web flow's token exchange without one); GitHub Enterprise
    /// keeps the device flow, as its secret lives in the keychain.
    pub fn browser_sign_in_first(endpoint: &corvene_github::Endpoint, cx: &dyn Host) -> bool {
        match Self::state(cx).read(cx).flags.text(ids::SIGN_IN_FLOW) {
            // Android: a build without the client secret cannot finish the
            // browser flow on GitHub.com, and a phone has no terminal to
            // find out why; the one-time code works. The browser flow stays
            // one link away in the dialog.
            "browser"
                if cfg!(target_os = "android")
                    && endpoint.is_dotcom()
                    && corvene_github::CLIENT_SECRET.is_none() =>
            {
                false
            }
            "browser" => true,
            "auto" => endpoint.is_dotcom() && corvene_github::CLIENT_SECRET.is_some(),
            _ => false,
        }
    }

    /// Live side effects core owns.
    fn after_flags_changed(previous: &Flags, cx: &mut dyn Host) {
        let now = Self::state(cx).read(cx).flags.clone();
        if now == *previous {
            return;
        }
        if now.bool(ids::FS_WATCHER) != previous.bool(ids::FS_WATCHER)
            || now.number(ids::FS_WATCHER_DEBOUNCE_MS)
                != previous.number(ids::FS_WATCHER_DEBOUNCE_MS)
        {
            Self::restart_watcher(cx);
        }
        Self::sync_crash_reports_setting(cx);
        if now.bool(ids::CLI_LIST_REPOSITORIES) != previous.bool(ids::CLI_LIST_REPOSITORIES) {
            Self::sync_repository_list_file(cx);
        }
        if now.bool(ids::LAUNCHER_RECENT_REPOSITORIES)
            != previous.bool(ids::LAUNCHER_RECENT_REPOSITORIES)
        {
            Self::sync_launcher_actions(cx);
        }
        corvene_git::set_explain_missing_workdir(now.bool(ids::GIT_SPAWN_ERROR_DETAILS));
        corvene_git::set_status_timeout(
            u32::try_from(now.number(ids::GIT_STATUS_TIMEOUT)).unwrap_or(0),
        );
        if now.bool(ids::PROXY_CREDENTIALS) != previous.bool(ids::PROXY_CREDENTIALS) {
            Self::sync_proxy_credentials(cx);
        }
        if now.bool(ids::FRONT_DOOR_CREDENTIALS) != previous.bool(ids::FRONT_DOOR_CREDENTIALS) {
            Self::sync_front_door_credentials(cx);
        }
        if now.bool(ids::GIT_IDENTITY_AVATARS) != previous.bool(ids::GIT_IDENTITY_AVATARS)
            || now.bool(ids::GIT_IDENTITY_RULES) != previous.bool(ids::GIT_IDENTITY_RULES)
            || now.bool(ids::COMMIT_AUTHOR_SWITCHER) != previous.bool(ids::COMMIT_AUTHOR_SWITCHER)
        {
            Self::sync_identity_avatars(cx);
            Self::load_identity_rules(cx);
        }
        if now.bool(ids::GH_CLONE_LIST) != previous.bool(ids::GH_CLONE_LIST)
            || now.bool(ids::GH_CLI_ACCOUNT) != previous.bool(ids::GH_CLI_ACCOUNT)
        {
            Self::clear_gh_lists(cx);
        }
        if now.bool(ids::GH_CLI_ACCOUNT) != previous.bool(ids::GH_CLI_ACCOUNT) {
            Self::sync_gh_cli_account(cx);
        }
        if now.bool(ids::HOOK_DIAGNOSTICS_WITHOUT_SHELL_ENV)
            != previous.bool(ids::HOOK_DIAGNOSTICS_WITHOUT_SHELL_ENV)
        {
            Self::sync_hooks_interception(cx);
        }
        // flags that change how diffs are read: the cached ones are stale
        let reads_diffs = |flags: &Flags| {
            [
                ids::NON_UTF8_DIFFS,
                ids::LFS_IMAGE_PREVIEWS,
                ids::LFS_TEXT_DIFF,
                ids::UTF16_DIFFS,
                ids::TABLE_FILE_DIFF,
                ids::PDF_DIFF,
                ids::MORE_IMAGE_FORMATS,
                ids::ARCHIVE_DIFF,
                ids::FONT_DIFF,
                ids::FONT_SOURCE_PREVIEW,
                ids::ANDROID_DRAWABLE_DIFF,
                ids::DOCUMENT_DIFF,
                ids::NOTEBOOK_DIFF,
                ids::LATEX_DIFF,
                ids::MARKDOWN_PREVIEW_DIFF,
                ids::VIDEO_DIFF,
                ids::AUDIO_DIFF,
                ids::MEDIA_FFMPEG,
                ids::LOCKFILE_DIFF,
                ids::PRETTY_DIFF,
                ids::TENSOR_DIFF,
                ids::SIGNING_MATERIAL_DIFF,
            ]
            .into_iter()
            .chain(crate::converted::FLAGS)
            .map(|id| flags.bool(id))
            .collect::<Vec<_>>()
        };
        if reads_diffs(&now) != reads_diffs(previous) {
            corvene_git::text_encoding::set_decode_legacy_text(now.bool(ids::NON_UTF8_DIFFS));
            corvene_git::utf16::set_decode_utf16(now.bool(ids::UTF16_DIFFS));
            corvene_git::table_file::set_read_table_files(now.bool(ids::TABLE_FILE_DIFF));
            corvene_git::set_pdf_diffs(now.bool(ids::PDF_DIFF));
            crate::image_decode::set_more_image_formats(now.bool(ids::MORE_IMAGE_FORMATS));
            corvene_git::archive::set_read_archives(now.bool(ids::ARCHIVE_DIFF));
            corvene_git::font_file::set_read_font_files(now.bool(ids::FONT_DIFF));
            corvene_git::document_file::set_read_document_files(now.bool(ids::DOCUMENT_DIFF));
            corvene_git::notebook_file::set_read_notebooks(now.bool(ids::NOTEBOOK_DIFF));
            corvene_git::latex_file::set_read_latex_files(now.bool(ids::LATEX_DIFF));
            corvene_git::markdown_file::set_read_markdown_files(
                now.bool(ids::MARKDOWN_PREVIEW_DIFF),
            );
            crate::media::set_media_diffs(&now);
            corvene_git::inspect::set_inspected_diffs(
                now.bool(ids::LOCKFILE_DIFF),
                now.bool(ids::PRETTY_DIFF),
                now.bool(ids::TENSOR_DIFF),
                now.bool(ids::SIGNING_MATERIAL_DIFF),
            );
            crate::converted::sync_flags(&now);
            crate::diff_cache::clear_diffs();
            for id in Self::state(cx).read(cx).visible_repositories() {
                Self::load_diff(id, cx);
                Self::load_commit_diff(id, cx);
            }
        }
        if now.bool(ids::EXTRA_EDITORS) != previous.bool(ids::EXTRA_EDITORS)
            || now.bool(ids::JETBRAINS_64BIT_HIVE) != previous.bool(ids::JETBRAINS_64BIT_HIVE)
            || now.bool(ids::INTEGRATION_APP_ICONS) != previous.bool(ids::INTEGRATION_APP_ICONS)
        {
            Self::detect_integrations(cx);
        }
        if now.bool(ids::TREE_SITTER_HIGHLIGHTING) && !previous.bool(ids::TREE_SITTER_HIGHLIGHTING)
        {
            Self::load_tree_sitter_packs(cx);
        }
        if now.bool(ids::FILE_ICONS) != previous.bool(ids::FILE_ICONS) {
            Self::load_file_icon_theme(true, cx);
        }
        if now.bool(ids::LANGUAGE_EXTENSIONS) != previous.bool(ids::LANGUAGE_EXTENSIONS) {
            if now.bool(ids::LANGUAGE_EXTENSIONS) {
                Self::load_language_extensions(cx);
            } else {
                Self::unload_language_extensions(cx);
            }
        }
        for id in now.restart_pending(&Self::state(cx).read(cx).flags_at_launch) {
            warn!(flag = %id, "flag takes effect at the next launch");
        }
    }

    /// Drop the watchers and start them again for the visible repositories
    /// (or not, when `202-fs-watcher` is off).
    pub fn restart_watcher(cx: &mut dyn Host) {
        let visible = Self::state(cx).update(cx, |s, _| {
            s.watchers.clear();
            s.visible_repositories()
        });
        for id in visible {
            Self::start_watching(id, cx);
        }
    }
}

fn checked_edits(
    flags: &Flags,
    edits: impl IntoIterator<Item = (FlagId, Value)>,
) -> Result<Vec<(FlagId, Value)>, String> {
    let mut changes = Vec::new();
    for (id, value) in edits {
        let def = def(id);
        def.kind.validate(&value)?;
        if let Availability::BuiltIn(reason) = def.availability() {
            return Err(reason.to_string());
        }
        if flags.is_env_locked(id) {
            return Err(crate::tr_format!(
                "{} is set by CORVENE_FLAGS for this session",
                "本次会话中的 {} 由 CORVENE_FLAGS 指定",
                def.ident()
            ));
        }
        if flags.value(id) != &value {
            changes.push((id, value));
        }
    }
    Ok(changes)
}

fn apply_edits(o: &mut FlagOverrides, preset: Preset, edits: Vec<(FlagId, Value)>) {
    // An environment preset may differ from the one saved on disk.
    for (id, value) in edits {
        let def = def(id);
        info!(flag = %def.ident(), value = %value.render(), "flag set");
        if def.value_for(preset) == &value {
            o.overrides.remove(def.slug);
        } else {
            o.overrides.insert(def.slug.to_string(), value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flags::EnvFlags;

    #[test]
    fn optional_features_round_trip_independently_of_each_preset() {
        let enabled = [
            ids::FAVORITES_SIDEBAR,
            ids::REPOSITORY_GROUP_FAVORITES,
            ids::MANAGE_REPOSITORY_GROUPS,
            ids::GH_REPOSITORY_AUTH,
            ids::GIT_IDENTITY_RULES,
            ids::GIT_IDENTITY_AVATARS,
            ids::COMMIT_AUTHOR_SWITCHER,
            ids::SUGGEST_VERSION_TAG,
        ];
        for preset in Preset::ALL {
            let mut stored = FlagOverrides {
                preset,
                ..Default::default()
            };
            let env = EnvFlags::default();
            let flags = Flags::resolve(&stored, &env);
            let corvene = matches!(preset, Preset::Corvene | Preset::Max);
            assert_eq!(
                flags.text(ids::APP_LANGUAGE),
                if corvene { "system" } else { "en" }
            );
            for id in enabled {
                assert_eq!(flags.bool(id), corvene, "{}", def(id).ident());
            }
            for id in [ids::GH_CLONE_LIST, ids::CLEAR_LOST_GITHUB_ASSOCIATION] {
                assert_eq!(flags.bool(id), preset == Preset::Max);
            }
            assert!(!flags.bool(ids::ACCESSIBLE_LIST_TOOLTIPS));
            let edits = enabled
                .into_iter()
                .chain([ids::GH_CLONE_LIST, ids::ACCESSIBLE_LIST_TOOLTIPS])
                .map(|id| (id, Value::Bool(!flags.bool(id))))
                .chain([(ids::APP_LANGUAGE, Value::text("zh-CN"))]);
            let changes = checked_edits(&flags, edits).unwrap();
            apply_edits(&mut stored, preset, changes.clone());
            let saved = serde_json::to_string(&stored).unwrap();
            let loaded = Flags::resolve(&serde_json::from_str(&saved).unwrap(), &env);
            for (id, value) in changes {
                assert_eq!(loaded.value(id), &value, "{}", def(id).ident());
            }
            assert_eq!(
                flags.bool(ids::GH_CLI_ACCOUNT),
                loaded.bool(ids::GH_CLI_ACCOUNT)
            );
            assert_eq!(
                flags.bool(ids::PINNED_REPOSITORIES),
                loaded.bool(ids::PINNED_REPOSITORIES)
            );
            assert!(loaded.restart_pending(&flags).is_empty());
        }
    }

    #[test]
    fn settings_edits_follow_the_effective_preset_and_keep_locked_flags() {
        let mut stored = FlagOverrides::default();
        let mut env = EnvFlags {
            preset: Some(Preset::GitHubDesktop),
            ..Default::default()
        };
        env.values.insert(ids::GH_CLONE_LIST, Value::Bool(false));
        let initial = Flags::resolve(&stored, &env);
        let edits = [
            (ids::FAVORITES_SIDEBAR, Value::Bool(true)),
            (ids::APP_LANGUAGE, Value::text("zh-CN")),
        ];
        let mixed = edits
            .clone()
            .into_iter()
            .chain([(ids::GH_CLONE_LIST, Value::Bool(true))]);
        assert!(checked_edits(&initial, mixed).is_err());
        assert!(checked_edits(&initial, [(ids::APP_LANGUAGE, Value::text("unknown"))]).is_err());
        let checked = checked_edits(&initial, edits).unwrap();
        apply_edits(&mut stored, initial.preset(), checked);
        let changed = Flags::resolve(&stored, &env);
        assert!(changed.bool(ids::FAVORITES_SIDEBAR));
        assert_eq!(changed.text(ids::APP_LANGUAGE), "zh-CN");
        assert!(!changed.bool(ids::GH_CLONE_LIST));
        apply_edits(
            &mut stored,
            changed.preset(),
            vec![(ids::FAVORITES_SIDEBAR, Value::Bool(false))],
        );
        assert!(!Flags::resolve(&stored, &env).is_overridden(ids::FAVORITES_SIDEBAR));
    }
}
