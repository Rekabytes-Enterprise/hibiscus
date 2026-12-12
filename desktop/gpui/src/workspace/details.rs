use super::*;
use std::{collections::HashSet, path::Path};

#[derive(Default)]
pub(super) struct Details {
    preference: Option<bool>,
    context_open: bool,
    all_outputs: bool,
    snapshot: Option<Snapshot>,
    loading: Option<Task<()>>,
}

struct Snapshot {
    folder: PathBuf,
    changes: Option<ChangeSummary>,
    running_jobs: usize,
    finished_jobs: usize,
}

struct ChangeSummary {
    branch: Option<String>,
    added: usize,
    removed: usize,
    has_diff: bool,
}

impl Workspace {
    pub(super) fn details_inline(&self, window: &Window) -> bool {
        window.viewport_size().width - self.sidebar_width - details_width(window) >= px(370.)
    }

    pub(super) fn details_visible(&self, window: &Window) -> bool {
        !self.settings_open
            && self.project_page.is_none()
            && self
                .details
                .preference
                .unwrap_or_else(|| self.details_inline(window))
    }

    pub(super) fn refresh_details(&mut self, cx: &mut Context<HibiWindow>) {
        if self.details.preference == Some(false) || !self.has_workspace() {
            return;
        }
        let folder = self.working_folder().to_owned();
        if self
            .details
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.folder != folder)
        {
            self.details.snapshot = None;
        }
        let task = cx.background_executor().spawn(async move {
            let changes = desktop::git_changes(&folder, None).map(|changes| {
                let (added, removed) = diff_counts(&changes.diff);
                ChangeSummary {
                    branch: changes.branch,
                    added,
                    removed,
                    has_diff: !changes.diff.is_empty(),
                }
            });
            let jobs = desktop::jobs::list(Some(&folder), 0);
            let running_jobs = jobs.iter().filter(|job| job.running).count();
            Snapshot {
                folder,
                changes,
                running_jobs,
                finished_jobs: jobs.len() - running_jobs,
            }
        });
        self.details.loading = Some(cx.spawn(async move |view, cx| {
            let snapshot = task.await;
            let _ = view.update(cx, |this, cx| {
                if this.workspace.working_folder() == snapshot.folder {
                    this.workspace.details.snapshot = Some(snapshot);
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn details_button(&self, window: &Window, cx: &mut Context<HibiWindow>) -> Button {
        let open = self.details_visible(window);
        Button::new("toggle-session-details")
            .small()
            .ghost()
            .selected(open)
            .tooltip(if open {
                "Hide session details"
            } else {
                "Show session details"
            })
            .child(icon("icons/details.svg", 17.))
            .on_click(cx.listener(|this, _, window, cx| {
                let workspace = &mut this.workspace;
                let visible = !workspace.details_visible(window);
                workspace.details.preference = Some(visible);
                if visible {
                    workspace.refresh_details(cx);
                }
                cx.notify();
            }))
    }

    pub(super) fn right_sidebar(
        &self,
        window: &Window,
        cx: &mut Context<HibiWindow>,
    ) -> impl IntoElement {
        let folder = self.working_folder();
        let snapshot = self
            .details
            .snapshot
            .as_ref()
            .filter(|data| data.folder == folder);
        let composer = self.composer.read(cx);
        let model = composer.current_model();
        let thinking = composer
            .current_thinking()
            .filter(|level| *level != "off")
            .map(str::to_owned);
        let usage = composer.context_usage();
        let extensions = composer.extensions().to_vec();
        let changes = snapshot.and_then(|data| data.changes.as_ref());
        let scope_name = if self.standalone.as_deref() == Some(folder) {
            "Standalone chat".into()
        } else if let Some(project) = self
            .active_project()
            .filter(|project| project.folder == folder)
        {
            project.name().into_owned()
        } else {
            folder
                .file_name()
                .unwrap_or(folder.as_os_str())
                .to_string_lossy()
                .into_owned()
        };
        let overlay = !self.details_inline(window);

        div()
            .id("session-details")
            .flex_none()
            .w(details_width(window))
            .min_h_0()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(rgb(0x353535))
            .bg(rgb(0x202020))
            .px_4()
            .pb_3()
            .when(overlay, |panel| {
                panel
                    .absolute()
                    .right_0()
                    .top(px(44.))
                    .bottom_0()
                    .occlude()
                    .shadow_lg()
            })
            .child(
                section()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(heading("Environment"))
                            .child(
                                Button::new("refresh-session-details")
                                    .small()
                                    .ghost()
                                    .label("↻")
                                    .tooltip("Refresh session details")
                                    .disabled(!self.has_workspace())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.workspace.refresh_details(cx)
                                    })),
                            ),
                    )
                    .child(detail_row("icons/monitor.svg", "This computer"))
                    .child(detail_row("sidebar/folder.svg", scope_name))
                    .children(
                        changes
                            .and_then(|changes| changes.branch.as_ref())
                            .map(|branch| detail_row("icons/details.svg", branch.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_start()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_none()
                                            .mt(px(2.))
                                            .child(icon("sidebar/chat.svg", 15.)),
                                    )
                                    .child(div().flex_1().min_w_0().whitespace_normal().child(
                                        model.map_or("No model chosen".to_owned(), |model| {
                                            model.id.clone()
                                        }),
                                    )),
                            )
                            .children(thinking.map(|level| {
                                div()
                                    .text_xs()
                                    .text_color(rgb(0xa9a9a9))
                                    .truncate()
                                    .max_w(px(54.))
                                    .child(level)
                            })),
                    ),
            )
            .child(self.details_context(usage, cx))
            .children(
                self.runs
                    .shown
                    .as_ref()
                    .filter(|run| !run.queued.is_empty())
                    .map(|run| {
                        section().child(heading("Queued messages")).children(
                            run.queued.iter().enumerate().map(|(index, prompt)| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(div().truncate().child(prompt.text.clone()))
                                    .child(
                                        div()
                                            .flex()
                                            .justify_between()
                                            .items_center()
                                            .gap_2()
                                            .child(muted(if prompt.steer {
                                                "Sending next"
                                            } else {
                                                "Waiting"
                                            }))
                                            .children((!prompt.steer).then(|| {
                                                self.send_now(prompt.id.clone(), index, cx)
                                            })),
                                    )
                            }),
                        )
                    }),
            )
            .children((!extensions.is_empty()).then(|| {
                section()
                    .child(heading("Extensions"))
                    .children(extensions.iter().take(20).map(|extension| {
                        detail_row("icons/details.svg", extension.name.clone())
                            .id(gpui::SharedString::from(format!(
                                "detail-extension-{}",
                                extension.name
                            )))
                            .tooltip({
                                let description = extension.description.clone();
                                move |_, cx| cx.new(|_| Tooltip::new(description.clone())).into()
                            })
                    }))
            }))
            .children(self.details_outputs(cx))
            .child(
                section()
                    .child(heading("Changes"))
                    .child(match (snapshot, changes) {
                        (None, _) => muted("Checking Git…").into_any_element(),
                        (_, None) => muted("No Git checkout").into_any_element(),
                        (_, Some(changes)) if changes.has_diff => Button::new("open-details-diff")
                            .small()
                            .ghost()
                            .w_full()
                            .justify_start()
                            .child(div().flex_1().min_w_0().truncate().child("View diff"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0xa8d7b2))
                                    .child(format!("+{}", count(Some(changes.added as u64)))),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0xe6a3a3))
                                    .child(format!("−{}", count(Some(changes.removed as u64)))),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.workspace.show_git_changes(window, cx)
                            }))
                            .into_any_element(),
                        _ => muted("No changes on this branch").into_any_element(),
                    }),
            )
            .child(self.details_tasks(snapshot, cx))
    }

    fn details_context(
        &self,
        usage: Option<chat_run::ContextUsage>,
        cx: &mut Context<HibiWindow>,
    ) -> impl IntoElement {
        let usage = usage.as_ref();
        let meter = usage.and_then(|data| {
            let tokens = data.tokens?;
            let window = data.context_window.filter(|window| *window > 0)?;
            Some((tokens as f64 / window as f64, data.estimated))
        });
        let usage_prefix = if usage.is_some_and(|data| data.estimated) {
            "≈"
        } else {
            ""
        };
        section()
            .child(
                Button::new("toggle-context-details")
                    .small()
                    .ghost()
                    .w_full()
                    .justify_start()
                    .child(div().flex_1().child(if self.details.context_open {
                        "Context  ⌄"
                    } else {
                        "Context  ›"
                    }))
                    .children(meter.map(|(fraction, estimated)| {
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(muted(format!(
                                "{}{:.0}%",
                                if estimated { "≈" } else { "" },
                                fraction * 100.
                            )))
                            .child(
                                div()
                                    .w(px(31.))
                                    .h(px(3.))
                                    .rounded_full()
                                    .bg(rgb(0x414141))
                                    .child(
                                        div()
                                            .h_full()
                                            .rounded_full()
                                            .bg(rgb(0xababab))
                                            .w(gpui::relative(fraction.min(1.) as f32)),
                                    ),
                            )
                    }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.workspace.details.context_open = !this.workspace.details.context_open;
                        cx.notify();
                    })),
            )
            .children(self.details.context_open.then(|| {
                div().px_1().flex().flex_col().gap_1().children(
                    [
                        (
                            "In context",
                            format!(
                                "{usage_prefix}{} / {}",
                                count(usage.and_then(|data| data.tokens)),
                                count(usage.and_then(|data| data.context_window))
                            ),
                        ),
                        (
                            "Input tokens",
                            count(usage.and_then(|data| data.totals.input)),
                        ),
                        (
                            "Output tokens",
                            count(usage.and_then(|data| data.totals.output)),
                        ),
                        (
                            "Cached reads",
                            count(usage.and_then(|data| data.totals.cache_read)),
                        ),
                    ]
                    .map(|(label, number)| {
                        div()
                            .flex()
                            .justify_between()
                            .gap_2()
                            .child(muted(label))
                            .child(div().text_xs().child(number))
                    }),
                )
            }))
    }

    fn details_outputs(&self, cx: &mut Context<HibiWindow>) -> Option<impl IntoElement> {
        let live = self
            .runs
            .shown
            .iter()
            .flat_map(|run| run.transcript.finished_tools().rev());
        let saved = self
            .selected
            .iter()
            .filter_map(|chat| chat.preview.as_ref()?.as_ref().ok())
            .flat_map(|preview| preview.messages.iter().rev())
            .filter_map(|message| match message {
                desktop::ChatPreviewMessage::Tool(tool) => Some(tool),
                _ => None,
            });
        let mut visited = HashSet::new();
        let outputs = live
            .chain(saved)
            .flat_map(|tool| &tool.outputs)
            .filter(|path| visited.insert(*path))
            .take(50)
            .collect::<Vec<_>>();
        if outputs.is_empty() {
            return None;
        }
        let show_all = self.details.all_outputs;
        let can_expand = outputs.len() > 5;
        Some(section().child(heading("Outputs")).children(
            outputs.into_iter().take(if show_all { 50 } else { 5 }).enumerate().map(|(index, path)| {
                let path = path.clone();
                let folder = self.working_folder().to_owned();
                Button::new(("details-output", index)).small().ghost().w_full().justify_start()
                    .tooltip(format!("Open {}", path.display()))
                    .child(
                        div().flex().items_center().gap_1().min_w_0()
                            .child(div().flex_none().child(
                                gpui_component::Icon::new(IconName::FileText).size(px(16.)),
                            ))
                            .child(div().min_w_0().truncate().child(path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned())),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(file) = workspace_output(&folder, &path) {
                            cx.open_with_system(&file);
                        } else {
                            this.workspace.composer.update(cx, |composer, cx| {
                                composer.notice("This output is missing or outside the current workspace.".into(), cx);
                            });
                        }
                    }))
            })
        ).children(can_expand.then(|| Button::new("toggle-all-outputs").small().ghost()
            .label(if show_all { "Show less" } else { "Show more" })
            .on_click(cx.listener(|this, _, _, cx| {
                this.workspace.details.all_outputs = !this.workspace.details.all_outputs;
                cx.notify();
            })))))
    }

    fn details_tasks(
        &self,
        snapshot: Option<&Snapshot>,
        cx: &mut Context<HibiWindow>,
    ) -> impl IntoElement {
        let running_jobs = snapshot.map_or(0, |data| data.running_jobs);
        let finished_jobs = snapshot.map_or(0, |data| data.finished_jobs);
        let running_tools = self
            .runs
            .shown
            .iter()
            .flat_map(|run| run.transcript.running_tools());
        let label = if running_jobs > 0 {
            format!("{running_jobs} running · {finished_jobs} finished")
        } else if finished_jobs > 0 {
            format!("{finished_jobs} finished")
        } else {
            "View tasks".into()
        };
        section()
            .child(heading("Background tasks"))
            .children(
                running_tools
                    .map(|name| detail_row("icons/monitor.svg", format!("{name} · Running"))),
            )
            .child(
                Button::new("open-details-tasks")
                    .small()
                    .ghost()
                    .w_full()
                    .justify_start()
                    .child(div().w_full().text_left().child(label))
                    .disabled(!self.has_workspace())
                    .on_click(
                        cx.listener(|this, _, window, cx| this.workspace.show_tasks(window, cx)),
                    ),
            )
    }

    pub(super) fn send_now(
        &self,
        id: String,
        index: usize,
        cx: &mut Context<HibiWindow>,
    ) -> Button {
        Button::new(("send-now", index))
            .small()
            .ghost()
            .label("Send now")
            .tooltip("Send at the next step in the current run")
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(run) = &this.workspace.runs.shown {
                    if run
                        .controls
                        .try_send(chat_run::Control::SendNow(id.clone()))
                        .is_err()
                    {
                        this.workspace.composer.update(cx, |composer, cx| {
                            composer.notice(
                                "Couldn't move this message to the front of the queue.".into(),
                                cx,
                            )
                        });
                    }
                }
            }))
    }
}

