//! Error / InstallGit / CLIInstalled (GHD `ui/cli-installed/cli-installed.tsx`)
//! dialogs: static content, one or two buttons.
//!
//! The error dialog is GHD's `AppError` (`ui/app-error.tsx`): an error-type
//! dialog whose content is the description GHD has for the failure
//! (`getDescriptionForError`), else git's raw output in monospace in a 750 px
//! dialog (`#app-error.raw-git-error`).
//!
//! Deviation: the error dialog can have a "Copy" button (its text cannot be
//! selected), `413-error-dialog-copy`.
//! Deviation (`265-remove-stale-index-lock`): an error caused by a left-over
//! `index.lock` offers "Remove Lock File".
//! Deviation (`415-git-error-dialog`): a failed git command leads with a
//! sentence, then shows the command, its exit code and its output in a box.

use corvene_core::{AppState, Dispatcher, Popup};
use corvene_git::{GitErrorDetails, GitFailure, KnownGitError};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::context_menu::mac_or;
use crate::dialog::{
    DialogButton, DialogKind, GroupButtonSpec, OkCancelButtonGroup, dialog, dialog_with_kind,
};
use crate::icons::{Octicon, octicon};
use crate::scrollbar::ScrollbarExt;
use crate::theme::sizes::*;
use crate::theme::{ActiveGhdTheme, mono_font};

/// What a button of `CLIInstalled` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliInstalledAction {
    /// `onDismissed`
    Dismiss,
}

/// What GHD `CLIInstalled` (`ui/cli-installed/cli-installed.tsx`) shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliInstalledContent {
    pub title: String,
    /// "The command line tool has been installed at <path>.": the text
    /// before the bold path, the path and the text after it.
    pub text: (String, String, String),
    /// The footer's buttons (`DefaultDialogFooter`): label and what each
    /// does.
    pub buttons: Vec<(String, CliInstalledAction)>,
}

/// GHD `CLIInstalled` for the linked `path` (`InstalledCLIPath`).
pub fn cli_installed(path: &std::path::Path) -> CliInstalledContent {
    CliInstalledContent {
        title: mac_or("Command Line Tool Installed", "Command line tool installed").into(),
        text: (
            crate::tr("The command line tool has been installed at ").into(),
            path.display().to_string(),
            ".".into(),
        ),
        buttons: vec![(crate::tr("Ok").into(), CliInstalledAction::Dismiss)],
    }
}

pub struct SimpleDialog {
    popup: Popup,
    /// `415-git-error-dialog`: git's raw output is shown; starts collapsed
    /// when the dialog could pull details out of it.
    show_output: Option<bool>,
}

impl SimpleDialog {
    pub fn new(popup: Popup) -> Self {
        Self {
            popup,
            show_output: None,
        }
    }
}

