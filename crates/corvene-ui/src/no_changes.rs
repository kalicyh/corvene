//! `NoChanges` blankslate (`.changes-interstitial`): "No local changes" header
//! with the paper-stack illustration, then suggested-action groups.
//! `styles/ui/changes/_changes-interstitial.scss`, `ui/suggested-actions/*.scss`.
//!
//! Deviation (GHD `ui/changes/no-changes.tsx`): while the branch has an open
//! pull request a primary "View Pull Request" card leads the list (built in
//! `workspace.rs`, `725-no-changes-view-pull-request`); GHD shows no
//! remote action then.
//! Deviation (`726-restore-stash-suggestion`): with a stash on the branch the
//! first card is "Restore your stashed changes" with a primary Restore button
//! in place of GHD's "View your stashed changes" ([`primary_action`]).
//! Deviation (`1103-implicit-upstream-push-default`): a branch that
//! `push.default=current` pushes to a same-named remote branch gets the
//! Push / Pull cards instead of "Publish your branch".
//! Deviation (`771-blank-slate-pull-says-rebase`): the Pull card's button
//! says "Pull origin with rebase" when `pull.rebase` is set, like the
//! toolbar button (GHD `renderPullBranchAction` always says "Pull origin").
//! Deviation (`772-editor-picker-dropdown`): a ▾ beside "Open in <editor>"
//! lists the installed editors; picking one makes it the editor and opens
//! the repository in it.
//! Not built yet: GHD's Create / Preview Pull Request dropdown card for a
//! published branch, and the `Ref` styling of branch names in descriptions.

use corvene_core::{AppState, Branch, Dispatcher, Tip};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::theme::ActiveGhdTheme;
use crate::theme::sizes::*;
use crate::widgets::{button, kbd_group, primary_button};

pub struct SuggestedAction {
    pub id: &'static str,
    pub on_click: crate::widgets::ClickAction,
    pub title: SharedString,
    pub description: Option<SharedString>,
    /// `p.discoverability` text before the key caps, e.g. "Repository menu or".
    pub hint: SharedString,
    /// Key caps rendered as `kbd` elements, e.g. `["⌘", "⇧", "A"]`.
    pub keys: &'static [&'static str],
    pub button_label: SharedString,
    pub primary: bool,
    /// Corvene (`772-editor-picker-dropdown`): a ▾ beside the button opens
    /// these items.
    pub menu: Option<Vec<crate::context_menu::MenuItem>>,
}

/// GHD `NoChanges` primary group, `renderViewStashAction() ||
/// renderRemoteAction()`: the branch's stash once its files are loaded,
/// else publishing the repository or branch, pulling or pushing.
pub fn primary_action(state: &AppState, id: u64) -> Option<SuggestedAction> {
    let rs = state.repo_states.get(&id)?;
    let info = rs.info.as_ref()?;
    let Tip::Valid { branch } = &info.tip else {
        return None;
    };
    stash_action(state, id).or_else(|| remote_action(state, id, branch))
}

/// `renderViewStashAction`
fn stash_action(state: &AppState, id: u64) -> Option<SuggestedAction> {
    let rs = state.repo_states.get(&id)?;
    rs.stash.as_ref()?;
    // Corvene (`726-restore-stash-suggestion`): restore it from here instead
    if state
        .flags
        .bool(corvene_core::flags::ids::RESTORE_STASH_SUGGESTION)
    {
        return Some(SuggestedAction {
            id: "suggested-restore-stash",
            on_click: std::rc::Rc::new(move |_, cx| Dispatcher::pop_stash(id, cx)),
            title: crate::tr("Restore your stashed changes").into(),
            description: Some(
                crate::tr("This branch has stashed changes that you have not yet committed.")
                    .into(),
            ),
            hint: crate::tr(
                "When a stash exists, access it at the bottom of the Changes tab to the left.",
            )
            .into(),
            keys: &[],
            button_label: crate::tr("Restore").into(),
            primary: true,
            menu: None,
        });
    }
    let count = rs.stash_files.as_ref()?.len();
    Some(SuggestedAction {
        id: "suggested-view-stash",
        on_click: std::rc::Rc::new(move |_, cx| Dispatcher::toggle_stash_view(id, cx)),
        title: crate::tr("View your stashed changes").into(),
        description: Some(
            crate::tr_format!(
                "You have {count} {} in progress that you have not yet committed.",
                "你有 {count} 个尚未提交的{}。",
                if count == 1 { "change" } else { "changes" }
            )
            .into(),
        ),
        hint: crate::tr(
            "When a stash exists, access it at the bottom of the Changes tab to the left.",
        )
        .into(),
        keys: &[],
        button_label: crate::tr("View stash").into(),
        primary: true,
        menu: None,
    })
}

