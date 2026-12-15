//! GHD `ui/forks/create-fork-dialog.tsx` (`styles/ui/dialogs/_create-fork.scss`)
//! and `ui/choose-fork-settings/choose-fork-settings-dialog.tsx`
//! (`_fork-settings.scss`), plus the `ForkSettingsDescription` list shared
//! with Repository Settings › Fork Behavior; also
//! `ui/upstream-already-exists/upstream-already-exists.tsx`.

use corvene_core::{AppState, Dispatcher, ForkContributionTarget, GitHubRepository};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::context_menu::mac_or;
use crate::dialog::{
    DialogButton, DialogKind, GroupButtonSpec, OkCancelButtonGroup, dialog, dialog_with_kind,
};
use crate::dialogs::branch_dialogs::ref_chip;
use crate::theme::ActiveGhdTheme;
use crate::theme::sizes::*;
use crate::widgets::{Inline, link_button, paragraph, segmented_option};

/// GHD `ForkSettingsDescription`
/// (`ui/repository-settings/fork-contribution-target-description.tsx`): each
/// list item as the text before the target repository's full name (bold),
/// the name and the text after it. The target is the fork itself for
/// `Own` (GHD `Self`) and its parent for `Parent`.
pub fn fork_settings_description_parts(
    github: &GitHubRepository,
    target: ForkContributionTarget,
) -> Vec<(&'static str, String, &'static str)> {
    let name = match (target, &github.parent) {
        (ForkContributionTarget::Parent, Some(parent)) => parent.full_name(),
        _ => github.full_name(),
    };
    [
        (
            crate::tr("Pull requests targeting "),
            crate::tr(" will be shown in the pull request list."),
        ),
        (crate::tr("Issues will be created in "), "."),
        (
            crate::tr("\"View on GitHub\" will open "),
            crate::tr(" in the browser."),
        ),
        (
            crate::tr("New branches will be based on "),
            crate::tr("'s default branch."),
        ),
        (
            crate::tr("Autocompletion of user and issues will be based on "),
            ".",
        ),
    ]
    .into_iter()
    .map(|(lead, tail)| (lead, name.clone(), tail))
    .collect()
}

/// The text of each `ForkSettingsDescription` list item.
pub fn fork_settings_description_items(
    github: &GitHubRepository,
    target: ForkContributionTarget,
) -> Vec<String> {
    fork_settings_description_parts(github, target)
        .into_iter()
        .map(|(lead, name, tail)| format!("{lead}{name}{tail}"))
        .collect()
}

/// `ForkSettingsDescription`, drawn from [`fork_settings_description_parts`].
pub fn fork_settings_description(
    github: &GitHubRepository,
    target: ForkContributionTarget,
    cx: &App,
) -> AnyElement {
    let t = cx.ghd();
    div()
        .mt(SPACING())
        .flex()
        .flex_col()
        .text_size(FONT_SIZE_SM())
        .text_color(t.text_secondary)
        .children(
            fork_settings_description_parts(github, target)
                .into_iter()
                .map(|(lead, name, tail)| {
                    div()
                        .flex()
                        .flex_row()
                        .gap(zpx(3.))
                        .child("•")
                        .child(paragraph(vec![
                            lead.into(),
                            Inline::Element(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name)
                                    .into_any_element(),
                            ),
                            tail.into(),
                        ]))
                }),
        )
        .into_any_element()
}

pub struct CreateForkDialog {
    state: Entity<AppState>,
    repo: u64,
    loading: bool,
    error: Option<String>,
}

