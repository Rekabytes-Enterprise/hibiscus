use super::*;
use desktop::MemoryScope;
use gpui_component::input::{Textarea, TextareaState};
use gpui_component::StyledExt as _;

#[derive(Clone, Copy)]
pub(super) enum ProjectPage {
    List,
    Sessions,
}

impl Workspace {
    pub(super) fn load_projects(&self, cx: &mut Context<HibiWindow>) {
        let launch_folder = self.folder.clone();
        let load = cx.background_executor().spawn(async move {
            (
                desktop::project_list(&launch_folder).map_err(|error| error.to_string()),
                desktop::standalone_workspace().map_err(|error| error.to_string()),
            )
        });
        cx.spawn(async move |view, cx| {
            let (projects, standalone) = load.await;
            let _ = view.update(cx, |this, cx| {
                let workspace = &mut this.workspace;
                workspace.choosing_project = false;
                match projects {
                    Ok(projects) => workspace.projects = projects,
                    Err(error) => {
                        workspace.project_error =
                            Some(format!("Couldn't load saved projects. {error}"))
                    }
                }
                match standalone {
                    Ok(folder) => workspace.standalone = Some(folder),
                    Err(error) => {
                        workspace.project_error =
                            Some(format!("Couldn't prepare standalone chats. {error}"))
                    }
                }
                if workspace.has_workspace() {
                    workspace.load_chats(cx);
                    workspace.refresh_details(cx);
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

    fn show_new_project(&self, window: &mut Window, cx: &mut Context<HibiWindow>) {
        let workspace = cx.weak_entity();
        let form = cx.new(|cx| ProjectForm {
            workspace,
            name: cx.new(|cx| InputState::new(window, cx).placeholder("e.g. Product research")),
            description: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(3, 5)
                    .placeholder("What are you working on?")
            }),
            memory: MemoryScope::Project,
            busy: false,
            error: None,
        });
        let content = form.clone();
        window.open_dialog(cx, move |dialog, window, cx| {
            let busy = content.read(cx).busy;
            dialog
                .title("New project")
                .width(px(480.).min(window.viewport_size().width - px(36.)))
                .close_button(!busy)
                .keyboard(!busy)
                .overlay_closable(!busy)
                .child(content.clone())
        });
        form.read(cx)
            .name
            .clone()
            .update(cx, |input, cx| input.focus(window, cx));
    }

    fn open_project(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<HibiWindow>) {
        if self.runs.shown.is_some() || self.choosing_project {
            return;
        }
        self.project_page = Some(ProjectPage::List);
        self.settings_open = false;
        self.choosing_project = true;
        self.project_error = None;
        let check = cx.background_executor().spawn(async move {
            match folder.canonicalize() {
                Ok(root) if root == folder && root.is_dir() => Ok(root),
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
        if self.runs.shown.is_some() || self.choosing_project {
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
                        workspace
                            .projects
                            .retain(|project| project.folder != folder);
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
        result: Result<PathBuf, String>,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        self.choosing_project = false;
        match result {
            Ok(folder) => {
                if self.folder != folder {
                    self.folder = folder;
                    self.reset_chat(cx);
                    self.composer
                        .update(cx, |composer, cx| composer.finished(None, window, cx));
                    self.load_chats(cx);
                }
                self.settings_open = false;
                self.project_page = Some(ProjectPage::Sessions);
            }
            Err(error) => self.project_error = Some(format!("Couldn't open project. {error}")),
        }
        cx.notify();
    }

    fn set_memory_mode(&mut self, mode: MemoryScope, cx: &mut Context<HibiWindow>) {
        if self.runs.shown.is_some() || self.choosing_project {
            return;
        }
        let folder = self.folder.clone();
        self.choosing_project = true;
        self.project_error = None;
        let target = folder.clone();
        let save = cx.background_executor().spawn(async move {
            desktop::set_project_memory_scope(&target, mode).map_err(|error| error.to_string())
        });
        cx.spawn(async move |view, cx| {
            let result = save.await;
            let _ = view.update(cx, |this, cx| {
                let workspace = &mut this.workspace;
                workspace.choosing_project = false;
                match result {
                    Ok(()) => {
                        if let Some(details) = workspace
                            .projects
                            .iter_mut()
                            .find(|project| project.folder == folder)
                            .and_then(|project| project.details.as_mut())
                        {
                            details.memory_scope = mode;
                        }
                    }
                    Err(error) => {
                        workspace.project_error = Some(format!("Couldn't change memory. {error}"))
                    }
                }
                cx.notify();
            });
        })
        .detach();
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
            .children(self.standalone.as_ref().map(|folder| {
                let active = folder == &self.folder;
                div()
                    .mb_2()
                    .child(
                        sidebar_action("standalone-chats", "Chats", "sidebar/chat.svg")
                            .selected(active && self.project_page.is_none() && !self.settings_open)
                            .disabled(self.choosing_project)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.workspace.show_standalone(false, window, cx)
                            })),
                    )
                    .children(chats.take_if(|_| active))
            }))
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(0x363636))
                    .mx_1()
                    .pt_2()
                    .child(sidebar_note("Projects".into())),
            )
            .children(self.projects.iter().enumerate().map(|(index, project)| {
                let target = project.folder.clone();
                let active = project.folder == self.folder;
                div()
                    .child(
                        sidebar_action(
                            ("sidebar-project", index),
                            div()
                                .min_w_0()
                                .truncate()
                                .child(project.name().into_owned()),
                            "sidebar/folder.svg",
                        )
                        .tooltip(project.details.as_ref().map_or_else(
                            || project.folder.display().to_string(),
                            |details| details.name.clone(),
                        ))
                        .selected(
                            active && matches!(self.project_page, Some(ProjectPage::Sessions)),
                        )
                        .disabled(self.runs.shown.is_some() || self.choosing_project)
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
                            .child(div().w_full().text_left().child("View all sessions"))
                            .disabled(self.runs.shown.is_some() || self.choosing_project)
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
        window: &Window,
        cx: &mut Context<HibiWindow>,
    ) -> impl IntoElement {
        let body = match page {
            ProjectPage::List if self.projects.is_empty() => {
                self.empty_projects(window, cx).into_any_element()
            }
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
                    .max_w(px(760.))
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

    fn new_project_button(&self, cx: &mut Context<HibiWindow>) -> Button {
        Button::new("add-project")
            .primary()
            .disabled(self.choosing_project)
            .child(
                gpui::svg()
                    .path("sidebar/plus.svg")
                    .size(px(15.))
                    .text_color(rgb(0x202020)),
            )
            .child("New project")
            .on_click(
                cx.listener(|this, _, window, cx| this.workspace.show_new_project(window, cx)),
            )
    }

    fn empty_projects(&self, window: &Window, cx: &mut Context<HibiWindow>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let split = viewport.width - self.sidebar_width - px(48.) >= px(520.);
        div()
            .flex()
            .flex_col()
            .child(div().text_2xl().font_semibold().child("Projects"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_h((viewport.height - px(148.)).max(px(0.)))
                    .py_6()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .when(split, |row| row.items_center().gap_8())
                            .when(!split, |row| row.flex_col().items_start().gap_6())
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .size(px(40.))
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(rgb(0x3c3c3c))
                                            .bg(rgb(0x252525))
                                            .child(project_icon("sidebar/folder.svg", 20.)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(27.))
                                            .line_height(px(33.))
                                            .font_semibold()
                                            .child("Give your work a project"),
                                    )
                                    .child(
                                        div()
                                            .max_w(px(330.))
                                            .text_sm()
                                            .line_height(px(22.))
                                            .text_color(rgb(0xbcbcbc))
                                            .child("Keep related chats together and choose which memories Hibi uses."),
                                    )
                                    .child(div().pt_1().child(self.new_project_button(cx))),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .max_w(if split { px(290.) } else { px(330.) })
                                    .flex_none()
                                    .rounded_xl()
                                    .border_1()
                                    .border_color(rgb(0x353535))
                                    .bg(rgb(0x202020))
                                    .p_3()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .rounded_md()
                                            .bg(rgb(0x2c2c2c))
                                            .px_3()
                                            .py_2()
                                            .text_sm()
                                            .child(project_icon("sidebar/folder.svg", 17.))
                                            .child("Project"),
                                    )
                                    .child(
                                        div()
                                            .ml_5()
                                            .mt_1()
                                            .border_l_1()
                                            .border_color(rgb(0x474747))
                                            .pl_4()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .children(["Chats", "Memory"].map(|label| {
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .h(px(30.))
                                                    .text_sm()
                                                    .text_color(rgb(0xbcbcbc))
                                                    .child(project_icon("sidebar/chat.svg", 15.))
                                                    .child(label)
                                            })),
                                    ),
                            ),
                    ),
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
                    .child(self.new_project_button(cx)),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0xb8b8b8))
                    .child("Open a project to see its chats or start a new one."),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(self.projects.iter().enumerate().map(|(index, project)| {
                        let target = project.folder.clone();
                        let subtitle = project.details.as_ref().map_or_else(
                            || project.folder.display().to_string(),
                            |details| {
                                if details.description.is_empty() {
                                    format!("{} memory", scope_label(details.memory_scope))
                                } else {
                                    details.description.clone()
                                }
                            },
                        );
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
                                                    .child(project.name().into_owned()),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .truncate()
                                                    .text_left()
                                                    .text_xs()
                                                    .text_color(rgb(0xaaaaaa))
                                                    .child(subtitle),
                                            ),
                                    ),
                            )
                            .child(
                                Button::new(("remove-project", index))
                                    .small()
                                    .ghost()
                                    .label("Remove")
                                    .tooltip("Remove from Hibi. Keep the folder and its chats.")
                                    .disabled(self.choosing_project || self.runs.shown.is_some())
                                    .on_click(cx.listener({
                                        let folder = project.folder.clone();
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
        let project = self.active_project();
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
                    .child(div().min_w_0().truncate().text_2xl().font_semibold().child(
                        project.map_or_else(
                            || "Project".into(),
                            |project| project.name().into_owned(),
                        ),
                    ))
                    .child(
                        Button::new("new-project-chat")
                            .primary()
                            .label("New Chat")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.workspace.new_chat(window, cx);
                            })),
                    ),
            )
            .children(project.map(|project| {
                match &project.details {
                    Some(details) => {
                        let view = cx.entity();
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .children((!details.description.is_empty()).then(|| {
                                div()
                                    .text_sm()
                                    .text_color(rgb(0xbcbcbc))
                                    .child(details.description.clone())
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .text_sm()
                                    .child("Memory")
                                    .child(memory_switch(
                                        details.memory_scope,
                                        self.choosing_project,
                                        move |scope, _, cx| {
                                            view.update(cx, |this, cx| {
                                                this.workspace.set_memory_mode(scope, cx)
                                            });
                                        },
                                    )),
                            )
                    }
                    None => div()
                        .text_sm()
                        .text_color(rgb(0xaaaaaa))
                        .truncate()
                        .child(project.folder.display().to_string()),
                }
            }))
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
                            let menu_path = path.clone();
                            let menu_title = title.clone();
                            let (glyph, _) =
                                row_state(self.is_working(&chat.path), self.working_frame);
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .pr_2()
                                .child(
                                    sidebar_action(
                                        ("project-session", index),
                                        div().min_w_0().truncate().child(title.clone()),
                                        "sidebar/chat.svg",
                                    )
                                    .flex_1()
                                    .min_w_0()
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.workspace.open(
                                                path.clone(),
                                                title.clone(),
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                                )
                                .children(glyph.map(|glyph| self.working_spinner(glyph, index, cx)))
                                .child(self.session_menu_button(
                                    cx,
                                    1,
                                    index,
                                    &menu_path,
                                    &menu_title,
                                ))
                        }))
                }
            })
    }
}

fn project_icon(path: &'static str, size: f32) -> impl IntoElement {
    gpui::svg()
        .path(path)
        .size(px(size))
        .flex_shrink_0()
        .text_color(rgb(0xc8c8c8))
}

struct ProjectForm {
    workspace: gpui::WeakEntity<HibiWindow>,
    name: Entity<InputState>,
    description: Entity<TextareaState>,
    memory: MemoryScope,
    busy: bool,
    error: Option<String>,
}

impl ProjectForm {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.error = Some("Enter a project name.".into());
            self.name.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
            return;
        }
        let description = self.description.read(cx).value().trim().to_owned();
        let memory = self.memory;
        self.busy = true;
        self.error = None;
        let save = cx.background_executor().spawn(async move {
            desktop::create_project(&name, &description, memory).map_err(|error| error.to_string())
        });
        cx.spawn_in(window, async move |form, cx| {
            let result = save.await;
            let _ = form.update_in(cx, |form, window, cx| match result {
                Ok(project) => {
                    if let Some(view) = form.workspace.upgrade() {
                        view.update(cx, |this, cx| {
                            let workspace = &mut this.workspace;
                            let folder = project.folder.clone();
                            workspace.project_error = None;
                            workspace.projects.push(project);
                            workspace.projects.sort_by(|a, b| {
                                a.name().cmp(&b.name()).then(a.folder.cmp(&b.folder))
                            });
                            workspace.finish_project(Ok(folder), window, cx);
                        });
                    }
                    window.close_dialog(cx);
                }
                Err(error) => {
                    form.busy = false;
                    form.error = Some(error);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for ProjectForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = cx.entity();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .text_sm()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child("Name")
                    .child(Input::new(&self.name).disabled(self.busy)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child("Description (optional)")
                    .child(Textarea::new(&self.description).disabled(self.busy)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child("Memory")
                            .child(memory_switch(self.memory, self.busy, move |mode, _, cx| {
                                form.update(cx, |form, cx| {
                                    form.memory = mode;
                                    cx.notify();
                                });
                            })),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0xbcbcbc))
                            .child(match self.memory {
                                MemoryScope::Project => "Use memories saved for this project.",
                                MemoryScope::Global => "Use memories shared across Hibi.",
                            }),
                    ),
            )
            .children(self.error.as_ref().map(|error| {
                div()
                    .text_xs()
                    .text_color(rgb(0xff9e91))
                    .child(error.clone())
            }))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        Button::new("cancel-new-project")
                            .small()
                            .ghost()
                            .label("Cancel")
                            .disabled(self.busy)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("create-new-project")
                            .small()
                            .primary()
                            .label(if self.busy {
                                "Creating…"
                            } else {
                                "Create project"
                            })
                            .disabled(self.busy)
                            .on_click(cx.listener(|form, _, window, cx| form.submit(window, cx))),
                    ),
            )
    }
}

fn scope_label(mode: MemoryScope) -> &'static str {
    match mode {
        MemoryScope::Project => "Project",
        MemoryScope::Global => "Global",
    }
}

fn memory_switch(
    selected: MemoryScope,
    disabled: bool,
    change: impl Fn(MemoryScope, &mut Window, &mut gpui::App) + Clone + 'static,
) -> impl IntoElement {
    div()
        .flex_none()
        .flex()
        .gap_1()
        .p_1()
        .rounded_md()
        .border_1()
        .border_color(rgb(0x3b3b3b))
        .bg(rgb(0x202020))
        .children([MemoryScope::Project, MemoryScope::Global].map(|mode| {
            let change = change.clone();
            Button::new(match mode {
                MemoryScope::Project => "project-memory-project",
                MemoryScope::Global => "project-memory-global",
            })
            .small()
            .ghost()
            .selected(selected == mode)
            .when(selected == mode, |button| {
                button.bg(rgb(0xededed)).text_color(rgb(0x202020))
            })
            .disabled(disabled)
            .label(scope_label(mode))
            .on_click(move |_, window, cx| {
                if selected != mode {
                    change(mode, window, cx);
                }
            })
        }))
}