/// `renderRemoteAction`, less `renderCreatePullRequestAction`
fn remote_action(state: &AppState, id: u64, branch: &Branch) -> Option<SuggestedAction> {
    let rs = state.repo_states.get(&id)?;
    let info = rs.info.as_ref()?;
    let is_github = state.repository(id).is_some_and(|r| r.github.is_some());
    // `renderPublishRepositoryAction`
    if info.remotes.is_empty() {
        return Some(SuggestedAction {
            id: "suggested-publish-repository",
            on_click: std::rc::Rc::new(move |_, cx| Dispatcher::push_pull_action(id, cx)),
            title: crate::tr("Publish your repository to GitHub").into(),
            description: Some(
                crate::tr(
                    "This repository is currently only available on your local machine. By \
                 publishing it on GitHub you can share it, and collaborate with others.",
                )
                .into(),
            ),
            hint: crate::tr("Always available in the toolbar for local repositories or").into(),
            keys: &["⌘", "P"],
            button_label: crate::tr("Publish repository").into(),
            primary: true,
            menu: None,
        });
    }
    let remote = Dispatcher::current_remote_in(state, id)?.name;
    // Corvene (`1103-implicit-upstream-push-default`): the same-named branch
    // `push.default=current` pushes to stands in for a missing upstream
    let implicit =
        Dispatcher::implicit_upstream_in(state, id).filter(|_| branch.upstream.is_none());
    // `renderPublishBranchAction` (GHD's `aheadBehind` is null without an
    // upstream)
    if branch.upstream.is_none() && implicit.is_none() {
        return Some(SuggestedAction {
            id: "suggested-publish-branch",
            on_click: std::rc::Rc::new(move |_, cx| Dispatcher::push(id, false, None, cx)),
            title: crate::tr("Publish your branch").into(),
            description: Some(
                crate::tr_format!("The current branch ({}) hasn't been published to the remote yet. By \
                     publishing it {}you can share it, {}and collaborate with others.", "当前分支（{}）尚未发布到远程仓库。发布后，{}你可以分享此分支，{}并与他人协作。",
                    branch.name,
                    if is_github { "to GitHub " } else { "" },
                    if is_github {
                        "open a pull request, "
                    } else {
                        ""
                    },
                )
                .into(),
            ),
            hint: crate::tr("Always available in the toolbar or").into(),
            keys: &["⌘", "P"],
            button_label: crate::tr("Publish branch").into(),
            primary: true,
            menu: None,
        });
    }
    let ab = rs.ahead_behind.or_else(|| implicit.map(|(_, ab)| ab))?;
    // no action after a rebase: pulling would tangle the history
    if Dispatcher::force_push_state_in(state, id) == corvene_core::ForcePushState::Recommended {
        return None;
    }
    let host = if is_github {
        "GitHub"
    } else {
        crate::tr("the remote")
    };
    if ab.behind > 0 {
        let one = ab.behind == 1;
        return Some(SuggestedAction {
            id: "suggested-pull",
            on_click: std::rc::Rc::new(move |_, cx| Dispatcher::pull(id, cx)),
            title: crate::tr_format!(
                "Pull {} {} from the {remote} remote",
                "从 {remote} 远端拉取 {0} {1}",
                crate::format::format_count(ab.behind.into()),
                if one { "commit" } else { "commits" }
            )
            .into(),
            description: Some(
                format!(
                    "The current branch ({}) has {} on {host} that {} exist on your machine.",
                    branch.name,
                    if one { "a commit" } else { "commits" },
                    if one { "does not" } else { "do not" },
                )
                .into(),
            ),
            hint: crate::tr("Always available in the toolbar when there are remote changes or")
                .into(),
            keys: &["⌘", "⇧", "P"],
            // Corvene (`771-blank-slate-pull-says-rebase`): like the toolbar
            button_label: if rs.pull_with_rebase
                && state
                    .flags
                    .bool(corvene_core::flags::ids::BLANK_SLATE_PULL_SAYS_REBASE)
            {
                crate::tr_format!("Pull {remote} with rebase", "变基拉取 {remote}").into()
            } else {
                crate::tr_format!("Pull {remote}", "拉取 {remote}").into()
            },
            primary: true,
            menu: None,
        });
    }
    let tags = state.repository(id).map_or(0, |r| r.tags_to_push.len());
    if ab.ahead > 0 || tags > 0 {
        let mut kinds = Vec::new();
        let mut counts = Vec::new();
        if ab.ahead > 0 {
            kinds.push(crate::tr("commits"));
            counts.push(if ab.ahead == 1 {
                crate::tr("1 local commit").to_string()
            } else {
                crate::tr_format!(
                    "{} local commits",
                    "{0} 个本地提交",
                    crate::format::format_count(ab.ahead.into())
                )
            });
        }
        if tags > 0 {
            kinds.push(crate::tr("tags"));
            counts.push(if tags == 1 {
                crate::tr("1 tag").to_string()
            } else {
                crate::tr_format!(
                    "{} tags",
                    "{0} 个标签",
                    crate::format::format_count(tags as u64)
                )
            });
        }
        return Some(SuggestedAction {
            id: "suggested-push",
            on_click: std::rc::Rc::new(move |_, cx| Dispatcher::push(id, false, None, cx)),
            title: crate::tr_format!(
                "Push {} to the {remote} remote",
                "将{0}推送到 {remote} 远端",
                kinds.join(crate::tr(" and "))
            )
            .into(),
            description: Some(
                crate::tr_format!(
                    "You have {} waiting to be pushed to {host}.",
                    "你有 {0} 等待推送到 {host}。",
                    counts.join(crate::tr(" and "))
                )
                .into(),
            ),
            hint: if tags > 0 {
                crate::tr("Push pending tags from the toolbar or press")
            } else {
                crate::tr("Always available in the toolbar when there are local commits waiting to be pushed or")
            }.into(),
            keys: &["⌘", "P"],
            button_label: crate::tr_format!("Push {remote}", "推送 {remote}").into(),
            primary: true,
            menu: None,
        });
    }
    None
}

