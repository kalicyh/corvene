//! Remote dialogs - GHD `ui/publish-repository/{publish,publish-repository}.tsx`,
//! `ui/push-needs-pull/push-needs-pull-warning.tsx`,
//! `ui/rebase/confirm-force-push.tsx`, `ui/generic-git-auth/generic-git-auth.tsx`
//! and `ui/lfs/initialize-lfs.tsx`.
//!
//! Deviation (flag `publish-team`): publishing to an organization offers an
//! optional Team picker (`GET /orgs/{org}/teams`) whose team is granted
//! access to the new repository; GHD's `publish-repository.tsx` has no team.
//! Newer Commits on Remote also offers "Pull and Push"
//! (`297-push-needs-pull-offers-pull`; GHD offers Fetch only).

use corvene_core::{Account, AppState, Dispatcher, RetryAction};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::context_menu::MenuItem;
use crate::context_menu::mac_or;
use crate::dialog::{
    DialogButton, DialogFrame, DialogKind, GroupButtonSpec, OkCancelButtonGroup, dialog,
    dialog_with_frame, dialog_with_kind, dialog_with_kind_framed,
};
use crate::icons::{Octicon, octicon};
use crate::tab_bar::{TabModel, tab_bar};
use crate::theme::ActiveGhdTheme;
use crate::theme::sizes::*;
use crate::widgets::{
    Inline, button, checkbox, code_ref, labeled, link_button, paragraph, password_text_box,
    primary_button, text_box,
};

/// GHD `sanitizedRepositoryName`: only `[A-Za-z0-9_.-]`, others become `-`.
pub fn sanitized_repository_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// `Publish`: GitHub.com / GitHub Enterprise tabs, name, description,
/// private checkbox, organisation. The name, description and private
/// checkbox are shared by both tabs; GHD keeps them per tab, so its
/// description prefill reaches only the tab it opens on
/// (`ui/publish-repository/publish.tsx`).
pub struct PublishRepositoryDialog {
    state: Entity<AppState>,
    repo: u64,
    tab: usize,
    name: Entity<InputState>,
    description: Entity<InputState>,
    private: bool,
    org: Option<String>,
    orgs: Vec<String>,
    orgs_loaded_for: Option<String>,
    /// `publish-team`: the picked team and the organization's teams.
    team: Option<(u64, String)>,
    teams: Vec<(u64, String)>,
    teams_loaded_for: Option<String>,
    /// Corvene (`527-multiple-accounts`): the tab's account to publish
    /// with, when it has several (`None`: the first).
    account_login: Option<String>,
}

