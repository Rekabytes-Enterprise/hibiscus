use super::*;

impl Workspace {
    pub(super) fn show_rename(
        &self,
        path: PathBuf,
        title: String,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(&title));
        let form = input.clone();
        let workspace = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let field = form.clone();
            let view = workspace.clone();
            let path = path.clone();
            dialog
                .title("Rename chat")
                .width(px(400.))
                .child(Input::new(&form))
                .child(
                    div()
                        .mt_3()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("cancel-chat-name")
                                .small()
                                .ghost()
                                .label("Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("save-chat-name")
                                .small()
                                .primary()
                                .label("Save")
                                .on_click(move |_, window, cx| {
                                    let title = field.read(cx).value().trim().to_owned();
                                    window.close_dialog(cx);
                                    if let Some(view) = view.upgrade() {
                                        view.update(cx, |this, cx| {
                                            this.workspace.session_menu = None;
                                            this.workspace.change_session(
                                                path.clone(),
                                                Some(title),
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                }),
                        ),
                )
        });
        input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub(super) fn confirm_delete(
        &self,
        path: PathBuf,
        title: String,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        let prompt = window.prompt(
            gpui::PromptLevel::Warning,
            "Delete this chat?",
            Some(&format!("“{title}” will be permanently deleted.")),
            &[
                gpui::PromptButton::cancel("Cancel"),
                gpui::PromptButton::new("Delete"),
            ],
            cx,
        );
        cx.spawn_in(window, async move |view, cx| {
            if prompt.await == Ok(1) {
                let _ = view.update_in(cx, |this, window, cx| {
                    this.workspace.change_session(path, None, window, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn change_session(
        &mut self,
        path: PathBuf,
        rename: Option<String>,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        let is_selected = self.selected.as_ref().is_some_and(|chat| chat.path == path);
        if self.choosing_project || (is_selected && self.runs.shown.is_some()) {
            return;
        }
        self.choosing_project = true;
        let folder = self.folder.clone();
        let deleted = rename.is_none();
        let task = cx.background_executor().spawn(async move {
            let changed = match rename {
                Some(title) => desktop::rename_session(&path, &title),
                None => desktop::delete_session(&path),
            }
            .map_err(|error| error.to_string());
            (path, changed, recent_chats(&folder))
        });
        cx.spawn_in(window, async move |view, cx| {
            let (path, result, chats) = task.await;
            let _ = view.update_in(cx, |this, window, cx| {
                let workspace = &mut this.workspace;
                workspace.choosing_project = false;
                match result {
                    Ok(()) if deleted && is_selected => workspace.new_chat(window, cx),
                    Ok(()) if deleted => {}
                    Ok(()) => {
                        if is_selected {
                            if let Some((chat, saved)) =
                                workspace
                                    .selected
                                    .as_mut()
                                    .zip(chats.as_ref().ok().and_then(|entries| {
                                        entries.iter().find(|chat| chat.path == path)
                                    }))
                            {
                                chat.title.clone_from(&saved.title);
                            }
                        }
                    }
                    Err(error) => workspace.composer.update(cx, |composer, cx| {
                        let action = if deleted { "delete" } else { "rename" };
                        composer.notice(format!("Couldn't {action} the chat. {error}"), cx)
                    }),
                }
                workspace.chats_task.take();
                workspace.chats = Some(chats);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
