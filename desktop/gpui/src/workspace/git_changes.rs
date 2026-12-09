use super::*;
use gpui_component::popover::Popover;

struct ChangesPanel {
    folder: PathBuf,
    changes: Option<Option<desktop::Changes>>,
    loading: bool,
}

impl ChangesPanel {
    fn load(&mut self, base: Option<String>, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        let folder = self.folder.clone();
        let load = cx
            .background_executor()
            .spawn(async move { desktop::git_changes(&folder, base.as_deref()) });
        cx.spawn(async move |view, cx| {
            let changes = load.await;
            let _ = view.update(cx, |panel, cx| {
                panel.changes = Some(changes);
                panel.loading = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn base_picker(&self, changes: &desktop::Changes, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let branches = changes.bases.clone();
        let current = changes.base.clone();
        Popover::new("git-base-picker")
            .trigger(
                Button::new("git-base")
                    .small()
                    .ghost()
                    .label(format!("Base: {}", current.as_deref().unwrap_or("HEAD")))
                    .disabled(self.loading || branches.is_empty()),
            )
            .content(move |_, _, _| {
                let selection = current.clone();
                let view = view.clone();
                div()
                    .id("git-base-list")
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .w(px(240.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(branches.iter().enumerate().map(|(index, branch)| {
                        let branch = branch.clone();
                        let view = view.clone();
                        Button::new(("git-branch", index))
                            .small()
                            .ghost()
                            .justify_start()
                            .selected(selection.as_ref() == Some(&branch))
                            .child(div().truncate().child(branch.clone()))
                            .on_click(move |_, _, cx| {
                                view.update(cx, |panel, cx| panel.load(Some(branch.clone()), cx));
                            })
                    }))
            })
    }
}

impl Render for ChangesPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .truncate()
                    .text_xs()
                    .text_color(rgb(0xb3b3b3))
                    .child(self.folder.display().to_string()),
            )
            .child(match &self.changes {
                None => sidebar_note("Loading changes…".into()).into_any_element(),
                Some(None) => div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(sidebar_note("No Git working tree here.".into()))
                    .child(
                        Button::new("retry-git-changes")
                            .small()
                            .ghost()
                            .label("Refresh")
                            .disabled(self.loading)
                            .on_click(cx.listener(|this, _, _, cx| this.load(None, cx))),
                    )
                    .into_any_element(),
                Some(Some(changes)) => {
                    let base = changes.base.clone();
                    let max_height = (window.viewport_size().height - px(230.)).max(px(100.));
                    let diff = changes
                        .diff
                        .lines()
                        .take(500)
                        .collect::<Vec<_>>()
                        .join("\n");
                    let truncated =
                        changes.truncated || diff.len() < changes.diff.trim_end_matches('\n').len();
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
                                    div().min_w_0().truncate().text_sm().child(
                                        changes
                                            .branch
                                            .clone()
                                            .unwrap_or_else(|| "Detached HEAD".into()),
                                    ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(self.base_picker(changes, cx))
                                        .child(
                                            Button::new("refresh-git-changes")
                                                .small()
                                                .ghost()
                                                .label("Refresh")
                                                .disabled(self.loading)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.load(base.clone(), cx)
                                                })),
                                        ),
                                ),
                        )
                        .child(if diff.is_empty() {
                            sidebar_note("No changes against this base.".into()).into_any_element()
                        } else {
                            transcript::diff_block(
                                "git-changes-diff",
                                &diff,
                                max_height,
                                window,
                                cx,
                            )
                            .into_any_element()
                        })
                        .children(
                            truncated.then(|| {
                                sidebar_note("Showing the first part of this diff.".into())
                            }),
                        )
                        .into_any_element()
                }
            })
    }
}

impl Workspace {
    pub(super) fn show_git_changes(&self, window: &mut Window, cx: &mut Context<HibiWindow>) {
        let folder = self.working_folder().to_owned();
        let panel = cx.new(|cx| {
            let mut panel = ChangesPanel {
                folder,
                changes: None,
                loading: false,
            };
            panel.load(None, cx);
            panel
        });
        window.open_dialog(cx, move |dialog, window, _| {
            dialog
                .title("Changes")
                .width(px(680.).min(window.viewport_size().width - px(40.)))
                .child(panel.clone())
        });
    }
}