impl Render for SimpleDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        match &self.popup {
            Popup::InstallGit { reason } => dialog(
                "dialog-install-git",
                crate::tr("Unable to locate Git"),
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACING())
                    .child(crate::tr_format!(
                        "Corvene was unable to find a usable Git on your system ({reason}).",
                        "Corvene 在系统中找不到可用的 Git（{reason}）。"
                    ))
                    .child(mac_or(
                        "Install the Xcode Command Line Tools (xcode-select --install) or run \
                         `brew install git`, then click Retry.",
                        "Install Git with your distribution's package manager, then click Retry.",
                    )),
                OkCancelButtonGroup {
                    destructive: false,
                    cancel: GroupButtonSpec {
                        id: "install-git-cancel",
                        label: crate::tr("Cancel").into(),
                        disabled: false,
                        on_click: Box::new(close),
                    },
                    ok: GroupButtonSpec {
                        id: "install-git-retry",
                        label: crate::tr("Retry").into(),
                        disabled: false,
                        on_click: Box::new(|_, cx| {
                            Dispatcher::close_popup(cx);
                            Dispatcher::detect_git(cx);
                        }),
                    },
                }
                .into_buttons(),
                close,
                window,
                cx,
            )
            .into_any_element(),
            Popup::Error {
                title,
                message,
                git,
            } => {
                let (copy, structured, settings_menu) = {
                    let s = AppState::global(cx).read(cx);
                    (
                        s.flags.bool(corvene_core::flags::ids::ERROR_DIALOG_COPY),
                        s.flags.bool(corvene_core::flags::ids::GIT_ERROR_DIALOG),
                        if cfg!(target_os = "macos") {
                            crate::tr_format!("{} > Settings.", "{} › 设置。", s.product_name())
                        } else {
                            crate::tr("File > Options.").to_string()
                        },
                    )
                };
                // GHD `ConfigLockFileExists` (Settings › Git, Configure Git):
                // the lock file, with a link that deletes it
                let config_lock = git
                    .as_ref()
                    .filter(|g| g.known == Some(KnownGitError::ConfigLockFileAlreadyExists))
                    .and_then(|g| {
                        let base = AppState::global(cx)
                            .read(cx)
                            .selected_repository()
                            .map(|r| r.path.clone())
                            .unwrap_or_default();
                        corvene_git::parse_config_lock_file_path_from_error(&g.output, &base)
                    });
                let body = match (config_lock, git) {
                    (Some(lock), _) => config_lock_file_exists(lock, cx),
                    (None, Some(git)) if structured => {
                        let details = git.details();
                        let show_output = self.show_output.unwrap_or(details.is_empty());
                        let toggle = cx.listener(move |this: &mut Self, _: &ClickEvent, _, cx| {
                            this.show_output = Some(!show_output);
                            cx.notify();
                        });
                        structured_git_error(
                            message,
                            git,
                            &details,
                            show_output,
                            toggle,
                            &settings_menu,
                            cx,
                        )
                    }
                    (None, Some(git)) => ghd_git_error(message, git, &settings_menu),
                    (None, None) => div().child(message.clone()).into_any_element(),
                };
                let mut buttons = Vec::new();
                if copy {
                    let text = match git {
                        Some(git) if message.is_empty() => {
                            format!("{title}\n\n{}", git.summary())
                        }
                        Some(git) => format!("{title}\n\n{message}\n\n{}", git.summary()),
                        None => format!("{title}\n\n{message}"),
                    };
                    buttons.push(DialogButton {
                        id: "error-copy",
                        label: crate::tr("Copy").into(),
                        primary: false,
                        disabled: false,
                        on_click: Box::new(move |_, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                        }),
                    });
                }
                buttons.push(DialogButton {
                    id: "error-close",
                    label: crate::tr("Close").into(),
                    primary: true,
                    disabled: false,
                    on_click: Box::new(close),
                });
                // `raw-git-error`: the wide dialog whenever git's output shows
                let wide = git
                    .as_ref()
                    .is_some_and(|git| structured || git.description(&settings_menu).is_none());
                dialog_with_kind(
                    if wide {
                        "dialog-git-error"
                    } else {
                        "dialog-error"
                    },
                    DialogKind::Error,
                    title.clone(),
                    body,
                    buttons,
                    close,
                    window,
                    cx,
                )
                .into_any_element()
            }
            // Corvene (`265-remove-stale-index-lock`): GHD shows the plain error
            Popup::IndexLockExists {
                title,
                message,
                lock,
            } => {
                let lock = lock.clone();
                dialog(
                    "dialog-index-lock",
                    title.clone(),
                    div()
                        .flex()
                        .flex_col()
                        .gap(SPACING())
                        .child(message.clone())
                        .child(crate::tr(
                            "If no other Git program is working on this repository, a Git \
                             process that crashed left the lock file behind. Removing it lets \
                             Git continue; Corvene first checks that no Git process is running \
                             in the repository.",
                        )),
                    vec![
                        DialogButton {
                            id: "index-lock-close",
                            label: crate::tr("Close").into(),
                            primary: false,
                            disabled: false,
                            on_click: Box::new(close),
                        },
                        DialogButton {
                            id: "index-lock-remove",
                            label: crate::tr("Remove Lock File").into(),
                            primary: true,
                            disabled: false,
                            on_click: Box::new(move |_, cx| {
                                Dispatcher::remove_index_lock(lock.clone(), cx)
                            }),
                        },
                    ],
                    close,
                    window,
                    cx,
                )
                .into_any_element()
            }
            Popup::CLIInstalled { path } => {
                let CliInstalledContent {
                    title,
                    text: (lead, path, tail),
                    buttons,
                } = cli_installed(path);
                dialog(
                    "cli-installed",
                    title,
                    crate::widgets::paragraph(vec![
                        lead.into(),
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(path)
                            .into_any_element()
                            .into(),
                        tail.into(),
                    ]),
                    buttons
                        .into_iter()
                        .map(|(label, CliInstalledAction::Dismiss)| DialogButton {
                            id: "cli-installed-ok",
                            label: label.into(),
                            primary: true,
                            disabled: false,
                            on_click: Box::new(close),
                        })
                        .collect(),
                    close,
                    window,
                    cx,
                )
                .into_any_element()
            }
            _ => div().into_any_element(),
        }
    }
}

