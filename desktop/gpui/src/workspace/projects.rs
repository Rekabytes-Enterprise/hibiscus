use super::*;
use gpui_component::StyledExt as _;
use std::path::Path;

#[derive(Clone, Copy)]
pub(super) enum ProjectPage {
    List,
    Sessions,
}

impl Workspace {
    pub(super) fn load_projects(&self, cx: &mut Context<HibiWindow>) {
        let launch_folder = self.folder.clone();
        let load = cx.background_executor().spawn(async move {
            desktop::project_folders(&launch_folder).map_err(|error| error.to_string())
        });
        cx.spawn(async move |view, cx| {
            let result = load.await;
            let _ = view.update(cx, |this, cx| {
                let workspace = &mut this.workspace;
                workspace.choosing_project = false;
                match result {
                    Ok(folders) => workspace.projects = folders,
                    Err(error) => {
                        workspace.project_error =
                            Some(format!("Couldn't load saved projects. {error}"));
                    }
                }
                if workspace.has_project() {
                    workspace.load_chats(cx);
                } else {
                    workspace.project_page = Some(ProjectPage::List);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn show_projects(&mut self, cx: &mut Context<HibiWindow>) {
        self.settings_open = false;
        self.project_page = Some(ProjectPage::List);
        cx.notify();
    }

    fn choose_project(&mut self, window: &mut Window, cx: &mut Context<HibiWindow>) {
        if self.active.is_some() || self.choosing_project {
            return;
        }
        self.choosing_project = true;
        self.project_error = None;
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add project folder".into()),
        });
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |view, cx| {
            let selection = match picker.await {
                Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err("The folder picker closed unexpectedly.".into()),
            };
            let result = match selection {
                Ok(Some(folder)) => {
                    background
                        .spawn(async move {
                            desktop::add_project_folder(&folder)
                                .map(Some)
                                .map_err(|error| error.to_string())
                        })
                        .await
                }
                result => result,
            };
            let _ = view.update_in(cx, |this, window, cx| {
                this.workspace.finish_project(result, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn open_project(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<HibiWindow>) {
        if self.active.is_some() || self.choosing_project {
            return;
        }
        self.project_page = Some(ProjectPage::List);
        self.settings_open = false;
        self.choosing_project = true;
        self.project_error = None;
        let check = cx.background_executor().spawn(async move {
            match folder.canonicalize() {
                Ok(root) if root == folder && root.is_dir() => Ok(Some(root)),
                _ => Err("This folder moved or is unavailable. Add its current location.".into()),
            }
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = check.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.workspace.finish_project(result, window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn remove_project(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        if self.active.is_some() || self.choosing_project {
            return;
        }
        self.choosing_project = true;
        self.project_error = None;
        let target = folder.clone();
        let write = cx.background_executor().spawn(async move {
            desktop::remove_project_folder(&target).map_err(|error| error.to_string())
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = write.await;
            let _ = view.update_in(cx, |this, window, cx| {
                let workspace = &mut this.workspace;
                workspace.choosing_project = false;
                match result {
                    Ok(()) => {
                        workspace.projects.retain(|project| project != &folder);
                        if workspace.folder == folder {
                            workspace.chats_task.take();
                            workspace.chats = None;
                            workspace.reset_chat(cx);
                            workspace.composer.update(cx, |composer, cx| {
                                composer.finished(None, window, cx);
                            });
                        }
                    }
                    Err(error) => {
                        workspace.project_error = Some(format!("Couldn't remove project. {error}"));
                    }
                }
                workspace.show_projects(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_project(
        &mut self,
        result: Result<Option<PathBuf>, String>,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        self.choosing_project = false;
        match result {
            Ok(Some(folder)) => {
                let added = !self.projects.contains(&folder);
                if added {
                    self.projects.push(folder.clone());
                    self.projects.sort();
                }
                if self.folder != folder || added {
                    self.folder = folder;
                    self.reset_chat(cx);
                    self.composer.update(cx, |composer, cx| {
                        composer.finished(None, window, cx);
                    });
                    self.load_chats(cx);
                }
                self.settings_open = false;
                self.project_page = Some(ProjectPage::Sessions);
            }
            Ok(None) => {}
            Err(error) => self.project_error = Some(format!("Couldn't open project. {error}")),
        }
        cx.notify();
    }

    pub(super) fn project_sidebar(
        &self,
        chats: impl IntoElement,
        cx: &mut Context<HibiWindow>,
    ) -> impl IntoElement {
        let mut chats = Some(chats);
        let has_more = self.chats.as_ref().is_some_and(|chats| {
            chats
                .as_ref()
                .is_ok_and(|chats| chats.len() > SIDEBAR_CHAT_LIMIT)
        });
        div()
            .id("workspace-sidebar")
            .flex_1()
            .min_h_0()
            .px_2()
            .overflow_y_scroll()
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(0x363636))
                    .mx_1()
                    .pt_2()
                    .child(sidebar_note("Projects".into())),
            )
            .children(self.projects.iter().enumerate().map(|(index, folder)| {
                let target = folder.clone();
                let active = folder == &self.folder;
                div()
                    .child(
                        sidebar_action(
                            ("sidebar-project", index),
                            div().min_w_0().truncate().child(folder_label(folder)),
                            "sidebar/folder.svg",
                        )
                        .tooltip(folder.display().to_string())
                        .selected(
                            active && matches!(self.project_page, Some(ProjectPage::Sessions)),
                        )
                        .disabled(self.active.is_some() || self.choosing_project)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.workspace.open_project(target.clone(), window, cx);
                            },
                        )),
                    )
                    .children(chats.take_if(|_| active))
                    .children((active && has_more).then(|| {
                        Button::new("all-project-sessions")
                            .small()
                            .ghost()
                            .pl_7()
                            .justify_start()
                            .label("View all sessions")
                            .disabled(self.active.is_some() || self.choosing_project)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.workspace.settings_open = false;
                                this.workspace.project_page = Some(ProjectPage::Sessions);
                                cx.notify();
                            }))
                    }))
            }))
    }

    pub(super) fn projects_view(
        &self,
        page: ProjectPage,
        cx: &mut Context<HibiWindow>,
    ) -> impl IntoElement {
        let body = match page {
            ProjectPage::List => self.project_list(cx).into_any_element(),
            ProjectPage::Sessions => self.project_sessions(cx).into_any_element(),
        };
        div()
            .id("project-page")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .px_6()
            .py_6()
            .child(
                div()
                    .mx_auto()
                    .max_w(px(680.))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .children(self.project_error.as_ref().map(|error| {
                        div()
                            .text_sm()
                            .text_color(rgb(0xff9e91))
                            .child(error.clone())
                    }))
                    .child(body),
            )
    }

    fn project_list(&self, cx: &mut Context<HibiWindow>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_2xl().font_semibold().child("Projects"))
                    .child(
                        Button::new("add-project")
                            .primary()
                            .label("New project")
                            .disabled(self.choosing_project)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.workspace.choose_project(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0xb8b8b8))
                    .child("Open a local folder to see its chats and start a new one."),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(self.projects.iter().enumerate().map(|(index, folder)| {
                        let target = folder.clone();
                        div()
                            .flex()
                            .items_center()
                            .pr_2()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(0x383838))
                            .bg(rgb(0x222222))
                            .child(
                                Button::new(("project-card", index))
                                    .ghost()
                                    .flex_1()
                                    .min_w_0()
                                    .h_auto()
                                    .p_3()
                                    .justify_start()
                                    .disabled(self.choosing_project)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.workspace.open_project(target.clone(), window, cx);
                                    }))
                                    .child(
                                        gpui::svg()
                                            .path("sidebar/folder.svg")
                                            .size(px(20.))
                                            .flex_shrink_0()
                                            .text_color(rgb(0xc8c8c8)),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .items_start()
                                            .pl_1()
                                            .child(
                                                div()
                                                    .w_full()
                                                    .truncate()
                                                    .text_left()
                                                    .child(folder_label(folder)),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .truncate()
                                                    .text_left()
                                                    .text_xs()
                                                    .text_color(rgb(0xaaaaaa))
                                                    .child(folder.display().to_string()),
                                            ),
                                    ),
                            )
                            .child(
                                Button::new(("remove-project", index))
                                    .small()
                                    .ghost()
                                    .label("Remove")
                                    .tooltip("Remove from Hibi. Keep the folder and its chats.")
                                    .disabled(self.choosing_project || self.active.is_some())
                                    .on_click(cx.listener({
                                        let folder = folder.clone();
                                        move |this, _, window, cx| {
                                            this.workspace.remove_project(
                                                folder.clone(),
                                                window,
                                                cx,
                                            );
                                        }
                                    })),
                            )
                    })),
            )
    }

    fn project_sessions(&self, cx: &mut Context<HibiWindow>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div().flex().justify_start().child(
                    Button::new("back-to-projects")
                        .small()
                        .ghost()
                        .compact()
                        .label("‹ Projects")
                        .on_click(cx.listener(|this, _, _, cx| this.workspace.show_projects(cx))),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_2xl()
                            .font_semibold()
                            .child(folder_label(&self.folder)),
                    )
                    .child(
                        Button::new("new-project-chat")
                            .primary()
                            .label("New Chat")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.workspace.new_chat(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0xaaaaaa))
                    .truncate()
                    .child(self.folder.display().to_string()),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(0x363636))
                    .pt_3()
                    .child(div().text_sm().font_semibold().child("Sessions")),
            )
            .child(match self.chats.as_ref() {
                None => sidebar_note("Loading saved chats…".into()),
                Some(Err(error)) => sidebar_note(format!("Couldn't load saved chats. {error}")),
                Some(Ok(chats)) if chats.is_empty() => sidebar_note("No saved chats yet.".into()),
                Some(Ok(chats)) => {
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(chats.iter().enumerate().map(|(index, chat)| {
                            let path = chat.path.clone();
                            let title = chat.title.clone();
                            sidebar_action(
                                ("project-session", index),
                                div().min_w_0().truncate().child(title.clone()),
                                "sidebar/chat.svg",
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.workspace.open(path.clone(), title.clone(), cx);
                                },
                            ))
                        }))
                }
            })
    }
}

fn folder_label(folder: &Path) -> String {
    folder
        .file_name()
        .unwrap_or_else(|| folder.as_os_str())
        .to_string_lossy()
        .into_owned()
}