impl CreateForkDialog {
    pub fn new(state: Entity<AppState>, repo: u64, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Self {
            state,
            repo,
            loading: false,
            error: None,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        cx.notify();
        let weak = cx.weak_entity();
        Dispatcher::create_fork(
            self.repo,
            move |error, cx| {
                let Some(cx) = cx.gpui_app() else { return };
                weak.update(cx, |this, cx| {
                    this.loading = false;
                    this.error = error;
                    cx.notify();
                })
                .ok();
            },
            cx,
        );
    }
}

impl Render for CreateForkDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.ghd();
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let (github, login) = {
            let s = self.state.read(cx);
            let github = s.repository(self.repo).and_then(|r| r.github.clone());
            let login = s
                .account_for_repository(self.repo)
                .map(|a| a.login.clone())
                .unwrap_or_default();
            (github, login)
        };
        let Some(github) = github else {
            return div().into_any_element();
        };
        let fork_name = format!("{login}/{}", github.name);
        let bold = |text: String| {
            Inline::Element(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text)
                    .into_any_element(),
            )
        };
        let content: AnyElement = match &self.error {
            None => div()
                .w(crate::theme::fit_width(460.))
                .flex()
                .flex_col()
                .gap(SPACING())
                .child(paragraph(vec![
                    crate::tr("It looks like you don’t have write access to ").into(),
                    bold(github.full_name()),
                    crate::tr(". If you should, please check with a repository administrator.")
                        .into(),
                ]))
                .child(paragraph(vec![
                    crate::tr("Do you want to create a fork of this repository at ").into(),
                    bold(fork_name.clone()),
                    crate::tr(" to continue?").into(),
                ]))
                .into_any_element(),
            Some(error) => div()
                .w(crate::theme::fit_width(460.))
                .flex()
                .flex_col()
                .gap(SPACING())
                .child(paragraph(vec![
                    crate::tr("Creating your fork ").into(),
                    bold(fork_name.clone()),
                    crate::tr(" failed. You can try ").into(),
                    Inline::Element(
                        link_button(
                            "create-fork-manually",
                            crate::tr("creating the fork manually on GitHub"),
                            cx,
                        )
                        .on_click({
                            let url = github.html_url.clone();
                            move |_, _, cx| corvene_core::Dispatcher::open_url(&url, cx)
                        })
                        .into_any_element(),
                    ),
                    ".".into(),
                ]))
                .child(
                    div()
                        .mt(SPACING())
                        .p(SPACING())
                        .rounded(BORDER_RADIUS())
                        .bg(t.box_alt_background)
                        .font_family(crate::theme::mono_font())
                        .text_size(FONT_SIZE_SM())
                        .child(error.clone()),
                )
                .into_any_element(),
        };
        let weak = cx.weak_entity();
        let buttons = if self.error.is_some() {
            vec![DialogButton {
                id: "create-fork-close",
                label: crate::tr("Close").into(),
                primary: true,
                disabled: false,
                on_click: Box::new(close),
            }]
        } else {
            OkCancelButtonGroup {
                destructive: false,
                cancel: GroupButtonSpec {
                    id: "create-fork-cancel",
                    label: crate::tr("Cancel").into(),
                    disabled: self.loading,
                    on_click: Box::new(close),
                },
                ok: GroupButtonSpec {
                    id: "create-fork-ok",
                    label: mac_or("Fork This Repository", "Fork this repository").into(),
                    disabled: self.loading,
                    on_click: Box::new(move |_, cx| {
                        weak.update(cx, |this, cx| this.submit(cx)).ok();
                    }),
                },
            }
            .into_buttons()
        };
        if self.error.is_some() {
            dialog_with_kind(
                "create-fork",
                DialogKind::Error,
                crate::tr("Do you want to fork this repository?"),
                content,
                buttons,
                close,
                window,
                cx,
            )
            .into_any_element()
        } else {
            dialog(
                "create-fork",
                crate::tr("Do you want to fork this repository?"),
                content,
                buttons,
                close,
                window,
                cx,
            )
            .into_any_element()
        }
    }
}

pub struct ChooseForkSettingsDialog {
    state: Entity<AppState>,
    repo: u64,
    target: ForkContributionTarget,
}

impl ChooseForkSettingsDialog {
    pub fn new(state: Entity<AppState>, repo: u64, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let target = state
            .read(cx)
            .repository(repo)
            .map(|r| r.fork_contribution_target())
            .unwrap_or_default();
        Self {
            state,
            repo,
            target,
        }
    }
}

