use super::*;

enum TaskAction {
    Refresh,
    Stop(u64),
    Clear,
}

struct TasksPanel {
    folder: PathBuf,
    jobs: Option<Vec<desktop::jobs::Info>>,
    busy: bool,
}

impl TasksPanel {
    fn update_tasks(&mut self, action: TaskAction, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let folder = self.folder.clone();
        let load = cx.background_executor().spawn(async move {
            match action {
                TaskAction::Stop(id) => {
                    desktop::jobs::stop(id);
                }
                TaskAction::Clear => desktop::jobs::clear(&folder),
                TaskAction::Refresh => {}
            }
            desktop::jobs::list(Some(&folder), 60)
        });
        cx.spawn(async move |view, cx| {
            let jobs = load.await;
            let _ = view.update(cx, |this, cx| {
                this.jobs = Some(jobs);
                this.busy = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for TasksPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let max_height = (window.viewport_size().height - px(235.)).max(px(100.));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(0xb3b3b3))
                            .child(self.folder.display().to_string()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .child(
                                Button::new("refresh-tasks")
                                    .small()
                                    .ghost()
                                    .label("Refresh")
                                    .disabled(self.busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.update_tasks(TaskAction::Refresh, cx)
                                    })),
                            )
                            .child(
                                Button::new("clear-tasks")
                                    .small()
                                    .ghost()
                                    .label("Clear finished")
                                    .disabled(
                                        self.busy
                                            || !self.jobs.as_ref().is_some_and(|jobs| {
                                                jobs.iter().any(|job| !job.running)
                                            }),
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.update_tasks(TaskAction::Clear, cx)
                                    })),
                            ),
                    ),
            )
            .child(match self.jobs.as_ref() {
                None => sidebar_note("Loading tasks…".into()),
                Some(jobs) if jobs.is_empty() => {
                    sidebar_note("No background tasks in this folder.".into())
                }
                Some(jobs) => div().child(
                    div()
                        .id("task-list")
                        .max_h(max_height)
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(jobs.iter().map(|job| {
                            let id = job.id;
                            let status = if job.running {
                                "Running".into()
                            } else if job.stopped {
                                "Stopped".into()
                            } else if job.exit_code == Some(0) {
                                "Done".into()
                            } else {
                                job.exit_code
                                    .map_or_else(|| "Failed".into(), |code| format!("Exit {code}"))
                            };
                            div()
                                .rounded_md()
                                .bg(rgb(0x242424))
                                .p_3()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_sm()
                                                .child(job.label.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .text_xs()
                                                .child(status)
                                                .children(job.running.then(|| {
                                                    Button::new(("stop-background-task", id))
                                                        .small()
                                                        .ghost()
                                                        .label("Stop")
                                                        .disabled(self.busy)
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.update_tasks(
                                                                    TaskAction::Stop(id),
                                                                    cx,
                                                                )
                                                            },
                                                        ))
                                                })),
                                        ),
                                )
                                .children((!job.output.is_empty()).then(|| {
                                    div()
                                        .id(("background-task-output", id))
                                        .max_h(px(110.))
                                        .overflow_scroll()
                                        .text_xs()
                                        .font_family(gpui::SharedString::from("monospace"))
                                        .children(job.output.iter().map(|line| {
                                            div().whitespace_nowrap().child(line.clone())
                                        }))
                                }))
                        })),
                ),
            })
    }
}

impl Workspace {
    pub(super) fn show_tasks(&self, window: &mut Window, cx: &mut Context<HibiWindow>) {
        let folder = self.working_folder().to_owned();
        let panel = cx.new(|cx| {
            let mut panel = TasksPanel {
                folder,
                jobs: None,
                busy: false,
            };
            panel.update_tasks(TaskAction::Refresh, cx);
            panel
        });
        window.open_dialog(cx, move |dialog, window, _| {
            dialog
                .title("Background tasks")
                .width(px(640.).min(window.viewport_size().width - px(40.)))
                .child(panel.clone())
        });
    }
}