/// `.suggested-action`: base border, 20 px padding, row; primary variant tinted.
pub fn suggested_action_card(action: SuggestedAction, cx: &App) -> impl IntoElement {
    card(action, cx)
}

fn card(action: SuggestedAction, cx: &App) -> impl IntoElement {
    let t = cx.ghd();
    let (bg, border) = if action.primary {
        (
            t.primary_suggested_action_background,
            t.primary_suggested_action_border,
        )
    } else {
        (t.background, t.box_border)
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .p(SPACING_DOUBLE())
        .border_1()
        .border_color(border)
        .rounded(BORDER_RADIUS())
        .bg(bg)
        .child(
            // `.text-wrapper`
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .mr(SPACING_DOUBLE())
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(FONT_SIZE())
                        .line_height(zpx(18.))
                        .child(action.title),
                )
                .when_some(action.description, |d, desc| {
                    d.child(
                        div()
                            .text_size(FONT_SIZE())
                            .line_height(zpx(18.))
                            .mb(SPACING_HALF())
                            .child(desc),
                    )
                })
                .when(!action.hint.is_empty() || !action.keys.is_empty(), |d| {
                    d.child(
                        // `p.discoverability`
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(zpx(4.))
                            .text_size(FONT_SIZE())
                            .line_height(zpx(18.))
                            .text_color(t.text_secondary)
                            .child(action.hint)
                            .child(kbd_group(action.keys, cx)),
                    )
                }),
        )
        .child({
            let on_click = action.on_click.clone();
            if action.primary {
                primary_button(action.id, action.button_label, false, cx)
                    .on_click(move |_, window, cx| on_click(window, cx))
                    .into_any_element()
            } else {
                button(action.id, action.button_label, cx)
                    .on_click(move |_, window, cx| on_click(window, cx))
                    .into_any_element()
            }
        })
        .when_some(action.menu, |d, items| {
            let arrow = cx.ghd().secondary_button_text;
            d.child(
                button(SharedString::from(format!("{}-menu", action.id)), "", cx)
                    .ml(SPACING_HALF())
                    .px(SPACING_HALF())
                    .child(crate::icons::octicon(
                        crate::icons::Octicon::TriangleDown,
                        arrow,
                    ))
                    .on_click(move |ev: &ClickEvent, window, cx| {
                        let position = ev.mouse_position().unwrap_or_default();
                        crate::native_menu::show_context_menu(items.clone(), position, window, cx);
                    }),
            )
        })
}

