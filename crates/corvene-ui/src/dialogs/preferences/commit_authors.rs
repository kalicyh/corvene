//! Accounts › Git identities. Work on the dialog draft, including deletes.
//! Cancel leaves the profile list and all repository configs untouched.

use super::*;
use crate::widgets::{GhdTooltip, primary_button, profile_avatar};
use corvene_core::GitAuthor;
use corvene_core::commit_authors::AuthorProfile;

pub(super) struct AuthorEditor {
    index: Option<usize>,
    label: Entity<InputState>,
    name: Entity<InputState>,
    email: Entity<InputState>,
}

impl AuthorEditor {
    fn profile(&self, cx: &App) -> AuthorProfile {
        let value = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        AuthorProfile {
            label: value(&self.label),
            author: GitAuthor {
                name: value(&self.name),
                email: value(&self.email),
            },
        }
    }

    pub(super) fn validate(&self, settings: &Settings, cx: &App) -> Result<(), &'static str> {
        self.profile(cx)
            .validate(&settings.commit_authors, self.index)
    }

    pub(super) fn apply(&self, settings: &mut Settings, cx: &App) -> Result<(), &'static str> {
        let profile = self.profile(cx);
        profile.validate(&settings.commit_authors, self.index)?;
        if let Some(index) = self.index {
            settings.commit_authors[index] = profile;
        } else {
            settings.commit_authors.push(profile);
        }
        Ok(())
    }
}

