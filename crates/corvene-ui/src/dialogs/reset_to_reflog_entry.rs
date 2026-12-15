//! Corvene `1216-recent-activity`: Recent Activity › Reset Current Branch
//! to Here…. GitHub Desktop has no reflog view; the closest dialog is
//! `ui/reset/warning-before-reset.tsx`, which warns before a mixed reset.
//! This one resets hard (the point is to get an earlier state back, files
//! included), so uncommitted changes are stashed on the branch first; on a
//! detached HEAD, where Desktop cannot stash, they have to be dealt with
//! first.

use corvene_core::Dispatcher;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::context_menu::mac_or;
use crate::dialog::{DialogKind, GroupButtonSpec, OkCancelButtonGroup, dialog_with_kind};
use crate::theme::sizes::*;

pub struct ResetToReflogEntryDialog {
    repo: u64,
    sha: String,
    branch: Option<String>,
    dirty: usize,
}

impl ResetToReflogEntryDialog {
    pub fn new(repo: u64, sha: String, branch: Option<String>, dirty: usize) -> Self {
        Self {
            repo,
            sha,
            branch,
            dirty,
        }
    }
}

impl Render for ResetToReflogEntryDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let (repo, sha) = (self.repo, self.sha.clone());
        let short = &self.sha[..self.sha.len().min(7)];
        let target = match &self.branch {
            Some(branch) => crate::tr_format!("{branch} now points", "{branch} 现在指向"),
            None => crate::tr("HEAD now points").to_string(),
        };
        let stash = self.dirty > 0 && self.branch.is_some();
        let blocked = self.dirty > 0 && self.branch.is_none();
        let changes = match self.dirty {
            1 => crate::tr("1 changed file").to_string(),
            n => crate::tr_format!("{n} changed files", "{n} 个变更文件"),
        };
        let mut body = div().flex().flex_col().gap(SPACING()).child(crate::tr_format!("The working tree will match commit {short}. The commit {target} at stays in \
             Recent Activity, so this can be undone the same way.", "工作区将与提交 {short} 一致。当前{target}指向的提交仍会保留在最近活动中，可用相同方式撤销。"
        ));
        if stash {
            body = body.child(crate::tr_format!(
                "Your {changes} will be stashed on {} first.",
                "你的{changes}将先贮藏在 {} 上。",
                self.branch.as_deref().unwrap_or_default()
            ));
        } else if blocked {
            body = body.child(crate::tr_format!(
                "You have {changes}. Commit or discard them first: changes can only be stashed \
                 on a branch.",
                "你有{changes}。请先提交或丢弃，只有位于分支上时才能贮藏更改。"
            ));
        }
        dialog_with_kind(
            "dialog-reset-to-reflog-entry",
            DialogKind::Warning,
            match &self.branch {
                Some(branch) => {
                    crate::tr_format!("Reset {branch} to {short}?", "将 {branch} 重置到 {short}？")
                }
                None => crate::tr_format!("Move HEAD to {short}?", "将 HEAD 移至 {short}？"),
            },
            body,
            OkCancelButtonGroup {
                destructive: !stash,
                cancel: GroupButtonSpec {
                    id: "reflog-reset-cancel",
                    label: crate::tr("Cancel").into(),
                    disabled: false,
                    on_click: Box::new(close),
                },
                ok: GroupButtonSpec {
                    id: "reflog-reset-ok",
                    label: if stash {
                        mac_or("Stash and Reset", "Stash and reset").into()
                    } else {
                        crate::tr("Reset").into()
                    },
                    disabled: blocked,
                    on_click: Box::new(move |_, cx| {
                        Dispatcher::reflog_reset(repo, sha.clone(), stash, cx);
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
