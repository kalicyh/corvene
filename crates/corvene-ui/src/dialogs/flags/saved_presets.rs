//! The Presets page and toolbar share the same import, export and save actions.
use super::*;
use corvene_core::flags::PresetFile;

impl FlagsDialog {
    pub(super) fn start_preset(
        &mut self,
        imported: Option<PresetFile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nav = Nav::Presets;
        self.import_error = None;
        self.import_note = None;
        let name = imported
            .as_ref()
            .and_then(|file| file.name.clone())
            .unwrap_or_default();
        self.incoming_preset = imported.map(|file| file.values);
        self.preset_name.update(cx, |input, cx| {
            input.set_value(name, window, cx);
            input.select_all(window, cx);
        });
        window.focus(&self.preset_name.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn save_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.preset_name.read(cx).value().trim().to_string();
        if self
            .state
            .read(cx)
            .flag_overrides
            .validate_preset_name(&name)
            .is_err()
        {
            return;
        }
        let imported = self.incoming_preset.is_some();
        match Dispatcher::save_flag_preset(&name, self.incoming_preset.clone(), cx) {
            Ok(()) => {
                self.start_preset(None, window, cx);
                self.import_note = Some(if imported {
                    crate::tr_format!(
                        "Imported “{name}”. Select it to apply its flags.",
                        "已导入“{name}”。选择该预设即可应用。"
                    )
                } else {
                    crate::tr_format!("Saved “{name}”.", "已保存“{name}”。")
                });
            }
            Err(err) => self.import_error = Some(err),
        }
        cx.notify();
    }

    pub(super) fn import_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::tr("Import Preset").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(err)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.import_error = Some(err.to_string());
                        cx.notify();
                    });
                    return;
                }
                _ => None,
            };
            let Some(path) = path else { return };
            let result = cx
                .background_executor()
                .spawn(async move { PresetFile::read(&path) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok((file, report)) => {
                        this.start_preset(Some(file), window, cx);
                        if !report.unknown.is_empty() {
                            this.import_note = Some(crate::tr_format!(
                                "Unknown flags will be skipped: {}.",
                                "将跳过未知开关 {}。",
                                Self::unknown_flags(&report)
                            ));
                        }
                    }
                    Err(err) => {
                        this.import_note = None;
                        this.import_error = Some(crate::tr_format!(
                            "Could not import flags: {err}",
                            "无法导入功能开关。{err}"
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn export_preset(&mut self, name: Option<&str>, cx: &mut Context<Self>) {
        let stored = &self.state.read(cx).flag_overrides;
        let file = if let Some(name) = name {
            let Some(saved) = stored.saved_file(name) else {
                return;
            };
            saved
        } else {
            stored.current_file()
        };
        let receiver = cx.prompt_for_new_path(
            &std::env::home_dir().unwrap_or_default(),
            Some(&file.suggested_filename()),
        );
        cx.spawn(async move |this, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move {
                            file.write(&path).map(|()| path).map_err(|e| e.to_string())
                        })
                        .await
                }
                Ok(Err(err)) => Err(err.to_string()),
                _ => return,
            };
            let _ = this.update(cx, |this, cx| {
                this.import_note = None;
                this.import_error = None;
                match result {
                    Ok(path) => {
                        this.import_note = Some(crate::tr_format!(
                            "Exported preset to {}",
                            "预设已导出到 {}",
                            path.display()
                        ))
                    }
                    Err(err) => {
                        this.import_error = Some(crate::tr_format!(
                            "Could not export preset: {err}",
                            "无法导出预设。{err}"
                        ))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn request_named(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let flags = &self.state.read(cx).flags;
        if flags.preset_from_env() {
            return;
        }
        self.import_note = None;
        self.import_error = None;
        if flags.is_custom() {
            self.open_confirm(Confirm::Saved(name), window, cx);
        } else if flags.saved_preset_name() != Some(&name) {
            self.import_error = Dispatcher::apply_saved_preset(&name, cx).err();
        }
        cx.notify();
    }

    pub(super) fn preset_library(&self, window: &Window, cx: &Context<Self>) -> Div {
        let t = cx.ghd();
        let state = self.state.read(cx);
        let value = self.preset_name.read(cx).value();
        let error = state.flag_overrides.validate_preset_name(&value).err();
        let importing = self.incoming_preset.is_some();
        let save_label = if importing {
            crate::tr("Add Preset")
        } else {
            crate::tr("Save Preset")
        };
        let mut library = div().flex_none().flex().flex_col().gap(SPACING())
            .child(div().flex().flex_wrap().gap(SPACING()).items_center()
                .child(div().flex_1().min_w(zpx(150.)).child(crate::widgets::text_box("flags-preset-name", &self.preset_name, None, window, cx)))
                .child(primary_button("flags-save-preset", save_label, error.is_some(), cx)
                    .a11y_button(save_label)
                    .when(error.is_none(), |d| d.on_click(cx.listener(|this, _, window, cx| this.save_preset(window, cx)))))
                .when(importing, |d| d.child(button("flags-cancel-import", crate::tr("Cancel"), cx).a11y_button(crate::tr("Cancel"))
                    .on_click(cx.listener(|this, _, window, cx| this.start_preset(None, window, cx)))))
                .when(!importing, |d| d
                    .child(button("flags-import-preset", crate::tr("Import…"), cx)
                        .a11y_button(crate::tr("Import Preset"))
                        .on_click(cx.listener(|this, _, window, cx| this.import_preset(window, cx))))
                    .child(button("flags-export-preset", crate::tr("Export…"), cx)
                        .a11y_button(crate::tr("Export Current Preset"))
                        .ghd_tooltip(crate::tr("Export the current flags as a JSON file"))
                        .on_click(cx.listener(|this, _, _, cx| this.export_preset(None, cx))))))
            .child(div().text_size(FONT_SIZE_SM()).text_color(t.text_secondary)
                .child(if importing { crate::tr("Choose a name for the imported preset. Your current flags will stay as they are.") }
                    else { crate::tr("Save or export your current flags. Temporary overrides and other presets are excluded.") }))
            .when_some(error.filter(|_| !value.is_empty()), |d, message| d.child(div().id("preset-name-error").role(Role::Alert).aria_label(message).text_color(t.error).child(message)));
        let flags = &state.flags;
        for (ix, (key, saved)) in state.flag_overrides.saved_presets.iter().enumerate() {
            let selected = flags.saved_preset_name() == Some(key.as_str());
            let name = key.clone();
            let apply = name.clone();
            let export = name.clone();
            let delete = name.clone();
            let count = saved.overrides.len();
            let details = crate::tr_format!(
                "Based on {} · {count} overrides",
                "基于 {} · 自定义 {count} 项",
                saved.preset.title()
            );
            library = library.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(SPACING())
                    .p(SPACING())
                    .border_1()
                    .rounded(BORDER_RADIUS())
                    .border_color(if selected {
                        t.accent
                    } else {
                        t.box_border_contrast.opacity(0.6)
                    })
                    .when(selected, |d| d.bg(t.accent.opacity(0.08)))
                    .child(
                        div()
                            .id(("flags-saved", ix))
                            .role(Role::RadioButton)
                            .aria_label(name.clone())
                            .ghd_tooltip(name.clone())
                            .aria_toggled(if selected {
                                Toggled::True
                            } else {
                                Toggled::False
                            })
                            .flex()
                            .items_center()
                            .min_w(zpx(135.))
                            .flex_1()
                            .gap(SPACING())
                            .when(
                                !flags.preset_from_env() && (!selected || flags.is_custom()),
                                |d| {
                                    d.control_focus(cx).cursor_pointer().on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.request_named(apply.clone(), window, cx)
                                        },
                                    ))
                                },
                            )
                            .child(radio(("flags-saved-radio", ix), selected, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(name.clone()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_color(t.text_secondary)
                                            .text_size(FONT_SIZE_SM())
                                            .child(details),
                                    ),
                            ),
                    )
                    .when(selected && flags.is_custom(), |d| {
                        d.child(
                            button(("flags-update-preset", ix), crate::tr("Save Changes"), cx)
                                .a11y_button(crate::tr("Save Changes"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_confirm(Confirm::Update(name.clone()), window, cx)
                                })),
                        )
                    })
                    .child(
                        button(("flags-export-saved", ix), crate::tr("Export…"), cx)
                            .a11y_button(crate::tr_format!("Export preset {key}", "导出预设 {key}"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.export_preset(Some(&export), cx)
                            })),
                    )
                    .child(
                        link_button(("flags-delete-saved", ix), crate::tr("Delete…"), cx)
                            .aria_label(crate::tr_format!("Delete preset {key}", "删除预设 {key}"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_confirm(Confirm::Delete(delete.clone()), window, cx)
                            })),
                    ),
            );
        }
        library
    }
}
