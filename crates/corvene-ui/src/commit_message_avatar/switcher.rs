//! The row shows the resolved identity. The check mark follows the source:
//! an explicit profile may currently be identical to the inherited author.

use super::*;
use crate::widgets::{GhdTooltip, profile_avatar};
use corvene_core::commit_authors::{AuthorProfile, AuthorSelection};
use corvene_git::config::RepositoryAuthors;

impl CommitMessageAvatar {
    fn toggle_authors(&mut self, repo: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_some() {
            return self.close(cx);
        }
        if self.state.read(cx).selected != Some(repo) {
            return;
        }
        self.open = Some((repo, Menu::Authors));
        self.active_row = None;
        self.author_scroll = ScrollHandle::new();
        window.focus(&self.focus, cx);
        Dispatcher::load_commit_authors(repo, cx);
        cx.notify();
    }

    fn choose(&mut self, repo: u64, choice: AuthorSelection, cx: &mut Context<Self>) {
        self.close(cx);
        Dispatcher::switch_commit_author(repo, choice, cx);
    }

    pub(super) fn author_row(
        &self,
        model: Rc<Model>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.state.read(cx);
        let Some(rs) = state.repo_states.get(&model.repo) else {
            return div().into_any_element();
        };
        let repo = model.repo;
        let saving = rs.author_switch.saving;
        let disabled = saving || rs.committing || state.git.is_none();
        let open = self.open == Some((repo, Menu::Authors));
        let name = model
            .name
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| crate::tr("Unknown user"));
        let email = model.email.as_deref().unwrap_or_default();
        let label = state.author_label(name, email);
        let title = label.map_or_else(|| name.to_owned(), |label| format!("{name}  {label}"));
        let scope = if saving {
            crate::tr("Updating commit author…")
        } else if model.local {
            crate::tr("Local")
        } else {
            crate::tr("Global")
        };
        let tooltip = format!("{title} <{email}> · {scope}");
        let t = cx.ghd();
        let hover = t.box_hover_background;
        let bounds = self.avatar_bounds.clone();
        let arrow = if open {
            Octicon::ChevronUp
        } else {
            Octicon::ChevronDown
        };
        let avatar = div()
            .relative()
            .flex_none()
            .size(zpx(30.))
            .child(
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(profile_avatar(name, email, zpx(30.), cx))
            .when(model.warning != Warning::None, |d| {
                d.child(self.badge(&model, cx))
            });
        let row =
            div()
                .id("commit-author-line")
                .role(Role::Button)
                .aria_expanded(open)
                .aria_label(format!("{} · {tooltip}", crate::tr("Switch commit author")))
                .ghd_tooltip(tooltip)
                .flex()
                .w_full()
                .items_center()
                .gap(zpx(7.))
                .px(SPACING_HALF())
                .py(zpx(4.))
                .rounded(BORDER_RADIUS())
                .text_size(FONT_SIZE())
                .line_height(zpx(16.))
                // A second press on this row dismisses the menu on mouse down.
                // Do not reopen it on the subsequent click.
                .when(open, |d| d.bg(hover).cursor_pointer())
                .when(!disabled && !open, |d| {
                    d.cursor_pointer()
                        .control_focus(cx)
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_authors(repo, window, cx)
                        }))
                })
                .child(avatar)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(SPACING_HALF())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(t.text_secondary)
                                        .child(StyledText::new(title).with_highlights([(
                                            0..name.len(),
                                            HighlightStyle {
                                                font_weight: Some(FontWeight::SEMIBOLD),
                                                color: Some(t.text),
                                                ..Default::default()
                                            },
                                        )])),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .gap(zpx(2.))
                                        .text_size(FONT_SIZE_SM())
                                        .text_color(t.link)
                                        .child(scope)
                                        .child(octicon(arrow, t.link).size(zpx(13.))),
                                ),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(FONT_SIZE_SM())
                                .text_color(t.text_secondary)
                                .child(
                                    if email.is_empty() {
                                        crate::tr("No email configured")
                                    } else {
                                        email
                                    }
                                    .to_owned(),
                                ),
                        ),
                );
        let mut view = div()
            .relative()
            .w_full()
            .flex_none()
            .mb(SPACING_HALF())
            .child(row);
        if open {
            view = view.child(self.authors_menu(&model, window, cx));
        } else if self.open.is_some() {
            view = view.child(self.popover(model, window, cx));
        }
        view.into_any_element()
    }

    fn authors_menu(&self, model: &Model, window: &Window, cx: &Context<Self>) -> AnyElement {
        let t = cx.ghd();
        let state = self.state.read(cx);
        let repo = model.repo;
        let name = state.repository(repo).map(|r| r.name()).unwrap_or_default();
        let switch = &state.repo_states[&repo].author_switch;
        let anchor = self.avatar_bounds.get();
        let available = (anchor.top() - crate::theme::page_top() - zpx(100.))
            .min(window.viewport_size().height - zpx(110.));
        let mut menu = crate::popover::popover_component(cx)
            .id("commit-author-menu")
            .track_focus(&self.focus)
            .occlude()
            .w(zpx(386.).min(window.viewport_size().width - zpx(24.)))
            .p(SPACING_HALF())
            .text_size(FONT_SIZE())
            .line_height(zpx(16.))
            .on_action(cx.listener(|this, _: &crate::actions::CloseFoldout, _, cx| this.close(cx)))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.close(cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(SPACING())
                    .py(SPACING_HALF())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::tr("Switch commit author"))
                    .child(
                        div()
                            .id("author-close")
                            .control_focus(cx)
                            .cursor_pointer()
                            .icon_button_label(crate::tr("Close"))
                            .child(octicon(Octicon::X, t.text_secondary))
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    ),
            );
        let warning = match model.warning {
            Warning::None => None,
            Warning::Misattribution => Some(crate::tr("This commit will be misattributed")),
            Warning::DisallowedEmail => Some(crate::tr("This email address is disallowed")),
        };
        if let Some(message) = warning {
            menu = menu.child(
                div().px(SPACING()).py(SPACING_HALF()).child(
                    link_button("author-warning", message, cx)
                        .on_click(cx.listener(|this, _, window, cx| this.toggle(window, cx))),
                ),
            );
        }
        if let Some(config) = &switch.config {
            let mut profiles = state
                .identities
                .author_profiles(&state.settings.commit_authors, state.gitea_authors());
            if config.effective.local
                && checked_row(config, &profiles).is_none()
                && let (Some(name), Some(email)) = (&config.local.name, &config.local.email)
            {
                profiles.push(AuthorProfile {
                    label: crate::tr("Repository override").to_owned(),
                    author: corvene_core::GitAuthor {
                        name: name.clone(),
                        email: email.clone(),
                    },
                });
            }
            let inherited = &config.inherited;
            let global = &state.identities.global;
            let from_rule = inherited.name != global.name || inherited.email != global.email;
            let source = if from_rule {
                crate::tr("Git rule")
            } else {
                crate::tr("Global default")
            };
            let inherited_name = inherited.name.as_deref().unwrap_or_default();
            let inherited_email = inherited.email.as_deref().unwrap_or_default();
            let summary = profiles
                .iter()
                .find(|p| p.matches(inherited_name, inherited_email))
                .map(|p| p.label.as_str())
                .filter(|label| *label != source)
                .unwrap_or(inherited_name);
            let detail = if summary.is_empty() {
                crate::tr("No commit author configured (user.name / user.email)").to_owned()
            } else {
                format!("{summary} · {source}")
            };
            let checked = checked_row(config, &profiles);
            let mut rows = div()
                .id("commit-author-choices")
                .role(Role::RadioGroup)
                .overflow_y_scroll()
                .track_scroll(&self.author_scroll)
                .max_h(
                    (available - if warning.is_some() { zpx(30.) } else { zpx(0.) })
                        .clamp(zpx(100.), zpx(338.)),
                )
                .child(self.author_option(
                    repo,
                    0,
                    checked,
                    None,
                    (&detail, &format!("{inherited_name} <{inherited_email}>")),
                    cx,
                ))
                .child(
                    div()
                        .mx(SPACING())
                        .mt(SPACING_HALF())
                        .py(zpx(7.))
                        .border_t_1()
                        .border_color(t.box_border)
                        .text_size(FONT_SIZE_SM())
                        .text_color(t.text_secondary)
                        .truncate()
                        .child(crate::tr_format!(
                            "Set an author for {name}",
                            "为 {name} 单独设置"
                        )),
                );
            let mut incomplete = state
                .gitea_authors()
                .filter(|a| a.needs_email(&state.settings.commit_authors))
                .peekable();
            if profiles.is_empty() && incomplete.peek().is_none() {
                rows = rows.child(
                    div()
                        .px(SPACING())
                        .pb(SPACING())
                        .child(crate::tr("Add an author in Settings to get started.")),
                );
            }
            for (i, p) in profiles.iter().enumerate() {
                let tooltip = format!("{} · {} <{}>", p.label, p.author.name, p.author.email);
                rows = rows.child(self.author_option(
                    repo,
                    i + 1,
                    checked,
                    Some(p),
                    (&p.author.email, &tooltip),
                    cx,
                ));
            }
            for author in incomplete {
                rows = rows.child(
                    div()
                        .px(SPACING())
                        .py(SPACING_HALF())
                        .text_color(t.text_secondary)
                        .truncate()
                        .child(format!(
                            "{} · {}",
                            author.account.title(),
                            crate::tr("No email provided by the account")
                        )),
                );
            }
            menu =
                menu.child(rows)
                    .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                        let count = profiles.len() + 1;
                        let active = this.active_row.or(checked).unwrap_or(0).min(count - 1);
                        match ev.keystroke.key.as_str() {
                            "up" | "down" => {
                                let delta = if ev.keystroke.key == "down" { 1 } else { -1 };
                                let next = crate::filter_list::wrap_step(active, delta, count);
                                this.active_row = Some(next);
                                this.author_scroll.scroll_to_item(if next == 0 {
                                    0
                                } else {
                                    next + 1
                                });
                            }
                            "enter" | "space" if this.active_row.is_some() || checked.is_some() => {
                                let action = if active == 0 {
                                    AuthorSelection::Inherit
                                } else {
                                    AuthorSelection::Profile(profiles[active - 1].author.clone())
                                };
                                this.choose(repo, action, cx);
                            }
                            "escape" => this.close(cx),
                            _ => return,
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }));
        } else {
            menu = menu.child(div().p(SPACING()).child(if switch.reading {
                crate::tr("Reading Git identities…")
            } else {
                crate::tr("Could not read the repository's Git config")
            }));
        }
        menu = menu.child(
            div()
                .flex()
                .flex_wrap()
                .justify_between()
                .gap(SPACING())
                .mx(SPACING())
                .mt(SPACING_HALF())
                .pt(zpx(8.))
                .pb(SPACING_HALF())
                .border_t_1()
                .border_color(t.box_border)
                .child(
                    link_button("author-manage", crate::tr("Manage authors…"), cx).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.close(cx);
                            Dispatcher::open_preferences(PreferencesTab::GitIdentities, cx);
                        }),
                    ),
                )
                .when(switch.can_undo() && switch.config.is_some(), |d| {
                    d.child(
                        link_button("author-undo", crate::tr("Undo switch"), cx).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.choose(repo, AuthorSelection::Undo, cx)
                            }),
                        ),
                    )
                })
                .child(
                    link_button("author-repo-settings", crate::tr("Repository settings"), cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_repository_settings(repo, cx)
                        })),
                ),
        );
        crate::popover::balloon_popover_above(anchor, menu, cx)
            .with_priority(26)
            .into_any_element()
    }

    fn author_option(
        &self,
        repo: u64,
        index: usize,
        checked: Option<usize>,
        profile: Option<&AuthorProfile>,
        (detail, tooltip): (&str, &str),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = cx.ghd();
        let selected = checked == Some(index);
        let active = self.active_row == Some(index);
        let hover = t.box_hover_background;
        let (avatar, title, choice) = if let Some(p) = profile {
            (
                profile_avatar(&p.author.name, &p.author.email, zpx(30.), cx),
                p.label.clone(),
                AuthorSelection::Profile(p.author.clone()),
            )
        } else {
            (
                div()
                    .size(zpx(30.))
                    .flex_none()
                    .rounded_full()
                    .bg(t.box_alt_background)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(octicon(Octicon::Globe, t.link))
                    .into_any_element(),
                crate::tr("Follow global").to_owned(),
                AuthorSelection::Inherit,
            )
        };
        div()
            .id(("commit-author-option", index))
            .role(Role::RadioButton)
            .aria_label(format!("{title} · {tooltip}"))
            .aria_toggled(if selected {
                Toggled::True
            } else {
                Toggled::False
            })
            .ghd_tooltip(tooltip.to_owned())
            .cursor_pointer()
            .control_focus(cx)
            .flex()
            .items_center()
            .gap(SPACING())
            .px(SPACING())
            .h(zpx(48.))
            .rounded(BORDER_RADIUS())
            .when(selected, |d| d.bg(t.link.opacity(0.14)))
            .when(!selected, |d| d.hover(move |s| s.bg(hover)))
            .when(active, |d| d.border_1().border_color(t.focus))
            .child(avatar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(SPACING_HALF())
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .when_some(profile, |d, p| {
                                d.child(
                                    div()
                                        .truncate()
                                        .text_color(t.text_secondary)
                                        .child(p.author.name.clone()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(FONT_SIZE_SM())
                            .text_color(t.text_secondary)
                            .child(detail.to_owned()),
                    ),
            )
            .when(selected, |d| d.child(octicon(Octicon::Check, t.link)))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(repo, choice.clone(), cx)))
    }
}

fn checked_row(config: &RepositoryAuthors, profiles: &[AuthorProfile]) -> Option<usize> {
    if !config.effective.local {
        return Some(0);
    }
    let name = config.local.name.as_deref()?;
    let email = config.local.email.as_deref()?;
    profiles
        .iter()
        .position(|p| p.matches(name, email))
        .map(|i| i + 1)
}