impl PreferencesDialog {
    fn edit_author(
        &mut self,
        index: Option<usize>,
        template: Option<&AuthorProfile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let profile = index
            .and_then(|i| self.draft.commit_authors.get(i))
            .or(template);
        let mut input = |placeholder: &'static str, value: Option<&String>| {
            let field = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value.cloned().unwrap_or_default())
            });
            cx.observe(&field, |_, _, cx| cx.notify()).detach();
            field
        };
        let editor = AuthorEditor {
            index,
            label: input(crate::tr("e.g. GitHub or Gitea"), profile.map(|p| &p.label)),
            name: input("user.name", profile.map(|p| &p.author.name)),
            email: input("user.email", profile.map(|p| &p.author.email)),
        };
        let focus = if template.is_some() {
            editor.email.clone()
        } else {
            editor.label.clone()
        };
        window.defer(cx, move |window, cx| {
            focus.update(cx, |field, cx| field.focus(window, cx));
        });
        self.author_editor = Some(editor);
        cx.notify();
    }

    fn author_form(&self, editor: &AuthorEditor, window: &Window, cx: &Context<Self>) -> Div {
        let t = cx.ghd();
        let error = editor.validate(&self.draft, cx).err();
        let field = |id: &'static str, label: &'static str, state: &Entity<InputState>| {
            labeled(
                label,
                text_box(id, state, None, window, cx).aria_label(label),
                cx,
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(SPACING())
            .p(SPACING())
            .rounded(BORDER_RADIUS())
            .bg(t.box_alt_background)
            .border_1()
            .border_color(t.box_border)
            .child(field(
                "profile-label",
                crate::tr("Profile label"),
                &editor.label,
            ))
            .child(field(
                "profile-name",
                crate::tr("Author name"),
                &editor.name,
            ))
            .child(field("profile-email", crate::tr("Email"), &editor.email))
            .child({
                let incomplete = editor.index.is_none()
                    && [&editor.label, &editor.name, &editor.email]
                        .iter()
                        .any(|v| v.read(cx).value().trim().is_empty());
                div()
                    .min_h(zpx(16.))
                    .line_height(zpx(16.))
                    .text_size(FONT_SIZE_SM())
                    .text_color(if incomplete {
                        t.text_secondary
                    } else {
                        t.dialog_error
                    })
                    .children(error)
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap(SPACING())
                    .child(
                        button("profile-cancel", crate::tr("Cancel"), cx).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.author_editor = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        primary_button("profile-apply", crate::tr("Done"), error.is_some(), cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(editor) = &this.author_editor
                                    && editor.apply(&mut this.draft, cx).is_ok()
                                {
                                    this.author_editor = None;
                                    cx.notify();
                                }
                            })),
                    ),
            )
    }

    pub(super) fn saved_authors(&self, window: &Window, cx: &Context<Self>) -> Div {
        let editing = self.author_editor.is_some();
        div()
            .flex()
            .flex_col()
            .gap(SPACING())
            .mb(SPACING())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(crate::tr("Saved authors")),
                    )
                    .when(!editing, |d| {
                        d.child(
                            button("profile-add", crate::tr("Add author…"), cx).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.edit_author(None, None, window, cx)
                                }),
                            ),
                        )
                    }),
            )
            .child(settings_description(cx).child(crate::tr(
                "Changing this list doesn't change the author already set in any repository.",
            )))
            .when_some(self.author_editor.as_ref(), |d, editor| {
                d.child(self.author_form(editor, window, cx))
            })
            .children(
                self.draft
                    .commit_authors
                    .iter()
                    .enumerate()
                    .map(|(i, profile)| {
                        let GitAuthor { name, email } = &profile.author;
                        let title = format!("{} · {name} <{email}>", profile.label);
                        div()
                            .id(("profile", i))
                            .flex()
                            .w_full()
                            .items_center()
                            .gap(SPACING())
                            .ghd_tooltip(title)
                            .child(profile_avatar(name, email, zpx(32.), cx))
                            .child(author_details(profile.label.clone(), name, email, cx))
                            .when(!editing, |d| {
                                d.child(
                                    button(("profile-edit", i), crate::tr("Edit"), cx)
                                        .aria_label(crate::tr_format!(
                                            "Edit {}",
                                            "编辑 {}",
                                            profile.label
                                        ))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.edit_author(Some(i), None, window, cx)
                                        })),
                                )
                                .child(
                                    link_button(("profile-remove", i), crate::tr("Remove"), cx)
                                        .aria_label(crate::tr_format!(
                                            "Remove {}",
                                            "移除 {}",
                                            profile.label
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.draft.commit_authors.remove(i);
                                            cx.notify();
                                        })),
                                )
                            })
                    }),
            )
    }

    pub(super) fn signed_in_authors(&self, cx: &Context<Self>) -> Option<Div> {
        let mut authors = self.state.read(cx).gitea_authors().peekable();
        authors.peek()?;
        Some(
            div()
                .flex()
                .flex_col()
                .child(section_heading(crate::tr("From signed-in accounts"), cx))
                .children(authors.enumerate().map(|(i, author)| {
                    let account = author.account;
                    let title = account.title();
                    let site = account.kind().site_name(&account.endpoint.api_base);
                    let source = format!("{site} · {}", account.endpoint.host());
                    let email = author
                        .email
                        .unwrap_or_else(|| crate::tr("No email provided by the account"));
                    let avatar = if let Some(email) = author.email {
                        profile_avatar(author.name, email, zpx(32.), cx)
                    } else {
                        crate::widgets::avatar_image(
                            account
                                .avatar_url
                                .as_deref()
                                .and_then(|url| crate::widgets::avatar_lookup_url(url, cx)),
                            zpx(32.),
                            cx,
                        )
                    };
                    div()
                        .id(("signed-in-author", i))
                        .flex()
                        .items_center()
                        .gap(SPACING())
                        .mb(SPACING())
                        .ghd_tooltip(format!("{title} · {email} · {}", account.endpoint.web_base))
                        .child(avatar)
                        .child(author_details(title, email, &source, cx))
                        .when(
                            self.author_editor.is_none()
                                && author.needs_email(&self.draft.commit_authors),
                            |d| {
                                let template = AuthorProfile {
                                    label: author.label(),
                                    author: GitAuthor {
                                        name: author.name.to_owned(),
                                        email: String::new(),
                                    },
                                };
                                d.child(
                                    button(
                                        ("profile-fill-email", i),
                                        crate::tr("Add local email…"),
                                        cx,
                                    )
                                    .aria_label(crate::tr_format!(
                                        "Add a local email for {}",
                                        "为 {} 补充本地邮箱",
                                        account.login
                                    ))
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.edit_author(None, Some(&template), window, cx)
                                        },
                                    )),
                                )
                            },
                        )
                })),
        )
    }
}

fn author_details(title: String, detail: &str, secondary: &str, cx: &App) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(div().truncate().child(detail.to_owned()))
        .child(
            div()
                .truncate()
                .text_color(cx.ghd().text_secondary)
                .child(secondary.to_owned()),
        )
}