/// GHD `ConfigLockFileExists` (`ui/lib/config-lock-file-exists.tsx`): the
/// existing lock file and a "delete the lock file" link
/// (`Dispatcher::delete_config_lock_file`, `onDeleteLockFile`).
///
/// Deviation: GHD shows it inside Settings › Git and Configure Git, which
/// stay open; Corvene's Settings and Welcome are gone by the time the save
/// fails, so it shows in the save's error dialog.
fn config_lock_file_exists(lock: std::path::PathBuf, cx: &App) -> AnyElement {
    let path = lock.display().to_string();
    div()
        .flex()
        .flex_col()
        .gap(SPACING())
        .child(crate::widgets::paragraph(vec![
            crate::tr("Failed to update Git configuration file. A lock file already exists at ").into(),
            crate::widgets::code_ref(path, cx).into_any_element().into(),
            ".".into(),
        ]))
        .child(crate::widgets::paragraph(vec![
            crate::tr("This can happen if another tool is currently modifying the Git configuration or if \
             a Git process has terminated earlier without cleaning up the lock file. Do you want \
             to ")
            .into(),
            crate::widgets::link_button("config-lock-delete", crate::tr("delete the lock file"), cx)
                .on_click(move |_, _, cx| Dispatcher::delete_config_lock_file(lock.clone(), cx))
                .into_any_element()
                .into(),
            crate::tr(" and try again?").into(),
        ]))
        .into_any_element()
}

/// Translate known Git explanations only. Leave stderr, paths and the
/// fallback first error line verbatim, including when they match a label.
fn git_explanation(git: &GitFailure, settings_menu: &str, structured: bool) -> Option<String> {
    let text = if structured {
        git.lead(settings_menu)
    } else {
        git.description(settings_menu)
    }?;
    if !corvene_core::i18n::chinese() {
        return Some(text);
    }
    if git.known.is_some_and(|known| known.is_auth_failure())
        && git.description(settings_menu).as_ref() == Some(&text)
    {
        return Some(format!(
            "认证失败。请检查以下项目。\n\n- 检查登录状态，或退出后重新登录以刷新令牌。可前往 {settings_menu}\n- 确认你有访问仓库的权限，并检查仓库是否已归档。\n- 如果使用 SSH，请检查密钥是否已添加到 ssh-agent 并关联到账号，以及主机密钥验证是否通过。\n- 使用用户名和密码时，托管服务可能要求改用个人访问令牌。"
        ));
    }
    if git.known.is_some() || corvene_git::environment_error(&git.output).is_some() {
        return Some(crate::tr(&text).to_owned());
    }
    Some(text)
}

/// GHD's `AppError` content for a failed git command: the lead (Corvene's
/// explanation, else GHD's description) as a paragraph; git's output in
/// monospace when GHD has no description for it (`isRawGitError`).
fn ghd_git_error(lead: &str, git: &GitFailure, settings_menu: &str) -> AnyElement {
    let description = git_explanation(git, settings_menu, false);
    let raw = description.is_none();
    let lead = if lead.is_empty() {
        description
    } else {
        Some(lead.to_string())
    };
    div()
        .id("git-error-ghd")
        // `#app-error .dialog-content { max-height: 400px }`
        .max_h(zpx(400.))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(SPACING())
        .children(lead.map(|lead| div().child(lead)))
        .when(raw, |d| {
            d.child(
                div()
                    .font_family(mono_font())
                    .child(git.output.trim_end().to_string()),
            )
        })
        .with_scrollbar()
        .into_any_element()
}

