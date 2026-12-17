//! GHD `ui/unknown-authors/unknown-authors-dialog.tsx`: co-author handles
//! that could not be resolved before committing.

use corvene_core::Dispatcher;
use corvene_core::commit_checks::CommitChecks;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::context_menu::mac_or;
use crate::dialog::{DialogKind, GroupButtonSpec, OkCancelButtonGroup, dialog_with_kind};
use crate::theme::mono_font;
use crate::theme::sizes::*;

const MAX_AUTHORS_TO_LIST: usize = 10;

pub struct UnknownAuthorsDialog {
    repo: u64,
    usernames: Vec<String>,
    summary: String,
    description: String,
    checks: CommitChecks,
}

impl UnknownAuthorsDialog {
    pub fn new(
        repo: u64,
        usernames: Vec<String>,
        summary: String,
        description: String,
        checks: CommitChecks,
    ) -> Self {
        Self {
            repo,
            usernames,
            summary,
            description,
            checks,
        }
    }
}

impl Render for UnknownAuthorsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let content = if self.usernames.len() > MAX_AUTHORS_TO_LIST {
            div().child(crate::tr_format!(
                "{} users weren't found and won't be added as co-authors of this commit. Are \
                 you sure you want to commit?",
                "有 {0} 个用户未找到，因此不会作为此提交的共同作者添加。确定要提交吗？",
                self.usernames.len()
            ))
        } else {
            div()
                .flex()
                .flex_col()
                .gap(SPACING())
                .child(crate::tr(
                    "These users weren't found and won't be added as co-authors of this commit. \
                     Are you sure you want to commit?",
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .pl(SPACING_DOUBLE())
                        .font_family(mono_font())
                        .children(self.usernames.iter().map(|u| format!("• @{u}"))),
                )
        };
        let (repo, summary, description) =
            (self.repo, self.summary.clone(), self.description.clone());
        let checks = self.checks.clone();
        dialog_with_kind(
            "unknown-authors",
            DialogKind::Warning,
            mac_or("Unknown Co-Authors", "Unknown co-authors"),
            content,
            OkCancelButtonGroup {
                destructive: true,
                cancel: GroupButtonSpec {
                    id: "unknown-authors-cancel",
                    label: crate::tr("Cancel").into(),
                    disabled: false,
                    on_click: Box::new(close),
                },
                ok: GroupButtonSpec {
                    id: "unknown-authors-ok",
                    label: mac_or("Commit Anyway", "Commit anyway").into(),
                    disabled: false,
                    on_click: Box::new(move |_, cx| {
                        Dispatcher::close_popup(cx);
                        Dispatcher::commit_with(
                            repo,
                            summary.clone(),
                            description.clone(),
                            checks.clone(),
                            cx,
                        );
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
