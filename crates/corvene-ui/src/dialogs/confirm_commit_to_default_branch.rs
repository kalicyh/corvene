//! Corvene addition (`732-confirm-commit-to-default-branch`, no GHD
//! counterpart): committing on the repository's default branch asks first.
//! Laid out like `unknown_authors.rs`.

use corvene_core::commit_checks::CommitChecks;
use corvene_core::{Dispatcher, Popup};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::dialog::{DialogKind, GroupButtonSpec, OkCancelButtonGroup, dialog_with_kind};

pub struct ConfirmCommitToDefaultBranchDialog {
    repo: u64,
    branch: String,
    summary: String,
    description: String,
    unknown_co_authors: Vec<String>,
    checks: CommitChecks,
}

impl ConfirmCommitToDefaultBranchDialog {
    pub fn new(
        repo: u64,
        branch: String,
        summary: String,
        description: String,
        unknown_co_authors: Vec<String>,
        checks: CommitChecks,
    ) -> Self {
        Self {
            repo,
            branch,
            summary,
            description,
            unknown_co_authors,
            checks,
        }
    }
}

impl Render for ConfirmCommitToDefaultBranchDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let content = div().child(crate::tr_format!(
            "You're about to commit directly to {}, the default branch. Are you sure you want \
             to commit?",
            "即将直接提交到默认分支 {}。确定提交吗？",
            self.branch
        ));
        let (repo, summary, description, unknown) = (
            self.repo,
            self.summary.clone(),
            self.description.clone(),
            self.unknown_co_authors.clone(),
        );
        let checks = self.checks.clone();
        dialog_with_kind(
            "confirm-commit-to-default-branch",
            DialogKind::Warning,
            crate::tr("Commit to Default Branch"),
            content,
            OkCancelButtonGroup {
                destructive: true,
                cancel: GroupButtonSpec {
                    id: "confirm-commit-to-default-branch-cancel",
                    label: crate::tr("Cancel").into(),
                    disabled: false,
                    on_click: Box::new(close),
                },
                ok: GroupButtonSpec {
                    id: "confirm-commit-to-default-branch-ok",
                    label: crate::tr("Commit").into(),
                    disabled: false,
                    on_click: Box::new(move |_, cx| {
                        Dispatcher::close_popup(cx);
                        // the unknown co-authors prompt still follows
                        if unknown.is_empty() {
                            Dispatcher::commit_with(
                                repo,
                                summary.clone(),
                                description.clone(),
                                checks.clone(),
                                cx,
                            );
                        } else {
                            Dispatcher::show_popup(
                                Popup::UnknownAuthors {
                                    repo,
                                    usernames: unknown.clone(),
                                    summary: summary.clone(),
                                    description: description.clone(),
                                    checks: checks.clone(),
                                },
                                cx,
                            );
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