pub fn no_changes(actions: Vec<SuggestedAction>, cx: &App) -> impl IntoElement {
    let t = cx.ghd();
    div()
        .id("no-changes")
        .size_full()
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_center()
        .p(zpx(40.))
        .bg(t.background)
        .child(
            // `.content`: full width, max 600 px, centred
            div()
                .w_full()
                .max_w(zpx(600.))
                .flex()
                .flex_col()
                .gap(SPACING())
                .child(
                    // `.interstitial-header`: text left, image bottom-aligned right
                    div()
                        .flex()
                        .flex_row()
                        .items_end()
                        .mb(SPACING())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .mr(SPACING_DOUBLE())
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(zpx(32.))
                                        // `h1` inherits `body`'s `line-height: 1.5`
                                        // (`styles/_globals.scss`)
                                        .line_height(if cfg!(target_os = "macos") {
                                            zpx(38.)
                                        } else {
                                            zpx(32. * 1.5)
                                        })
                                        .font_weight(FontWeight::LIGHT)
                                        .child(crate::tr("No local changes")),
                                )
                                .child(
                                    div()
                                        .text_size(FONT_SIZE())
                                        .line_height(zpx(18.))
                                        .text_color(t.text)
                                        .child(
                                            crate::tr("There are no uncommitted changes in this repository. Here are some friendly suggestions for what to do next."),
                                        ),
                                ),
                        )
                        .child(
                            // `.blankslate-image`: `flex: 0` leaves the
                            // 70 px `min-width`, `min-height` (73 px) wins
                            // over `height`
                            crate::widgets::blankslate_image("paper-stack.svg", cx)
                                .w(zpx(70.))
                                .h(zpx(73.))
                                .flex_none(),
                        ),
                )
                .children(actions.into_iter().map(|a| card(a, cx))),
        )
}

/// What GHD `MultipleSelection` (`ui/changes/multiple-selection.tsx`) shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultipleSelectionContent {
    /// The blank-slate image's alternative text (`Some("")`: decorative),
    /// `None` when there is no image.
    pub image_alt: Option<String>,
    /// The pane's text.
    pub text: String,
}

/// GHD `MultipleSelection` for `count` selected files.
pub fn multiple_selection_content(count: usize) -> MultipleSelectionContent {
    MultipleSelectionContent {
        image_alt: Some(String::new()),
        text: crate::tr_format!("{count} files selected", "已选择 {count} 个文件"),
    }
}

/// GHD `MultipleSelection` (`.panel.blankslate`): "N files selected", from
/// [`multiple_selection_content`] (the image is decorative, out of the
/// accessibility tree).
pub fn multiple_selection(count: usize, cx: &App) -> impl IntoElement {
    let t = cx.ghd();
    let MultipleSelectionContent { image_alt, text } = multiple_selection_content(count);
    div()
        .id("multiple-selection")
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(SPACING_DOUBLE())
        .bg(t.background)
        .text_color(t.text_secondary)
        .text_size(FONT_SIZE())
        .when(image_alt.is_some(), |d| {
            d.child(
                crate::widgets::blankslate_image("multiple-files-selected.svg", cx)
                    .w(zpx(200.))
                    .h(zpx(120.)),
            )
        })
        .child(text)
}