pub(super) fn workspace_output(folder: &Path, file: &Path) -> Option<PathBuf> {
    let folder = folder.canonicalize().ok()?;
    let file = folder.join(file).canonicalize().ok()?;
    (file.starts_with(folder) && file.is_file()).then_some(file)
}

fn details_width(window: &Window) -> gpui::Pixels {
    (window.viewport_size().width * 0.25).clamp(px(220.), px(280.))
}

fn icon(asset: &'static str, size: f32) -> impl IntoElement {
    gpui::svg()
        .path(asset)
        .size(px(size))
        .flex_shrink_0()
        .text_color(rgb(0xb8b8b8))
}

fn section() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .py_3()
        .border_b_1()
        .border_color(rgb(0x363636))
        .text_sm()
}

fn heading(text: &'static str) -> gpui::Div {
    div()
        .text_sm()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(text)
}

fn muted(text: impl Into<gpui::SharedString>) -> gpui::Div {
    div().text_xs().text_color(rgb(0xb0b0b0)).child(text.into())
}

fn detail_row(asset: &'static str, value: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .child(icon(asset, 15.))
        .child(div().flex_1().min_w_0().truncate().child(value.into()))
}

fn count(value: Option<u64>) -> String {
    let Some(value) = value else {
        return "–".into();
    };
    let plain = value.to_string();
    let mut grouped = String::new();
    for (index, digit) in plain.chars().enumerate() {
        if index != 0 && (plain.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn diff_counts(diff: &str) -> (usize, usize) {
    let mut in_hunk = false;
    let mut added = 0;
    let mut removed = 0;
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            in_hunk = false;
        } else if line.starts_with("@@ ") {
            in_hunk = true;
        } else if in_hunk {
            added += usize::from(line.starts_with('+'));
            removed += usize::from(line.starts_with('-'));
        }
    }
    (added, removed)
}

#[cfg(test)]
mod tests {
    use super::{diff_counts, workspace_output, Path};

    #[test]
    fn change_counts_include_diff_markers_in_actual_source_lines() {
        let diff = "diff --git a/src b/src\n--- a/src\n+++ b/src\n@@ -1 +1,2 @@\n---value\n+++value\n+return value\ndiff --git a/more b/more\n--- a/more\n+++ b/more\n@@ -2 +2 @@\n-current\n+next";
        assert_eq!(diff_counts(diff), (3, 2));
    }

    #[test]
    fn workspace_output_accepts_only_files_inside_the_folder() {
        let folder = std::env::temp_dir().join("hibiscus-details-output-test");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.txt"), "a").unwrap();
        std::fs::write(
            std::env::temp_dir().join("hibiscus-details-outside.txt"),
            "o",
        )
        .unwrap();

        assert!(workspace_output(&folder, Path::new("a.txt")).is_some());
        assert!(workspace_output(&folder, Path::new("../hibiscus-details-outside.txt")).is_none());
        assert!(workspace_output(&folder, Path::new("missing.txt")).is_none());
        assert!(workspace_output(&folder, Path::new(".")).is_none());
    }
}