impl Render for ChooseForkSettingsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let Some(github) = self
            .state
            .read(cx)
            .repository(self.repo)
            .and_then(|r| r.github.clone())
        else {
            return div().into_any_element();
        };
        let parent_name = github
            .parent
            .as_ref()
            .map(|p| p.full_name())
            .unwrap_or_default();
        let own_name = github.full_name();
        let selected = self.target;
        let content = div()
            .w(crate::theme::fit_width(440.))
            .flex()
            .flex_col()
            .child(div().mb(SPACING()).child(crate::tr(
                "This repository is a fork. How do you plan to use it?",
            )))
            .child(
                segmented_option(
                    "fork-target-parent",
                    crate::tr("To contribute to the parent project"),
                    crate::tr_format!(
                        "We will help you contribute to the {parent_name} repository",
                        "我们将帮助你为 {parent_name} 仓库代码"
                    ),
                    selected == ForkContributionTarget::Parent,
                    true,
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.target = ForkContributionTarget::Parent;
                    cx.notify();
                })),
            )
            .child(
                segmented_option(
                    "fork-target-self",
                    crate::tr("For my own purposes"),
                    crate::tr_format!(
                        "We will help you contribute to the {own_name} repository",
                        "我们将帮助你为 {own_name} 仓库代码"
                    ),
                    selected == ForkContributionTarget::Own,
                    false,
                    true,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.target = ForkContributionTarget::Own;
                    cx.notify();
                })),
            )
            .child(fork_settings_description(&github, selected, cx));
        let repo = self.repo;
        dialog(
            "fork-settings",
            crate::tr("How are you planning to use this fork?"),
            content,
            OkCancelButtonGroup {
                destructive: false,
                cancel: GroupButtonSpec {
                    id: "fork-settings-cancel",
                    label: crate::tr("Cancel").into(),
                    disabled: false,
                    on_click: Box::new(close),
                },
                ok: GroupButtonSpec {
                    id: "fork-settings-ok",
                    label: crate::tr("Continue").into(),
                    disabled: false,
                    on_click: Box::new(move |_, cx| {
                        Dispatcher::set_fork_contribution_target(repo, selected, cx);
                        Dispatcher::close_popup(cx);
                    }),
                },
            }
            .into_buttons(),
            close,
            window,
            cx,
        )
        .into_any_element()
    }
}

// ---------------------------------------------------------------------------

/// GHD `UpstreamAlreadyExists`: the fork's `upstream` remote does not point
/// at the parent. Update is destructive, so Ignore is the default button.
pub struct UpstreamAlreadyExistsDialog {
    state: Entity<AppState>,
    repo: u64,
    existing_url: String,
}

impl UpstreamAlreadyExistsDialog {
    pub fn new(state: Entity<AppState>, repo: u64, existing_url: String) -> Self {
        Self {
            state,
            repo,
            existing_url,
        }
    }
}

impl Render for UpstreamAlreadyExistsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (name, parent, expected_url) = {
            let s = self.state.read(cx);
            let repository = s.repository(self.repo);
            let parent = repository
                .and_then(|r| r.github.as_ref())
                .and_then(|gh| gh.parent.as_deref())
                .cloned();
            let expected_url = parent
                .as_ref()
                .map(|p| Dispatcher::parent_remote_url(s, self.repo, p))
                .unwrap_or_default();
            (
                repository.map(|r| r.name()).unwrap_or_default(),
                parent,
                expected_url,
            )
        };
        let repo = self.repo;
        // GHD dismisses without choosing on Escape / close
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let Some(parent) = parent else {
            return div().into_any_element();
        };
        let chip = |text: String| Inline::Element(ref_chip(text, cx).into_any_element());
        let bullet = |label: &'static str, value: String| {
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap(SPACING_HALF())
                .pl(SPACING())
                .child("•")
                .child(paragraph(vec![label.into(), chip(value)]))
        };
        let content = div()
            .w(crate::theme::fit_width(460.))
            .flex()
            .flex_col()
            .gap(SPACING())
            .child(paragraph(vec![
                crate::tr("The repository ").into(),
                chip(name),
                crate::tr(" is a fork of ").into(),
                chip(parent.full_name()),
                crate::tr(", but its ").into(),
                chip(corvene_core::forks::UPSTREAM_REMOTE_NAME.to_string()),
                crate::tr(" remote points elsewhere.").into(),
            ]))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACING_HALF())
                    .child(bullet(crate::tr("Current: "), self.existing_url.clone()))
                    .child(bullet(crate::tr("Expected: "), expected_url)),
            )
            .child(paragraph(vec![
                crate::tr("Would you like to update the remote to use the expected URL?").into(),
            ]));
        dialog_with_kind(
            "upstream-already-exists",
            DialogKind::Warning,
            mac_or("Upstream Already Exists", "Upstream already exists"),
            content,
            vec![
                DialogButton {
                    id: "upstream-already-exists-ignore",
                    label: crate::tr("Ignore").into(),
                    primary: true,
                    disabled: false,
                    on_click: Box::new(move |_, cx| {
                        Dispatcher::ignore_existing_upstream_remote(repo, cx);
                        Dispatcher::close_popup(cx);
                    }),
                },
                DialogButton {
                    id: "upstream-already-exists-update",
                    label: crate::tr("Update").into(),
                    primary: false,
                    disabled: false,
                    on_click: Box::new(move |_, cx| {
                        Dispatcher::close_popup(cx);
                        Dispatcher::update_existing_upstream_remote(repo, cx);
                    }),
                },
            ],
            close,
            window,
            cx,
        )
        .into_any_element()
    }
}
