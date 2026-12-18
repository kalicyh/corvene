//! Named flag snapshots share the built-in preset and override format.
//! A portable file contains one snapshot, never the user's preset library.
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{FlagDef, FlagOverrides, ImportReport, Preset, Value, by_slug};
use crate::i18n::tr;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedPreset {
    pub preset: Preset,
    pub overrides: BTreeMap<String, Value>,
}

impl SavedPreset {
    pub fn value_for<'a>(&'a self, def: &'a FlagDef) -> &'a Value {
        self.overrides
            .get(def.slug)
            .filter(|value| def.kind.validate(value).is_ok())
            .unwrap_or_else(|| def.value_for(self.preset))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(flatten)]
    pub values: SavedPreset,
}

fn usable_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}

impl PresetFile {
    pub fn parse(text: &str) -> Result<(Self, ImportReport), String> {
        // Legacy clipboard exports can omit either field. Don't silently
        // reset all flags if someone pastes an unrelated JSON document.
        let invalid = |err: serde_json::Error| {
            crate::tr_format!("Not a flags JSON: {err}", "无法读取功能开关 JSON。{err}")
        };
        let json: serde_json::Value = serde_json::from_str(text.trim()).map_err(|err| {
            if crate::i18n::chinese() && (err.is_syntax() || err.is_eof()) {
                format!(
                    "JSON 格式有误，请检查第 {} 行第 {} 列。",
                    err.line(),
                    err.column()
                )
            } else {
                invalid(err)
            }
        })?;
        if json.get("preset").is_none() && json.get("overrides").is_none() {
            return Err(tr("Expected a flags preset or overrides.").into());
        }
        let mut file: Self = serde_json::from_value(json).map_err(invalid)?;
        let mut report = ImportReport::default();
        for (slug, value) in &file.values.overrides {
            if let Some(def) = by_slug(slug) {
                def.kind
                    .validate(value)
                    .map_err(|err| format!("{}: {err}", def.ident()))?;
            } else {
                report.unknown.push(slug.clone());
            }
        }
        for slug in &report.unknown {
            file.values.overrides.remove(slug);
        }
        Ok((file, report))
    }

    pub fn json(&self) -> String {
        serde_json::to_string_pretty(self).expect("flag values are JSON primitives")
    }

    pub fn read(path: &Path) -> Result<(Self, ImportReport), String> {
        const MAX_BYTES: u64 = 4 * 1024 * 1024;
        let mut input = String::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(MAX_BYTES + 1).read_to_string(&mut input))
            .map_err(|e| e.to_string())?;
        if input.len() as u64 > MAX_BYTES {
            return Err(tr("Choose a preset file smaller than 4 MB.").into());
        }
        let (mut file, report) = Self::parse(&input)?;
        if !file.name.as_deref().is_some_and(usable_name) {
            file.name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| usable_name(s))
                .map(str::to_owned);
        }
        Ok((file, report))
    }

    pub fn suggested_filename(&self) -> String {
        let label = self
            .name
            .as_deref()
            .unwrap_or_else(|| self.values.preset.slug());
        let clean: String = label
            .chars()
            .take(48)
            .map(|c| {
                if c.is_alphanumeric() || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        format!("corvene-{clean}.json")
    }

    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        // Keep an existing export intact when a write fails.
        let mut tmp =
            tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
        writeln!(tmp, "{}", self.json())?;
        tmp.persist(path).map_err(|e| e.error)?;
        Ok(())
    }
}

impl FlagOverrides {
    pub fn snapshot(&self) -> SavedPreset {
        SavedPreset {
            preset: self.preset,
            overrides: self.overrides.clone(),
        }
    }

    pub fn current_file(&self) -> PresetFile {
        PresetFile {
            name: self.active_preset.clone(),
            values: self.snapshot(),
        }
    }

    /// Exporting a library entry ignores any unsaved changes to the current flags.
    pub fn saved_file(&self, name: &str) -> Option<PresetFile> {
        Some(PresetFile {
            name: Some(name.to_owned()),
            values: self.saved_presets.get(name)?.clone(),
        })
    }

