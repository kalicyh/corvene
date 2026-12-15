//! Corvene (`290-custom-repository-groups`): the repository list's "Move to
//! Group…" dialog. A group name (prefilled with the current one), the
//! groups already in use as links that fill it in, and "Remove from Group"
//! when the repository is in one. GHD has no custom groups: its list groups
//! by owner only (`ui/repositories-list/group-repositories.ts`).

use corvene_core::repository_groups::{GroupEdit, valid_edit};
use corvene_core::{AppState, Dispatcher};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::context_menu::mac_or;
use crate::dialog::{GroupButtonSpec, OkCancelButtonGroup, dialog};
use crate::theme::ActiveGhdTheme;
use crate::theme::sizes::*;
use crate::widgets::{link_button, text_box};

pub struct MoveRepositoryToGroupDialog {
    state: Entity<AppState>,
    repo: u64,
    name: Entity<InputState>,
}

impl MoveRepositoryToGroupDialog {
    pub fn new(
        state: Entity<AppState>,
        repo: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial = state
            .read(cx)
            .repository(repo)
            .and_then(|r| r.group.clone())
            .unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(crate::tr("Group name")));
        name.update(cx, |s, cx| s.set_value(initial, window, cx));
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        let handle = name.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        Self { state, repo, name }
    }
}

pub use corvene_core::repository_groups::custom_groups;

impl Render for MoveRepositoryToGroupDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let t = cx.ghd().clone();
        let (name, current, groups) = {
            let s = self.state.read(cx);
            let repo = s.repository(self.repo);
            (
                repo.map(|r| r.name()).unwrap_or_default(),
                repo.and_then(|r| r.group.clone()),
                custom_groups(s),
            )
        };
        let value = self.name.read(cx).value().trim().to_string();
        let disabled = value.is_empty() || current.as_deref() == Some(value.as_str());
        let repo = self.repo;
        let others: Vec<String> = groups
            .into_iter()
            .filter(|g| current.as_deref() != Some(g.as_str()))
            .collect();
        let input = self.name.clone();
        let content = div()
            .flex()
            .flex_col()
            .gap(SPACING())
            .child(crate::tr_format!(
                "Choose the repository list group for \"{name}\". It shows above the owner groups.",
                "为“{name}”选择仓库组。自定义组会显示在所有者分组上方。"
            ))
            .child(text_box("repository-group", &self.name, None, window, cx))
            .when(!others.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(SPACING_HALF())
                        .child(
                            div()
                                .text_color(t.text_secondary)
                                .child(crate::tr("Groups:")),
                        )
                        .children(others.into_iter().enumerate().map(|(ix, group)| {
                            let input = input.clone();
                            link_button(("repository-group-pick", ix), group.clone(), cx).on_click(
                                move |_, window, cx| {
                                    input.update(cx, |s, cx| s.set_value(group.clone(), window, cx))
                                },
                            )
                        })),
                )
            })
            .when_some(current, |d, current| {
                d.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(SPACING_HALF())
                        .child(div().text_color(t.text_secondary).child(crate::tr_format!(
                            "In \"{current}\".",
                            "当前位于“{current}”。"
                        )))
                        .child(
                            link_button(
                                "repository-group-remove",
                                mac_or("Remove from Group", "Remove from group"),
                                cx,
                            )
                            .on_click(move |_, _, cx| {
                                Dispatcher::close_popup(cx);
                                Dispatcher::set_repository_group(repo, None, cx);
                            }),
                        ),
                )
            });
        dialog(
            "dialog-move-repository-to-group",
            mac_or("Move to Group", "Move to group"),
            content,
            OkCancelButtonGroup {
                destructive: false,
                cancel: GroupButtonSpec {
                    id: "repository-group-cancel",
                    label: crate::tr("Cancel").into(),
                    disabled: false,
                    on_click: Box::new(close),
                },
                ok: GroupButtonSpec {
                    id: "repository-group-ok",
                    label: crate::tr("Move").into(),
                    disabled,
                    on_click: Box::new(move |_, cx| {
                        if disabled {
                            return;
                        }
                        Dispatcher::close_popup(cx);
                        Dispatcher::set_repository_group(repo, Some(value.clone()), cx);
                    }),
                },
            }
            .into_buttons(),
            close,
            window,
            cx,
        )
    }
}

pub struct EditRepositoryGroupDialog {
    state: Entity<AppState>,
    edit: GroupEdit,
    name: Entity<InputState>,
}

impl EditRepositoryGroupDialog {
    pub fn new(
        state: Entity<AppState>,
        edit: GroupEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(crate::tr("Group name")));
        if let GroupEdit::Rename(old) = &edit {
            name.update(cx, |s, cx| {
                s.set_value(old.clone(), window, cx);
                s.select_all(window, cx);
            });
        }
        if !matches!(edit, GroupEdit::Delete(_)) {
            window.focus(&name.read(cx).focus_handle(cx), cx);
        }
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        Self { state, edit, name }
    }
}

impl Render for EditRepositoryGroupDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let edit = self.edit.clone();
        let value = self.name.read(cx).value().trim().to_owned();
        let groups = custom_groups(self.state.read(cx));
        let disabled = !valid_edit(&edit, &value, &groups);
        let (title, label) = match &edit {
            GroupEdit::Create { .. } => (crate::tr("New Repository Group"), crate::tr("Create")),
            GroupEdit::Rename(_) => (crate::tr("Rename Repository Group"), crate::tr("Rename")),
            GroupEdit::Delete(_) => (crate::tr("Delete Repository Group"), crate::tr("Delete")),
        };
        let content = div().flex().flex_col().gap(SPACING());
        let content = if let GroupEdit::Delete(name) = &edit {
            content.child(crate::tr_format!("Delete the group “{name}”? Its repositories and their individual favorites will be kept.", "删除分组“{name}”吗？组内的仓库和单独收藏的仓库都会保留。"))
        } else {
            let duplicate = !value.is_empty()
                && disabled
                && !matches!(&edit, GroupEdit::Rename(old) if *old == value);
            content
                .child(crate::tr("Group name"))
                .child(text_box(
                    "repository-group-name",
                    &self.name,
                    None,
                    window,
                    cx,
                ))
                .when(duplicate, |d| {
                    d.child(crate::tr("A group with this name already exists."))
                })
        };
        dialog(
            "dialog-edit-repository-group",
            title,
            content,
            OkCancelButtonGroup {
                destructive: matches!(edit, GroupEdit::Delete(_)),
                cancel: GroupButtonSpec {
                    id: "edit-group-cancel",
                    label: crate::tr("Cancel").into(),
                    disabled: false,
                    on_click: Box::new(close),
                },
                ok: GroupButtonSpec {
                    id: "edit-group-ok",
                    label: label.into(),
                    disabled,
                    on_click: Box::new(move |_, cx| {
                        if !disabled {
                            Dispatcher::close_popup(cx);
                            Dispatcher::edit_repository_group(&edit, &value, cx);
                        }
                    }),
                },
            }
            .into_buttons(),
            close,
            window,
            cx,
        )
    }
}
