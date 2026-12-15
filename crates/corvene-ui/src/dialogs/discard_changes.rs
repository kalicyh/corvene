//! GHD `ui/discard-changes/discard-changes-dialog.tsx`: warning dialog that
//! lists the files (up to 10), the Trash hint and the "do not show again"
//! opt-out - which Discard All Changes leaves out
//! (`showDiscardChangesSetting: false`); then Cancel holds focus.
//!
//! Deviation: when every discarded entry is a submodule nothing goes to the
//! Trash, so the Trash sentence is left out (`721-discard-submodule-no-trash-hint`).
//! A second opt-out snoozes the confirmation for this repository for the
//! flag's minutes (`723-discard-confirm-snooze`).
//! Flag `discard-skips-trash`): discarded files are deleted
//! instead of moved to the Trash, and the hint says they cannot be restored.

use corvene_core::Dispatcher;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::context_menu::mac_or;
use crate::dialog::{
    DialogFrame, DialogKind, GroupButtonSpec, OkCancelButtonGroup, dialog_with_kind_framed,
};
use crate::scrollbar::ScrollbarExt;
use crate::theme::ActiveGhdTheme;
use crate::theme::mono_font;
use crate::theme::sizes::*;
use crate::widgets::checkbox_row_focus;

const MAX_FILES_TO_LIST: usize = 10;

pub struct DiscardChangesDialog {
    repo: u64,
    paths: std::rc::Rc<Vec<String>>,
    all: bool,
    dont_show_again: bool,
    /// `723-discard-confirm-snooze`
    snooze: bool,
    /// The autofocused checkbox's ring, until a mouse press.
    focus_visible: bool,
}

impl DiscardChangesDialog {
    pub fn new(repo: u64, paths: Vec<String>, all: bool) -> Self {
        Self {
            repo,
            paths: std::rc::Rc::new(paths),
            all,
            dont_show_again: false,
            snooze: false,
            focus_visible: true,
        }
    }
}