    pub fn validate_preset_name(&self, name: &str) -> Result<(), &'static str> {
        let name = name.trim();
        if !usable_name(name) {
            return Err(tr("Enter a preset name of 1 to 64 characters."));
        }
        let folded = name.to_lowercase();
        if Preset::parse(name).is_some()
            || Preset::ALL
                .iter()
                .any(|p| p.title().eq_ignore_ascii_case(name))
            || self
                .saved_presets
                .keys()
                .any(|s| s.to_lowercase() == folded)
        {
            return Err(tr("A preset with this name already exists."));
        }
        Ok(())
    }

    pub(super) fn save_named(
        &mut self,
        name: &str,
        imported: Option<SavedPreset>,
    ) -> Result<(), String> {
        self.validate_preset_name(name)?;
        let name = name.trim().to_owned();
        let saved = match imported {
            Some(values) => values,
            None => {
                self.active_preset = Some(name.clone());
                self.snapshot()
            }
        };
        self.saved_presets.insert(name, saved);
        Ok(())
    }

    pub(super) fn use_snapshot(&mut self, name: Option<String>, saved: SavedPreset) {
        self.preset = saved.preset;
        self.overrides = saved.overrides;
        self.active_preset = name;
    }

    pub(super) fn select_named(&mut self, name: &str) -> Result<(), String> {
        let saved = self
            .saved_presets
            .get(name)
            .cloned()
            .ok_or_else(|| tr("Preset not found.").to_owned())?;
        self.use_snapshot(Some(name.to_owned()), saved);
        Ok(())
    }

    pub(super) fn remove_named(&mut self, name: &str) {
        self.saved_presets.remove(name);
        if self.active_preset.as_deref() == Some(name) {
            self.active_preset = None;
        }
    }

    pub(super) fn reset_matching(&mut self, named: Option<&str>, matches: impl Fn(&str) -> bool) {
        self.overrides.retain(|slug, _| !matches(slug));
        if let Some(saved) = named.and_then(|name| self.saved_presets.get(name)) {
            for (slug, value) in &saved.overrides {
                if matches(slug) {
                    self.overrides.insert(slug.clone(), value.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flags::{EnvFlags, Flags, ids};

    #[test]
    fn a_saved_preset_is_a_stable_reset_target_even_after_restart() {
        let mut stored = FlagOverrides {
            preset: Preset::Corvene,
            ..Default::default()
        };
        stored
            .overrides
            .insert("app-language".into(), Value::text("zh-CN"));
        stored
            .overrides
            .insert("gh-clone-list".into(), Value::Bool(true));
        stored.save_named(" Work ", None).unwrap();
        let mut stored: FlagOverrides =
            serde_json::from_str(&serde_json::to_string(&stored).unwrap()).unwrap();
        let env = EnvFlags::default();
        let flags = Flags::resolve(&stored, &env);
        assert_eq!(flags.preset_title(), "Work");
        assert_eq!(flags.modified_count(), 0);
        for name in [
            " work",
            "WORK",
            "",
            "GitHub Desktop",
            "max",
            "a\nb",
            &"你".repeat(65),
        ] {
            assert!(stored.save_named(name, None).is_err(), "{name}");
        }
        stored.overrides.remove("gh-clone-list");
        stored
            .overrides
            .insert("favorites-sidebar".into(), Value::Bool(false));
        let changed = Flags::resolve(&stored, &env);
        assert_eq!(changed.modified_count(), 2);
        assert!(!changed.bool(ids::GH_CLONE_LIST));
        assert_eq!(
            changed.preset_value(super::super::def(ids::GH_CLONE_LIST)),
            &Value::Bool(true)
        );
        stored.reset_matching(Some("Work"), |slug| slug == "gh-clone-list");
        assert_eq!(Flags::resolve(&stored, &env).modified_count(), 1);
        stored.reset_matching(Some("Work"), |_| true);
        assert_eq!(Flags::resolve(&stored, &env), flags);
        stored.remove_named("Work");
        assert_eq!(Flags::resolve(&stored, &env).modified_count(), 2);
        assert!(Flags::resolve(&stored, &env).bool(ids::GH_CLONE_LIST));
    }

    #[test]
    fn export_contains_one_stored_profile_and_import_does_not_switch_it() {
        let mut source = FlagOverrides::default();
        source.save_named("Unrelated", None).unwrap();
        source
            .overrides
            .insert("app-language".into(), Value::text("zh-CN"));
        source.save_named("开发/工作", None).unwrap();
        let file = source.current_file();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(file.suggested_filename());
        assert_eq!(path.file_name().unwrap(), "corvene-开发-工作.json");
        file.write(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("Unrelated") && !text.contains("saved_presets"));
        let compatible: FlagOverrides = serde_json::from_str(&text).unwrap();
        assert_eq!(compatible.snapshot(), source.snapshot());
        let (imported, report) = PresetFile::read(&path).unwrap();
        assert!(report.unknown.is_empty());
        assert_eq!(imported, file);
        let mut destination = FlagOverrides::default();
        destination
            .save_named("Imported", Some(imported.values))
            .unwrap();
        assert!(destination.overrides.is_empty());
        destination.select_named("Imported").unwrap();
        assert_eq!(destination.snapshot(), source.snapshot());
        let mut env = EnvFlags::default();
        env.values.insert(ids::APP_LANGUAGE, Value::text("en"));
        let locked = Flags::resolve(&destination, &env);
        assert!(locked.is_env_locked(ids::APP_LANGUAGE));
        assert_eq!(locked.text(ids::APP_LANGUAGE), "en");
        assert_eq!(destination.snapshot(), source.snapshot());
        env.preset = Some(Preset::Familiar);
        assert_eq!(
            Flags::resolve(&destination, &env).preset_title(),
            "Familiar"
        );
    }

    #[test]
    fn stored_and_current_exports_remain_distinct_when_the_store_reopens() {
        use crate::persistence::StoreExt;
        use corvene_store::Store;

        let dir = tempfile::tempdir().unwrap();
        let mut values = FlagOverrides::default();
        values.save_named("Personal", None).unwrap();
        values
            .overrides
            .insert("favorites-sidebar".into(), Value::Bool(false));
        values.save_named("Work", None).unwrap();
        // Returning to the built-in default intentionally removes the flat override.
        values.overrides.remove("favorites-sidebar");
        values
            .overrides
            .insert("app-language".into(), Value::text("en"));
        {
            let store = Store::open_in(dir.path()).unwrap();
            store.save_flags(&values).unwrap();
        }
        let store = Store::open_in(dir.path()).unwrap();
        let mut loaded = store.flags().unwrap();
        assert_eq!(loaded, values);
        let current = loaded.current_file();
        let work = loaded.saved_file("Work").unwrap();
        assert_eq!(work.name, current.name);
        assert_ne!(work.values, current.values);
        assert!(work.json().contains("favorites-sidebar"));
        assert!(!work.json().contains("app-language"));
        assert!(!current.json().contains("favorites-sidebar"));
        let file = dir.path().join("work.json");
        current.write(&file).unwrap();
        work.write(&file).unwrap();
        assert_eq!(PresetFile::read(&file).unwrap().0, work);
        loaded.remove_named("Personal");
        assert_eq!(loaded.current_file(), current);
        assert!(loaded.saved_file("Personal").is_none());
        assert!(loaded.select_named("Missing").is_err());
        assert_eq!(loaded.current_file(), current);
        loaded.select_named("Work").unwrap();
        assert_eq!(loaded.current_file(), work);
    }

    #[test]
    fn file_import_suggests_a_name_and_limits_size() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("工作.json");
        std::fs::write(&file, r#"{"preset":"familiar"}"#).unwrap();
        let (preset, _) = PresetFile::read(&file).unwrap();
        assert_eq!(preset.name.as_deref(), Some("工作"));
        let mut large = std::fs::File::create(&file).unwrap();
        large.write_all(br#"{"preset":"max"}"#).unwrap();
        large.write_all(&vec![b' '; 4 * 1024 * 1024]).unwrap();
        drop(large);
        assert!(PresetFile::read(&file).is_err());
    }

    #[test]
    fn flags_json_has_one_validation_path_and_named_presets_stay_local() {
        let json = r#"{"preset":"familiar","overrides":{"unknown":true,"gh-clone-list":true},"saved_presets":{"injected":{}}}"#;
        let (file, report) = PresetFile::parse(json).unwrap();
        assert_eq!(report.unknown, ["unknown"]);
        assert_eq!(file.values.overrides.len(), 1);
        assert!(!file.json().contains("injected"));
        assert!(
            PresetFile::parse(r#"{"preset":"corvene","overrides":{"app-language":false}}"#)
                .is_err()
        );
        assert!(PresetFile::parse("not JSON").is_err());
        assert!(PresetFile::parse(r#"{"settings":{}}"#).is_err());
        assert!(PresetFile::parse(r#"{"name":"Nothing"}"#).is_err());
        assert!(PresetFile::parse(r#"{"preset":null}"#).is_err());
    }

    #[test]
    fn legacy_partial_clipboard_exports_keep_their_defaults() {
        let (preset, _) = PresetFile::parse(r#"{"preset":"max"}"#).unwrap();
        assert_eq!(preset.values.preset, Preset::Max);
        assert!(preset.values.overrides.is_empty());
        let (partial, _) = PresetFile::parse(r#"{"overrides":{"gh-clone-list":true}}"#).unwrap();
        assert_eq!(partial.values.preset, Preset::default());
        assert_eq!(partial.values.overrides["gh-clone-list"], Value::Bool(true));
    }
}
