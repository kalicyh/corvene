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
}
