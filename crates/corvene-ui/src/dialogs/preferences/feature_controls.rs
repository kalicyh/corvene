//! Settings shortcuts for flags. Values are staged with the rest of the
//! dialog and saved through the same dispatcher as the Flags editor.
use super::*;
use crate::widgets::IconButtonA11y;
use corvene_core::flags::{self, FlagId, Value, ids};

impl PreferencesDialog {
    fn flag_value<'a>(&'a self, id: FlagId, cx: &'a App) -> &'a Value {
        self.flag_edits
            .get(&id)
            .unwrap_or_else(|| self.state.read(cx).flags.value(id))
    }

    fn flag_enabled(&self, id: FlagId, cx: &App) -> bool {
        self.flag_value(id, cx).as_bool().unwrap_or(false)
    }

    fn flag_lock_note(&self, id: FlagId, cx: &App) -> Option<String> {
        let state = self.state.read(cx);
        state.flags.is_env_locked(id).then(|| {
            let source = state.flag_lock_source(Some(id));
            crate::tr_format!(
                "Set by {source} for this session.",
                "当前会话由 {source} 指定。"
            )
        })
    }

    pub(super) fn flag_control(&self, id: FlagId, cx: &Context<Self>) -> Div {
        let def = flags::def(id);
        let lock_note = self.flag_lock_note(id, cx);
        let weak = cx.weak_entity();
        let description = lock_note
            .as_deref()
            .unwrap_or_else(|| crate::tr(def.summary));
        div()
            .flex()
            .flex_col()
            .mb(SPACING())
            .gap(SPACING_HALF())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(SPACING())
                    .child(div().flex_1().child(crate::tr(def.title)))
                    .child(
                        crate::widgets::switch(
                            ("prefs-flag", id.0 as usize),
                            self.flag_enabled(id, cx),
                            lock_note.is_some(),
                            move |on, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.flag_edits.insert(id, Value::Bool(on));
                                    cx.notify();
                                });
                            },
                            cx,
                        )
                        .aria_label(crate::tr(def.title))
                        .aria_description(description.to_owned()),
                    ),
            )
            .child(
                div()
                    .text_size(FONT_SIZE_SM())
                    .text_color(cx.ghd().text_secondary)
                    .child(description.to_owned()),
            )
    }

    pub(super) fn language_field(&self, cx: &Context<Self>) -> Div {
        let flag = ids::APP_LANGUAGE;
        let definition = flags::def(flag);
        let flags::Kind::Select { options } = definition.kind else {
            return div();
        };
        let selected = self.flag_value(flag, cx).as_text();
        let ix = options
            .iter()
            .position(|option| Some(option.value) == selected)
            .unwrap_or(0);
        let labels: Vec<SharedString> = options
            .iter()
            .map(|choice| crate::tr(choice.label).into())
            .collect();
        let lock_note = self.flag_lock_note(flag, cx);
        let current = labels[ix].clone();
        let weak = cx.weak_entity();
        let choose: SelectHandler = Rc::new(move |ix, _, cx| {
            if let Some(choice) = options.get(ix) {
                let _ = weak.update(cx, |this, cx| {
                    this.flag_edits.insert(flag, Value::text(choice.value));
                    cx.notify();
                });
            }
        });
        div()
            .mb(SPACING())
            .child(labeled(
                crate::tr(definition.title),
                select_button(
                    "prefs-language",
                    current.clone(),
                    labels,
                    Some(ix),
                    lock_note.is_some(),
                    choose,
                    cx,
                )
                .a11y_button(format!("{} · {current}", crate::tr(definition.title))),
                cx,
            ))
            .when_some(lock_note, |d, note| {
                d.child(settings_description(cx).child(note))
            })
    }

    pub(super) fn repository_features(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .child(section_heading(crate::tr("Repositories"), cx))
            .child(self.flag_control(ids::FAVORITES_SIDEBAR, cx))
            .when(self.flag_enabled(ids::FAVORITES_SIDEBAR, cx), |d| {
                d.child(self.flag_control(ids::REPOSITORY_GROUP_FAVORITES, cx))
            })
            .child(self.flag_control(ids::CUSTOM_REPOSITORY_GROUPS, cx))
            .when(self.flag_enabled(ids::CUSTOM_REPOSITORY_GROUPS, cx), |d| {
                d.child(self.flag_control(ids::MANAGE_REPOSITORY_GROUPS, cx))
            })
            .child(self.flag_control(ids::SUGGEST_VERSION_TAG, cx))
    }

    pub(super) fn github_cli_section(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .mt(SPACING())
            .child(section_heading("GitHub CLI", cx))
            .child(self.flag_control(ids::GH_CLI_ACCOUNT, cx))
            .child(self.flag_control(ids::GH_CLONE_LIST, cx))
            .child(self.flag_control(ids::GH_REPOSITORY_AUTH, cx))
    }
}