/// `415-git-error-dialog`: a lead sentence, what git named (file lists, the
/// server's words, hints, a path), then a box with the command and exit code
/// over git's output (collapsed while details stand in for it).
#[allow(clippy::too_many_arguments)]
fn structured_git_error(
    lead: &str,
    git: &GitFailure,
    details: &GitErrorDetails,
    show_output: bool,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    settings_menu: &str,
    cx: &App,
) -> AnyElement {
    let t = cx.ghd();
    let lead = if lead.is_empty() {
        git_explanation(git, settings_menu, true)
    } else {
        Some(lead.to_string())
    };
    let exit = match git.exit_code {
        Some(code) => crate::tr_format!("exit code {code}", "退出码 {code}"),
        None => crate::tr("killed by a signal").to_string(),
    };
    let label = |text: &'static str| {
        div()
            .text_size(FONT_SIZE_SM())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.text_secondary)
            .child(text)
    };
    // `.ref-component`-style rows: monospace paths on the alt background
    let path_list = |id: &'static str, paths: Vec<String>| {
        div()
            .id(id)
            .max_h(zpx(160.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .rounded(BORDER_RADIUS())
            .border_1()
            .border_color(t.box_border)
            .bg(t.box_alt_background)
            .py(SPACING_HALF())
            .children(paths.into_iter().map(|path| {
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(SPACING_HALF())
                    .px(SPACING())
                    .h(zpx(22.))
                    .child(
                        octicon(Octicon::File, t.text_secondary)
                            .size(zpx(16.))
                            .flex_none(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(mono_font())
                            .text_size(FONT_SIZE_SM())
                            .child(path),
                    )
            }))
            .with_scrollbar()
    };
    let mut body = div().flex().flex_col().gap(SPACING());
    if let Some(lead) = &lead {
        body = body.child(div().child(lead.clone()));
    }
    // the path or URL at fault, unless the lead already quotes it
    if let Some((label, value)) = details.subject.as_ref().filter(|(_, value)| {
        !lead
            .as_deref()
            .is_some_and(|lead| lead.contains(value.as_str()))
    }) {
        body = body.child(
            div()
                .flex()
                .flex_row()
                .items_baseline()
                .gap(SPACING_HALF())
                .child(
                    div()
                        .flex_none()
                        .text_color(t.text_secondary)
                        .child(format!("{label}:")),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(crate::widgets::code_ref(value.clone(), cx)),
                ),
        );
    }
    if let Some((what, files)) = &details.files {
        body = body
            .child(label(what))
            .child(path_list("git-error-files", files.clone()));
    }
    if !details.rejected.is_empty() {
        body = body.child(label(crate::tr("Rejected"))).child(
            div()
                .flex()
                .flex_col()
                .gap(zpx(2.))
                .children(details.rejected.iter().map(|(refs, reason)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_baseline()
                        .gap(SPACING_HALF())
                        .child(
                            div()
                                .flex_none()
                                .child(crate::widgets::code_ref(refs.clone(), cx)),
                        )
                        .when(!reason.is_empty(), |d| {
                            d.child(div().text_color(t.text_secondary).child(reason.clone()))
                        })
                })),
        );
    }
    if !details.remote.is_empty() {
        // what the server said, as a quote: a 2 px bar on the left
        body = body.child(label(crate::tr("The server said"))).child(
            div()
                .flex()
                .flex_col()
                .gap(zpx(2.))
                .pl(SPACING())
                .border_l_2()
                .border_color(t.box_border_contrast)
                .children(
                    details
                        .remote
                        .iter()
                        .map(|line| div().text_color(t.text_secondary).child(line.clone())),
                ),
        );
    }
    if !details.hints.is_empty() {
        body = body.child(
            div()
                .text_size(FONT_SIZE_SM())
                .text_color(t.text_secondary)
                .child(crate::tr_format!(
                    "Hint: {}",
                    "提示：{}",
                    details.hints.join(" ")
                )),
        );
    }
    let header = div()
        .flex()
        .flex_row()
        .items_baseline()
        .gap(SPACING())
        .px(SPACING())
        .py(SPACING_HALF())
        .when(show_output, |d| d.border_b_1().border_color(t.box_border))
        .text_size(FONT_SIZE_SM())
        .text_color(t.text_secondary)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(mono_font())
                .child(git.command.clone()),
        )
        .child(div().flex_none().child(exit))
        .child(
            crate::widgets::link_button(
                "git-error-toggle",
                if show_output {
                    crate::tr("Hide output")
                } else {
                    crate::tr("Show output")
                },
                cx,
            )
            .text_size(FONT_SIZE_SM())
            .on_click(toggle),
        );
    let output = div()
        .id("git-error-output")
        .max_h(zpx(260.))
        .overflow_y_scroll()
        .p(SPACING())
        .font_family(mono_font())
        .text_size(FONT_SIZE())
        .line_height(zpx(18.))
        .text_color(t.text)
        .child(if git.output.trim_end().is_empty() {
            crate::tr("(no output)").to_string()
        } else {
            git.output.trim_end().to_string()
        })
        .with_scrollbar();
    body.child(
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .rounded(BORDER_RADIUS())
            .border_1()
            .border_color(t.box_border)
            .bg(t.box_alt_background)
            .child(header)
            .when(show_output, |d| d.child(output)),
    )
    .into_any_element()
}