impl Render for DiscardChangesDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let (title, ok_label) = if self.all {
            (
                mac_or("Confirm Discard All Changes", "Confirm discard all changes"),
                mac_or("Discard All Changes", "Discard all changes"),
            )
        } else {
            (
                mac_or("Confirm Discard Changes", "Confirm discard changes"),
                mac_or("Discard Changes", "Discard changes"),
            )
        };
        let skips_trash = corvene_core::AppState::global(cx)
            .read(cx)
            .flags
            .bool(corvene_core::flags::ids::DISCARD_SKIPS_TRASH);
        let t = cx.ghd();
        let all = self.all;
        let dont_show = self.dont_show_again;
        let focus_visible = self.focus_visible;
        let weak = cx.weak_entity();
        let count = self.paths.len();
        // `721-discard-submodule-no-trash-hint`
        let only_submodules = {
            let s = corvene_core::AppState::global(cx).read(cx);
            s.flags
                .bool(corvene_core::flags::ids::DISCARD_SUBMODULE_NO_TRASH_HINT)
                && s.repo_states
                    .get(&self.repo)
                    .and_then(|rs| rs.status.as_deref())
                    .is_some_and(|st| {
                        let submodules: std::collections::HashSet<&str> = st
                            .files
                            .iter()
                            .filter(|f| f.status.submodule)
                            .map(|f| f.path.as_str())
                            .collect();
                        !self.paths.is_empty()
                            && self.paths.iter().all(|p| submodules.contains(p.as_str()))
                    })
        };
        // `723-discard-confirm-snooze` (not for Discard All)
        let snooze_minutes = corvene_core::AppState::global(cx)
            .read(cx)
            .flags
            .number(corvene_core::flags::ids::DISCARD_CONFIRM_SNOOZE);
        let snooze = self.snooze;
        let snooze_weak = cx.weak_entity();
        let file_list = if count > MAX_FILES_TO_LIST {
            div().mb(SPACING()).child(crate::tr_format!(
                "Are you sure you want to discard all {count} changed files?",
                "确定要丢弃全部 {count} 个已更改文件吗？"
            ))
        } else {
            // a flex column: block layout would collapse the paragraph's and
            // the list's margins, which GHD keeps apart (flow inside a <div>
            // whose <ul> has its own 10 px margins)
            div()
                .flex()
                .flex_col()
                .child(div().mb(SPACING()).child(crate::tr(
                    "Are you sure you want to discard all changes to:",
                )))
                .child(
                    div()
                        .id("discard-file-list")
                        .max_h(zpx(175.))
                        .overflow_y_scroll()
                        .my(SPACING())
                        .flex()
                        .flex_col()
                        .children(self.paths.iter().map(|p| {
                            // `PathText`: the directory in the secondary colour
                            let (dir, name) = match p.rfind('/') {
                                Some(i) => (&p[..=i], &p[i + 1..]),
                                None => ("", p.as_str()),
                            };
                            let dir = crate::format::display_path(dir);
                            div()
                                .flex()
                                .flex_row()
                                .line_height(zpx(18.))
                                .font_family(mono_font())
                                .when(!dir.is_empty(), |d| {
                                    d.child(
                                        div().text_color(t.text_secondary).child(dir.to_string()),
                                    )
                                })
                                .child(name.to_string())
                        }))
                        .with_scrollbar(),
                )
        };
        let content = div()
            .flex()
            .flex_col()
            .child(file_list)
            .when(!only_submodules, |d| {
                d.child(div().when(!all, |d| d.mb(SPACING())).child(if skips_trash {
                    crate::tr("Discarded files are deleted permanently and cannot be restored.")
                } else if cfg!(windows) {
                    crate::tr("Changes can be restored by retrieving them from the Recycle Bin.")
                } else {
                    crate::tr("Changes can be restored by retrieving them from the Trash.")
                }))
            })
            .when(!all, |d| {
                d.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.focus_visible = false;
                        cx.notify();
                    }),
                )
                .child(checkbox_row_focus(
                    "discard-dont-show",
                    dont_show,
                    crate::tr("Do not show this message again"),
                    focus_visible,
                    move |value, _, cx| {
                        weak.update(cx, |this, cx| {
                            this.dont_show_again = value;
                            cx.notify();
                        })
                        .ok();
                    },
                    cx,
                ))
                .when(snooze_minutes > 0, |d| {
                    d.child(crate::widgets::checkbox_row(
                        "discard-snooze",
                        snooze,
                        crate::tr_format!(
                            "Do not show this message again for {snooze_minutes} minutes",
                            "在 {snooze_minutes} 分钟内不再显示此消息"
                        ),
                        move |value, _, cx| {
                            snooze_weak
                                .update(cx, |this, cx| {
                                    this.snooze = value;
                                    cx.notify();
                                })
                                .ok();
                        },
                        cx,
                    ))
                })
            });
        let repo = self.repo;
        let paths = self.paths.clone();
        let dont_show_again = self.dont_show_again;
        // GHD: with a destructive Ok, Cancel is the default (primary) button.
        dialog_with_kind_framed(
            "dialog-discard-changes",
            DialogKind::Warning,
            title,
            content,
            OkCancelButtonGroup {
                destructive: true,
                cancel: GroupButtonSpec {
                    id: "discard-cancel",
                    label: crate::tr("Cancel").into(),
                    disabled: false,
                    on_click: Box::new(close),
                },
                ok: GroupButtonSpec {
                    id: "discard-ok",
                    label: ok_label.into(),
                    disabled: false,
                    on_click: Box::new(move |_, cx| {
                        if dont_show_again {
                            Dispatcher::update_settings(cx, |s| s.confirm_discard_changes = false);
                        } else if snooze && !all {
                            Dispatcher::snooze_discard_confirm(repo, cx);
                        }
                        Dispatcher::discard_changes(repo, paths.to_vec(), cx);
                        Dispatcher::close_popup(cx);
                    }),
                },
            }
            .into_buttons(),
            DialogFrame {
                focus_primary: all,
                ..DialogFrame::default()
            },
            close,
            window,
            cx,
        )
    }
}
