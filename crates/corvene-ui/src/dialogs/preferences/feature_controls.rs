//! Settings shortcuts for flags. Values are staged with the rest of the
//! dialog and saved through the same dispatcher as the Flags editor.
use super::*;
use crate::widgets::{GhdTooltip, IconButtonA11y};
use corvene_core::flags::{self, FlagId, Value, ids};

impl PreferencesDialog {
    fn flag_value<'a>(&'a self, id: FlagId, cx: &'a App) -> &'a Value {
        self.flag_edits
            .get(&id)
            .unwrap_or_else(|| self.state.read(cx).flags.value(id))
    }

    fn flag_enabled(&self, id: FlagId, cx: &App) -> bool {
        self.flag_value(id, cx).as_bool().unwrap_or(false)
    }

    fn flag_lock_note(&self, id: FlagId, cx: &App) -> Option<String> {
        let state = self.state.read(cx);
        state.flags.is_env_locked(id).then(|| {
            let source = state.flag_lock_source(Some(id));
            crate::tr_format!(
                "Set by {source} for this session.",
                "当前会话由 {source} 指定。"
            )
        })
    }

    pub(super) fn flag_control(&self, id: FlagId, cx: &Context<Self>) -> Div {
        let def = flags::def(id);
        let lock_note = self.flag_lock_note(id, cx);
        let weak = cx.weak_entity();
        let description = lock_note
            .as_deref()
            .unwrap_or_else(|| crate::tr(def.summary));
        div()
            .flex()
            .flex_col()
            .mb(SPACING())
            .gap(SPACING_HALF())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(SPACING())
                    .child(div().flex_1().child(crate::tr(def.title)))
                    .child(
                        crate::widgets::switch(
                            ("prefs-flag", id.0 as usize),
                            self.flag_enabled(id, cx),
                            lock_note.is_some(),
                            move |on, _, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.flag_edits.insert(id, Value::Bool(on));
                                    cx.notify();
                                });
                            },
                            cx,
                        )
                        .aria_label(crate::tr(def.title))
                        .aria_description(description.to_owned()),
                    ),
            )
            .child(
                div()
                    .text_size(FONT_SIZE_SM())
                    .text_color(cx.ghd().text_secondary)
                    .child(description.to_owned()),
            )
    }

    pub(super) fn language_field(&self, cx: &Context<Self>) -> Div {
        let flag = ids::APP_LANGUAGE;
        let definition = flags::def(flag);
        let flags::Kind::Select { options } = definition.kind else {
            return div();
        };
        let selected = self.flag_value(flag, cx).as_text();
        let ix = options
            .iter()
            .position(|option| Some(option.value) == selected)
            .unwrap_or(0);
        let labels: Vec<SharedString> = options
            .iter()
            .map(|choice| crate::tr(choice.label).into())
            .collect();
        let lock_note = self.flag_lock_note(flag, cx);
        let current = labels[ix].clone();
        let weak = cx.weak_entity();
        let choose: SelectHandler = Rc::new(move |ix, _, cx| {
            if let Some(choice) = options.get(ix) {
                let _ = weak.update(cx, |this, cx| {
                    this.flag_edits.insert(flag, Value::text(choice.value));
                    cx.notify();
                });
            }
        });
        div()
            .mb(SPACING())
            .child(labeled(
                crate::tr(definition.title),
                select_button(
                    "prefs-language",
                    current.clone(),
                    labels,
                    Some(ix),
                    lock_note.is_some(),
                    choose,
                    cx,
                )
                .a11y_button(format!("{} · {current}", crate::tr(definition.title))),
                cx,
            ))
            .when_some(lock_note, |d, note| {
                d.child(settings_description(cx).child(note))
            })
    }

    pub(super) fn repository_features(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .child(section_heading(crate::tr("Repositories"), cx))
            .child(self.flag_control(ids::FAVORITES_SIDEBAR, cx))
            .when(self.flag_enabled(ids::FAVORITES_SIDEBAR, cx), |d| {
                d.child(self.flag_control(ids::REPOSITORY_GROUP_FAVORITES, cx))
            })
            .child(self.flag_control(ids::CUSTOM_REPOSITORY_GROUPS, cx))
            .when(self.flag_enabled(ids::CUSTOM_REPOSITORY_GROUPS, cx), |d| {
                d.child(self.flag_control(ids::MANAGE_REPOSITORY_GROUPS, cx))
            })
            .child(self.flag_control(ids::SUGGEST_VERSION_TAG, cx))
    }

    pub(super) fn github_cli_section(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .mt(SPACING())
            .child(section_heading("GitHub CLI", cx))
            .child(self.flag_control(ids::GH_CLI_ACCOUNT, cx))
            .child(self.flag_control(ids::GH_CLONE_LIST, cx))
            .child(self.flag_control(ids::GH_REPOSITORY_AUTH, cx))
    }

    pub(super) fn git_identities_section(&self, window: &Window, cx: &Context<Self>) -> Div {
        let state = self.state.read(cx);
        let identities = &state.identities;
        let avatars = self.flag_enabled(ids::GIT_IDENTITY_AVATARS, cx);
        let active = state.flags.bool(ids::GIT_IDENTITY_RULES)
            || state.flags.bool(ids::GIT_IDENTITY_AVATARS)
            || state.flags.bool(ids::COMMIT_AUTHOR_SWITCHER);
        let show_rules = self.flag_enabled(ids::GIT_IDENTITY_RULES, cx);
        let global = identities
            .global_profile()
            .map(|p| corvene_core::avatars::GitIdentity {
                name: p.author.name,
                email: p.author.email,
                rules: Vec::new(),
            });
        let groups = global.iter().chain(&identities.groups);
        div()
            .flex()
            .flex_col()
            .child(self.flag_control(ids::COMMIT_AUTHOR_SWITCHER, cx))
            .child(self.saved_authors(window, cx))
            .children(self.signed_in_authors(cx))
            .when(show_rules && !active, |d| {
                d.child(settings_description(cx).child(crate::tr(
                    "Save settings to load identities from your Git configuration.",
                )))
            })
            .when(show_rules && active, |d| {
                d.child(section_heading(crate::tr("From Git configuration"), cx))
            })
            .when(show_rules && active, |d| {
                d.when(identities.loading, |d| {
                    d.child(crate::tr("Reading Git identities…"))
                })
                .when_some(identities.error.clone(), |d, error| d.child(error))
                .when(
                    !identities.loading
                        && global.is_none()
                        && identities.groups.is_empty()
                        && identities.error.is_none(),
                    |d| {
                        d.child(
                            settings_description(cx)
                                .child(crate::tr("No author found in your Git configuration.")),
                        )
                    },
                )
                .children(groups.enumerate().map(|(ix, group)| {
                    let key = group.email.trim().to_lowercase();
                    let picture = self.draft.identity_avatars.get(&key);
                    let changed = state.settings.identity_avatars.get(&key) != picture;
                    let preview = picture
                        .map(String::as_str)
                        .or_else(|| identities.picture(&key));
                    let avatar = if !avatars {
                        crate::widgets::avatar_placeholder(zpx(36.), cx).into_any_element()
                    } else if changed {
                        let image = preview.and_then(|url| {
                            corvene_core::avatars::local_picture(url)
                                .or_else(|| crate::widgets::avatar_lookup_url(url, cx))
                        });
                        crate::widgets::avatar_image(image, zpx(36.), cx)
                    } else {
                        crate::widgets::author_avatar(&group.name, &group.email, zpx(36.), cx)
                    };
                    let hosts = group
                        .rules
                        .iter()
                        .map(|r| r.host.as_str())
                        .collect::<std::collections::BTreeSet<_>>()
                        .into_iter()
                        .collect::<Vec<_>>()
                        .join(", ");
                    let hosts = if group.rules.is_empty() {
                        crate::tr("Global default").to_owned()
                    } else {
                        crate::tr_format!("Git rule · {hosts}", "Git 条件规则 · {hosts}")
                    };
                    let details = if group.rules.is_empty() {
                        crate::tr("Edit the global author in Settings › Git.").to_owned()
                    } else {
                        group
                            .rules
                            .iter()
                            .map(|r| format!("{} → {}", r.pattern, r.config.display()))
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    let pending = self.picture_pending.as_ref() == Some(&key);
                    div()
                        .flex()
                        .flex_col()
                        .gap(SPACING_HALF())
                        .mb(SPACING())
                        .child(
                            div()
                                .id(("prefs-identity", ix))
                                .flex()
                                .items_center()
                                .gap(SPACING())
                                .role(Role::Group)
                                .aria_label(format!("{} · {} · {hosts}", group.name, group.email))
                                .aria_description(details.clone())
                                .ghd_tooltip(details)
                                .child(avatar)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(group.name.clone()),
                                        )
                                        .child(div().truncate().child(group.email.clone()))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_color(cx.ghd().text_secondary)
                                                .child(hosts),
                                        ),
                                ),
                        )
                        .when(pending, |d| d.child(crate::tr("Loading picture…")))
                        .when(avatars && self.picture_pending.is_none(), |d| {
                            d.child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(SPACING())
                                    .child(
                                        button(
                                            ("prefs-identity-image", ix),
                                            crate::tr("Choose Image…"),
                                            cx,
                                        )
                                        .a11y_button(crate::tr_format!(
                                            "Choose a picture for {}",
                                            "为 {} 选择图片",
                                            group.email
                                        ))
                                        .on_click(
                                            cx.listener({
                                                let key = key.clone();
                                                move |this, _, _, cx| {
                                                    this.choose_picture(key.clone(), cx)
                                                }
                                            }),
                                        ),
                                    )
                                    .when_some(group.gitea(), |d, (host, login)| {
                                        let (host, login, key) =
                                            (host.to_owned(), login.to_owned(), key.clone());
                                        d.child(
                                            button(
                                                ("prefs-identity-gitea", ix),
                                                crate::tr("Use Gitea Avatar"),
                                                cx,
                                            )
                                            .a11y_button(crate::tr_format!(
                                                "Use Gitea avatar for {}",
                                                "为 {} 使用 Gitea 头像",
                                                group.email
                                            ))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.fetch_picture(
                                                        key.clone(),
                                                        host.clone(),
                                                        login.clone(),
                                                        cx,
                                                    );
                                                }),
                                            ),
                                        )
                                    })
                                    .when(picture.is_some(), |d| {
                                        d.child(
                                            link_button(
                                                ("prefs-identity-reset", ix),
                                                crate::tr("Reset"),
                                                cx,
                                            )
                                            .aria_label(crate::tr_format!(
                                                "Reset picture for {}",
                                                "重置 {} 的头像",
                                                group.email
                                            ))
                                            .on_click(
                                                cx.listener(move |this, _, _, cx| {
                                                    this.draft.identity_avatars.remove(&key);
                                                    let url = this
                                                        .state
                                                        .read(cx)
                                                        .identities
                                                        .picture(&key)
                                                        .filter(|s| !s.starts_with("file://"))
                                                        .map(str::to_owned);
                                                    if let Some(url) = url {
                                                        Dispatcher::request_avatar_url(&url, cx);
                                                    }
                                                    this.picture_error = None;
                                                    cx.notify();
                                                }),
                                            ),
                                        )
                                    }),
                            )
                        })
                }))
                .when_some(self.picture_error.clone(), |d, text| {
                    d.child(
                        div()
                            .id("identity-picture-error")
                            .role(Role::Alert)
                            .aria_label(text.clone())
                            .child(text),
                    )
                })
            })
            .child(self.flag_control(ids::GIT_IDENTITY_RULES, cx))
            .child(self.flag_control(ids::GIT_IDENTITY_AVATARS, cx))
    }

    fn choose_picture(&mut self, key: String, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::tr("Choose Image").into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match receiver.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.picture_error = Some(error.to_string());
                        cx.notify();
                    });
                    return;
                }
                _ => return,
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.picture_pending = Some(key.clone());
                this.picture_error = None;
                cx.notify();
            });
            let result = cx
                .background_executor()
                .spawn(async move { corvene_core::avatars::picture_uri(&path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.picture_pending = None;
                this.picture_error = match result {
                    Ok(uri) => {
                        this.draft.identity_avatars.insert(key, uri);
                        None
                    }
                    Err(message) => Some(message.to_owned()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn fetch_picture(&mut self, key: String, host: String, login: String, cx: &mut Context<Self>) {
        self.picture_pending = Some(key.clone());
        self.picture_error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let picture = cx
                .background_executor()
                .spawn(async move { corvene_core::avatars::gitea_picture(&host, &login) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.picture_pending = None;
                match picture {
                    Ok((url, path)) => {
                        Dispatcher::preview_identity_picture(&key, &url, path, cx);
                        this.draft.identity_avatars.insert(key, url);
                    }
                    Err(err) => {
                        this.picture_error = Some(format!(
                            "{} {err}",
                            crate::tr("Could not load the Gitea profile picture.")
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}