impl PublishRepositoryDialog {
    pub fn new(
        state: Entity<AppState>,
        repo: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial = state
            .read(cx)
            .repository(repo)
            .map(|r| {
                r.alias.clone().unwrap_or_else(|| {
                    r.path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                })
            })
            .unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx));
        name.update(cx, |s, cx| s.set_value(initial, window, cx));
        let description = cx.new(|cx| InputState::new(window, cx));
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        cx.observe(&description, |_, _, cx| cx.notify()).detach();
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        // `componentDidMount`: prefill the description from the repository's
        // `description` file (`getGitDescription`)
        let handle = window.window_handle();
        let weak = cx.weak_entity();
        Dispatcher::git_description(
            repo,
            move |text, cx| {
                let Some(cx) = cx.gpui_app() else { return };
                // a text box keeps one line, as an HTML text input strips
                // line breaks from its value
                let text = text.replace(['\r', '\n'], "");
                if text.is_empty() {
                    return;
                }
                handle
                    .update(cx, |_, window, cx| {
                        weak.update(cx, |this, cx| {
                            // keeps text typed before the read finished (GHD
                            // puts back the tab's earlier settings)
                            if this.description.read(cx).value().is_empty() {
                                this.description
                                    .update(cx, |s, cx| s.set_value(text, window, cx));
                            }
                        })
                    })
                    .ok();
            },
            cx,
        );
        let has_dotcom = state.read(cx).accounts.iter().any(is_dotcom);
        let has_enterprise = state.read(cx).accounts.iter().any(|a| !is_dotcom(a));
        Self {
            state,
            repo,
            tab: if !has_dotcom && has_enterprise { 1 } else { 0 },
            name,
            description,
            private: true,
            org: None,
            orgs: Vec::new(),
            orgs_loaded_for: None,
            team: None,
            teams: Vec::new(),
            teams_loaded_for: None,
            account_login: None,
        }
    }

    /// `publish-team`: pick another organization (or none); its teams load
    /// on the next render.
    fn set_org(&mut self, org: Option<String>, cx: &mut Context<Self>) {
        if self.org != org {
            self.org = org;
            self.team = None;
            self.teams.clear();
            self.teams_loaded_for = None;
        }
        cx.notify();
    }

    /// `publish-team`: the teams of the picked organization.
    fn load_teams(&mut self, account: &Account, org: &str, cx: &mut Context<Self>) {
        if self.teams_loaded_for.as_deref() == Some(org) {
            return;
        }
        self.teams_loaded_for = Some(org.to_string());
        let Some(token) = corvene_platform::keychain::token(&account.host(), &account.login)
            .ok()
            .flatten()
        else {
            return;
        };
        let endpoint = corvene_github::Endpoint::from_api_base(&account.endpoint);
        let org = org.to_string();
        let task = cx.background_executor().spawn({
            let org = org.clone();
            async move {
                corvene_github::Client::new(endpoint, token)
                    .org_teams(&org)
                    .unwrap_or_default()
            }
        });
        cx.spawn(async move |this, cx| {
            let teams = task.await;
            this.update(cx, |this, cx| {
                if this.org.as_deref() == Some(org.as_str()) {
                    this.teams = teams;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn account(&self, cx: &App) -> Option<Account> {
        let accounts = self.tab_accounts(cx);
        self.account_login
            .as_deref()
            .and_then(|login| accounts.iter().find(|a| a.login == login))
            .or(accounts.first())
            .cloned()
    }

    /// The accounts of the current tab: the first only, unless an endpoint
    /// may have several (`527-multiple-accounts`).
    fn tab_accounts(&self, cx: &App) -> Vec<Account> {
        let dotcom = self.tab == 0;
        let s = self.state.read(cx);
        let accounts = s
            .accounts
            .iter()
            .filter(|a| is_dotcom(a) == dotcom)
            .cloned();
        if s.multiple_accounts() {
            accounts.collect()
        } else {
            accounts.take(1).collect()
        }
    }

    /// `fetchOrgs` for the account picked on the current tab.
    fn load_orgs(&mut self, account: &Account, cx: &mut Context<Self>) {
        if self.orgs_loaded_for.as_deref() == Some(account.key().as_str()) {
            return;
        }
        self.orgs_loaded_for = Some(account.key());
        let Some(token) = corvene_platform::keychain::token(&account.host(), &account.login)
            .ok()
            .flatten()
        else {
            return;
        };
        let endpoint = corvene_github::Endpoint::from_api_base(&account.endpoint);
        let task = cx.background_executor().spawn(async move {
            corvene_github::Client::new(endpoint, token)
                .user_orgs()
                .unwrap_or_default()
        });
        cx.spawn(async move |this, cx| {
            let orgs = task.await;
            this.update(cx, |this, cx| {
                this.orgs = orgs;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

fn is_dotcom(account: &Account) -> bool {
    account.host() == "github.com"
}

impl Render for PublishRepositoryDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let repo = self.repo;
        let account = self.account(cx);
        let teams_on = self
            .state
            .read(cx)
            .flags
            .bool(corvene_core::flags::ids::PUBLISH_TEAM);
        if let Some(account) = &account {
            self.load_orgs(&account.clone(), cx);
            if teams_on && let Some(org) = self.org.clone() {
                self.load_teams(&account.clone(), &org, cx);
            }
        }
        let t = cx.ghd();
        let publishing = self
            .state
            .read(cx)
            .repo_states
            .get(&repo)
            .is_some_and(|r| r.publishing);
        let raw_name = self.name.read(cx).value().to_string();
        let name = sanitized_repository_name(raw_name.trim());
        let description = self.description.read(cx).value().to_string();
        let tabs = tab_bar(
            vec![
                TabModel {
                    dot: false,
                    id: "publish-dotcom",
                    label: "GitHub.com".into(),
                    count: None,
                },
                TabModel {
                    dot: false,
                    id: "publish-enterprise",
                    label: "GitHub Enterprise".into(),
                    count: None,
                },
            ],
            self.tab,
            {
                let weak = cx.weak_entity();
                move |ix, _, cx| {
                    weak.update(cx, |this, cx| {
                        this.tab = ix;
                        this.org = None;
                        this.orgs.clear();
                        this.orgs_loaded_for = None;
                        this.account_login = None;
                        cx.notify();
                    })
                    .ok();
                }
            },
            cx,
        );
        let body: AnyElement = match &account {
            None => {
                // `renderSignInTab` (`CallToAction`)
                let enterprise = self.tab == 1;
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(SPACING())
                    .child(div().flex_1().child(if enterprise {
                        crate::tr("If you are using GitHub Enterprise at work, sign in to it to get access to your repositories.")
                    } else {
                        crate::tr("Sign in to your GitHub.com account to access your repositories.")
                    }))
                    .child(
                        primary_button("publish-sign-in", mac_or("Sign In", "Sign in"), false, cx).on_click(
                            move |_, _, cx| {
                                Dispatcher::show_popup(
                                    corvene_core::Popup::SignIn { enterprise },
                                    cx,
                                )
                            },
                        ),
                    )
                    .into_any_element()
            }
            Some(_) => {
                let private = self.private;
                let org_label = self
                    .org
                    .clone()
                    .unwrap_or_else(|| crate::tr("None").to_string());
                let orgs = self.orgs.clone();
                let team_label = self
                    .team
                    .as_ref()
                    .map(|(_, name)| name.clone())
                    .unwrap_or_else(|| crate::tr("None").to_string());
                let teams = if teams_on && self.org.is_some() {
                    self.teams.clone()
                } else {
                    Vec::new()
                };
                let weak = cx.weak_entity();
                // `527-multiple-accounts`: which of the tab's accounts
                let tab_accounts = self.tab_accounts(cx);
                let account_picker = (tab_accounts.len() > 1).then(|| {
                    let current = account.as_ref().map(|a| a.login.clone());
                    let weak = cx.weak_entity();
                    let label = |a: &Account| format!("@{}", a.login);
                    let selected = tab_accounts
                        .iter()
                        .position(|a| Some(&a.login) == current.as_ref());
                    let logins: Vec<String> =
                        tab_accounts.iter().map(|a| a.login.clone()).collect();
                    div()
                        .flex()
                        .flex_col()
                        .gap(SPACING_HALF())
                        .child(crate::tr("Account"))
                        .child(crate::widgets::select_button(
                            "publish-account",
                            current.map(|l| format!("@{l}")).unwrap_or_default(),
                            tab_accounts.iter().map(|a| label(a).into()).collect(),
                            selected,
                            false,
                            std::rc::Rc::new(move |ix, _, cx| {
                                let login = logins.get(ix).cloned();
                                weak.update(cx, |this, cx| {
                                    this.account_login = login;
                                    this.org = None;
                                    this.orgs.clear();
                                    this.orgs_loaded_for = None;
                                    cx.notify();
                                })
                                .ok();
                            }),
                            cx,
                        ))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACING())
                    .children(account_picker)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(SPACING_HALF())
                            .child(crate::tr("Name"))
                            .child(text_box("publish-name", &self.name, None, window, cx)),
                    )
                    .when(
                        !raw_name.trim().is_empty() && raw_name.trim() != name,
                        |d| {
                            // `.warning-helper-text`
                            d.child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(SPACING_HALF())
                                    .text_size(FONT_SIZE_SM())
                                    .text_color(t.text_secondary)
                                    .child(octicon(Octicon::Alert, t.dialog_warning))
                                    .child(crate::tr_format!(
                                        "Will be created as {name}",
                                        "将创建为 {name}"
                                    )),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(SPACING_HALF())
                            .child(crate::tr("Description"))
                            .child(text_box(
                                "publish-description",
                                &self.description,
                                None,
                                window,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .id("publish-private")
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(SPACING_HALF())
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.private = !this.private;
                                cx.notify();
                            }))
                            .child(checkbox("publish-private-box", private, false, cx))
                            .child(crate::tr("Keep this code private")),
                    )
                    .when(!orgs.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(SPACING_HALF())
                                .child(crate::tr("Organization"))
                                .child(
                                    button("publish-org", "", cx)
                                        .w_full()
                                        .justify_between()
                                        .child(org_label)
                                        .child(octicon(
                                            Octicon::TriangleDown,
                                            t.secondary_button_text,
                                        ))
                                        .on_click(move |ev: &ClickEvent, window, cx| {
                                            let mut items =
                                                vec![MenuItem::new(crate::tr("None"), {
                                                    let weak = weak.clone();
                                                    move |_, cx| {
                                                        weak.update(cx, |this, cx| {
                                                            this.set_org(None, cx)
                                                        })
                                                        .ok();
                                                    }
                                                })];
                                            for org in &orgs {
                                                let org = org.clone();
                                                let weak = weak.clone();
                                                items.push(MenuItem::new(
                                                    org.clone(),
                                                    move |_, cx| {
                                                        let org = org.clone();
                                                        weak.update(cx, |this, cx| {
                                                            this.set_org(Some(org), cx)
                                                        })
                                                        .ok();
                                                    },
                                                ));
                                            }
                                            let position = ev.mouse_position().unwrap_or_default();
                                            crate::native_menu::show_context_menu(
                                                items, position, window, cx,
                                            );
                                        }),
                                ),
                        )
                    })
                    .when(!teams.is_empty(), |d| {
                        let weak = cx.weak_entity();
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(SPACING_HALF())
                                .child(crate::tr("Team"))
                                .child(
                                    button("publish-team", "", cx)
                                        .w_full()
                                        .justify_between()
                                        .child(team_label)
                                        .child(octicon(
                                            Octicon::TriangleDown,
                                            t.secondary_button_text,
                                        ))
                                        .on_click(move |ev: &ClickEvent, window, cx| {
                                            let mut items =
                                                vec![MenuItem::new(crate::tr("None"), {
                                                    let weak = weak.clone();
                                                    move |_, cx| {
                                                        weak.update(cx, |this, cx| {
                                                            this.team = None;
                                                            cx.notify();
                                                        })
                                                        .ok();
                                                    }
                                                })];
                                            for team in &teams {
                                                let team = team.clone();
                                                let weak = weak.clone();
                                                items.push(MenuItem::new(
                                                    team.1.clone(),
                                                    move |_, cx| {
                                                        let team = team.clone();
                                                        weak.update(cx, |this, cx| {
                                                            this.team = Some(team);
                                                            cx.notify();
                                                        })
                                                        .ok();
                                                    },
                                                ));
                                            }
                                            let position = ev.mouse_position().unwrap_or_default();
                                            crate::native_menu::show_context_menu(
                                                items, position, window, cx,
                                            );
                                        }),
                                ),
                        )
                    })
                    .into_any_element()
            }
        };
        let content = div()
            .w(crate::theme::fit_width(450.))
            .mx(zpx(-20.))
            .mt(zpx(-20.))
            .flex()
            .flex_col()
            .child(tabs)
            .child(div().p(SPACING_DOUBLE()).child(body));
        let mut buttons = vec![DialogButton {
            id: "publish-cancel",
            label: crate::tr("Cancel").into(),
            primary: false,
            disabled: false,
            on_click: Box::new(close),
        }];
        if let Some(account) = account {
            let disabled = name.is_empty() || publishing;
            let org = self.org.clone();
            let team_id = self
                .team
                .as_ref()
                .filter(|_| teams_on && org.is_some())
                .map(|(id, _)| *id);
            let private = self.private;
            buttons.push(DialogButton {
                id: "publish-ok",
                label: if publishing {
                    crate::tr("Publishing…").into()
                } else {
                    mac_or("Publish Repository", "Publish repository").into()
                },
                primary: true,
                disabled,
                on_click: Box::new(move |_, cx| {
                    if disabled {
                        return;
                    }
                    Dispatcher::publish_repository(
                        repo,
                        name.clone(),
                        description.clone(),
                        private,
                        account.clone(),
                        org.clone(),
                        team_id,
                        cx,
                    );
                }),
            });
        }
        dialog(
            "dialog-publish-repository",
            mac_or("Publish Repository", "Publish repository"),
            content,
            buttons,
            close,
            window,
            cx,
        )
    }
}

// ---------------------------------------------------------------------------

/// `PushNeedsPullWarning`
pub struct PushNeedsPullDialog {
    repo: u64,
}

impl PushNeedsPullDialog {
    pub fn new(repo: u64) -> Self {
        Self { repo }
    }
}

impl Render for PushNeedsPullDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let repo = self.repo;
        let mut buttons = OkCancelButtonGroup {
            destructive: false,
            cancel: GroupButtonSpec {
                id: "needs-pull-cancel",
                label: crate::tr("Cancel").into(),
                disabled: false,
                on_click: Box::new(close),
            },
            ok: GroupButtonSpec {
                id: "needs-pull-fetch",
                label: crate::tr("Fetch").into(),
                disabled: false,
                on_click: Box::new(move |_, cx| {
                    Dispatcher::close_popup(cx);
                    Dispatcher::fetch(repo, false, cx);
                }),
            },
        }
        .into_buttons();
        // Corvene (`297-push-needs-pull-offers-pull`): next to Fetch
        if AppState::global(cx)
            .read(cx)
            .flags
            .bool(corvene_core::flags::ids::PUSH_NEEDS_PULL_OFFERS_PULL)
        {
            let at = buttons.iter().position(|b| b.primary).unwrap_or(0);
            buttons.insert(
                at,
                DialogButton {
                    id: "needs-pull-pull-and-push",
                    label: mac_or("Pull and Push", "Pull and push").into(),
                    primary: false,
                    disabled: false,
                    on_click: Box::new(move |_, cx| {
                        Dispatcher::close_popup(cx);
                        Dispatcher::pull_and_push(repo, cx);
                    }),
                },
            );
        }
        dialog_with_kind_framed(
            "dialog-push-needs-pull",
            DialogKind::Warning,
            mac_or("Newer Commits on Remote", "Newer commits on remote"),
            div().child(
                crate::tr("Corvene is unable to push commits to this branch because there are commits on the remote that are not present on your local branch. Fetch these new commits before pushing in order to reconcile them with your local commits."),
            ),
            buttons,
            // nothing focusable in the text: GHD focuses Fetch
            DialogFrame {
                focus_primary: true,
                ..Default::default()
            },
            close,
            window,
            cx,
        )
    }
}

// ---------------------------------------------------------------------------

/// `ConfirmForcePush`
pub struct ConfirmForcePushDialog {
    repo: u64,
    upstream: String,
    dont_ask_again: bool,
}

impl ConfirmForcePushDialog {
    pub fn new(repo: u64, upstream: String) -> Self {
        Self {
            repo,
            upstream,
            dont_ask_again: false,
        }
    }
}

impl Render for ConfirmForcePushDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let (repo, dont_ask) = (self.repo, self.dont_ask_again);
        let content = div()
            .flex()
            .flex_col()
            .gap(SPACING())
            .child(paragraph(vec![
                crate::tr("A force push will rewrite history on ").into(),
                code_ref(self.upstream.clone(), cx).into_any_element().into(),
                crate::tr(". Any collaborators working on this branch will need to reset their own local branch to match the history of the remote.").into(),
            ]))
            .child(
                div()
                    .id("force-push-dont-ask")
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(SPACING_HALF())
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.dont_ask_again = !this.dont_ask_again;
                        cx.notify();
                    }))
                    .child(checkbox("force-push-dont-ask-box", dont_ask, false, cx))
                    .child(crate::tr("Do not show this message again")),
            );
        dialog_with_kind(
            "dialog-confirm-force-push",
            DialogKind::Warning,
            crate::tr("Are you sure you want to force push?"),
            content,
            OkCancelButtonGroup {
                destructive: true,
                cancel: GroupButtonSpec {
                    id: "force-push-cancel",
                    label: crate::tr("Cancel").into(),
                    disabled: false,
                    on_click: Box::new(close),
                },
                ok: GroupButtonSpec {
                    id: "force-push-ok",
                    label: crate::tr("I'm sure").into(),
                    disabled: false,
                    on_click: Box::new(move |_, cx| {
                        if dont_ask {
                            Dispatcher::update_settings(cx, |s| s.confirm_force_push = false);
                        }
                        Dispatcher::close_popup(cx);
                        Dispatcher::push(repo, true, None, cx);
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

// ---------------------------------------------------------------------------

/// `GenericGitAuthentication`
pub struct GenericGitAuthDialog {
    repo: u64,
    remote_url: String,
    host: String,
    fixed_username: Option<String>,
    retry: RetryAction,
    username: Entity<InputState>,
    password: Entity<InputState>,
}

impl GenericGitAuthDialog {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        repo: u64,
        remote_url: String,
        host: String,
        username: Option<String>,
        retry: RetryAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let username_state = cx.new(|cx| InputState::new(window, cx));
        if let Some(u) = &username {
            username_state.update(cx, |s, cx| s.set_value(u.clone(), window, cx));
        }
        // GHD `PasswordTextBox` (`type="password"`)
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        cx.observe(&username_state, |_, _, cx| cx.notify()).detach();
        cx.observe(&password, |_, _, cx| cx.notify()).detach();
        // `Dialog.focusFirstSuitableChild`: the first input that is shown
        let first = if username.is_some() {
            &password
        } else {
            &username_state
        };
        let handle = first.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
        Self {
            repo,
            remote_url,
            host,
            fixed_username: username,
            retry,
            username: username_state,
            password,
        }
    }
}

impl Render for GenericGitAuthDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let username = self
            .fixed_username
            .clone()
            .unwrap_or_else(|| self.username.read(cx).value().trim().to_string());
        let password = self.password.read(cx).value().to_string();
        let disabled = username.is_empty() || password.is_empty();
        let (repo, host, retry) = (self.repo, self.host.clone(), self.retry.clone());
        // `dialog#generic-git-auth { width: 450px }` sizes the box
        let content = div()
            .flex()
            .flex_col()
            .gap(SPACING())
            .child({
                let mut parts: Vec<Inline> = vec![
                    crate::tr("We were unable to authenticate with ").into(),
                    code_ref(self.remote_url.clone(), cx).into_any_element().into(),
                ];
                match &self.fixed_username {
                    Some(u) => {
                        parts.push(crate::tr(". Please enter the password for the user ").into());
                        parts.push(code_ref(u.clone(), cx).into_any_element().into());
                        parts.push(crate::tr(" to try again.").into());
                    }
                    None => parts
                        .push(crate::tr(". Please enter your username and password to try again.").into()),
                }
                paragraph(parts)
            })
            .when(self.fixed_username.is_none(), |d| {
                d.child(labeled(
                    crate::tr("Username"),
                    text_box("auth-username", &self.username, None, window, cx),
                    cx,
                ))
            })
            .child(labeled(
                crate::tr("Password"),
                password_text_box("auth-password", &self.password, window, cx),
                cx,
            ))
            .child(
                paragraph(vec![
                    crate::tr("Depending on your repository's hosting service, you might need to use a Personal Access Token (PAT) as your password. Learn more about creating a PAT in the ").into(),
                    link_button("auth-docs", crate::tr("integration docs"), cx)
                        .on_click(|_, _, cx| {
                            Dispatcher::open_url(
                                "https://github.com/desktop/desktop/tree/development/docs/integrations",
                                cx,
                            )
                        })
                        .into_any_element()
                        .into(),
                    ".".into(),
                ]),
            );
        dialog(
            "dialog-generic-git-auth",
            mac_or("Authentication Failed", "Authentication failed"),
            content,
            OkCancelButtonGroup {
                destructive: false,
                cancel: GroupButtonSpec {
                    id: "auth-cancel",
                    label: crate::tr("Cancel").into(),
                    disabled: false,
                    on_click: Box::new(close),
                },
                ok: GroupButtonSpec {
                    id: "auth-save",
                    label: crate::tr("Save and Retry").into(),
                    disabled,
                    on_click: Box::new(move |_, cx| {
                        if disabled {
                            return;
                        }
                        Dispatcher::save_generic_credentials(
                            host.clone(),
                            username.clone(),
                            password.clone(),
                            repo,
                            retry.clone(),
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

// ---------------------------------------------------------------------------

/// `InitializeLFS`
pub struct InitializeLfsDialog {
    state: Entity<AppState>,
    repos: Vec<u64>,
}

impl InitializeLfsDialog {
    pub fn new(state: Entity<AppState>, repos: Vec<u64>) -> Self {
        Self { state, repos }
    }
}

impl Render for InitializeLfsDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.ghd();
        let close = |_: &mut Window, cx: &mut App| Dispatcher::close_popup(cx);
        let repos = self.repos.clone();
        let paths: Vec<String> = {
            let s = self.state.read(cx);
            repos
                .iter()
                .filter_map(|id| s.repository(*id))
                .map(|r| r.path.to_string_lossy().to_string())
                .collect()
        };
        let plural = repos.len() != 1;
        let content = div()
            .flex()
            .flex_col()
            .gap(SPACING())
            .child(paragraph(vec![
                if plural {
                    crate::tr("The repositories use ")
                } else {
                    crate::tr("This repository uses ")
                }
                .into(),
                link_button("lfs-link", "Git LFS", cx)
                    .on_click(|_, _, cx| Dispatcher::open_url("https://git-lfs.github.com/", cx))
                    .into_any_element()
                    .into(),
                crate::tr_format!(". To contribute to {}, Git LFS must first be initialized. Would you like to do so now?", "。参与 {} 的开发前必须初始化 Git LFS。要立即初始化吗？",
                    if plural { "them" } else { "it" }
                )
                .into(),
            ]))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(zpx(2.))
                    .font_family(crate::theme::mono_font())
                    .text_size(FONT_SIZE_SM())
                    .text_color(t.text_secondary)
                    .children(paths.into_iter().map(|p| div().truncate().child(p))),
            );
        dialog_with_frame(
            "dialog-initialize-lfs",
            crate::tr("Initialize Git LFS"),
            content,
            vec![
                DialogButton {
                    id: "lfs-not-now",
                    label: mac_or("Not Now", "Not now").into(),
                    primary: false,
                    disabled: false,
                    on_click: Box::new(close),
                },
                DialogButton {
                    id: "lfs-init",
                    label: crate::tr("Initialize Git LFS").into(),
                    primary: true,
                    disabled: false,
                    on_click: Box::new(move |_, cx| {
                        Dispatcher::close_popup(cx);
                        Dispatcher::install_lfs_hooks(repos.clone(), cx);
                    }),
                },
            ],
            // GHD's focus search skips the Git LFS link (no `tabindex`) and
            // lands on the submit button
            DialogFrame {
                focus_primary: true,
                ..Default::default()
            },
            close,
            window,
            cx,
        )
    }
}
