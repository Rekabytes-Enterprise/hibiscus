use super::*;
use gpui_component::popover::Popover;

/// One file of a git diff: its header facts and its raw lines.
struct FileDiff {
    path: String,
    status: &'static str,
    added: usize,
    removed: usize,
    text: String,
}

/// The b/ side of a `diff --git` line, quotes removed.
fn diff_git_path(line: &str) -> String {
    let rest = &line["diff --git ".len()..];
    let b = if let Some(stripped) = rest.strip_prefix('"') {
        // A quoted a/ side ends at the next quote; the b/ side follows.
        match stripped.find('"') {
            Some(end) => stripped[end + 1..].trim_start(),
            None => rest,
        }
    } else {
        rest.split_once(" b/").map(|(_, b)| b).unwrap_or(rest)
    };
    b.trim_matches('"').to_owned()
}

/// `a/x` or `"a/x y"` from a ---/+++ line; None for /dev/null.
fn header_side(raw: &str) -> Option<String> {
    let path = raw.strip_suffix('\t').unwrap_or(raw);
    if path == "/dev/null" {
        return None;
    }
    let path = if path.starts_with('"') {
        serde_json::from_str::<String>(path)
            .unwrap_or_else(|_| path[1..path.len().saturating_sub(1)].to_owned())
    } else {
        path.to_owned()
    };
    Some(
        path.strip_prefix("a/")
            .or_else(|| path.strip_prefix("b/"))
            .unwrap_or(&path)
            .to_owned(),
    )
}

/// The old and new line counts of a `@@ -a,b +c,d @@` header; 1 when missing.
fn hunk_counts(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let count = |part: &str| -> Option<usize> {
        match part.split_once(',') {
            Some((start, n)) => {
                start.parse::<usize>().ok()?;
                n.parse().ok()
            }
            None => {
                part.parse::<usize>().ok()?;
                Some(1)
            }
        }
    };
    Some((count(old)?, count(new)?))
}

/// Splits a git diff into files, porting the header rules of the Svelte
/// app's parseDiff: a `--- x` line inside a hunk is content, not a header,
/// so the lines left in the hunk are tracked. No line numbering or folding.
fn split_files(diff: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    let mut in_hunk = false;
    let mut old_left = 0usize;
    let mut new_left = 0usize;
    for line in diff.split('\n') {
        if in_hunk && (old_left > 0 || new_left > 0) {
            match line.chars().next() {
                Some('+') => {
                    if let Some(file) = files.last_mut() {
                        file.added += 1;
                    }
                    new_left = new_left.saturating_sub(1);
                    lines.push(line);
                    continue;
                }
                Some('-') => {
                    if let Some(file) = files.last_mut() {
                        file.removed += 1;
                    }
                    old_left = old_left.saturating_sub(1);
                    lines.push(line);
                    continue;
                }
                Some(' ') | None => {
                    old_left = old_left.saturating_sub(1);
                    new_left = new_left.saturating_sub(1);
                    lines.push(line);
                    continue;
                }
                Some('\\') => {
                    // "\ No newline at end of file"
                    lines.push(line);
                    continue;
                }
                _ => {}
            }
        }
        if line.starts_with("diff --git ") {
            if let Some(file) = files.last_mut() {
                file.text = lines.join("\n");
            }
            lines = vec![line];
            files.push(FileDiff {
                path: diff_git_path(line),
                status: "modified",
                added: 0,
                removed: 0,
                text: String::new(),
            });
            in_hunk = false;
            old_left = 0;
            new_left = 0;
            continue;
        }
        lines.push(line);
        let Some(file) = files.last_mut() else {
            continue;
        };
        if line.starts_with("@@") {
            if let Some((old, new)) = hunk_counts(line) {
                old_left = old;
                new_left = new;
                in_hunk = true;
            }
        } else if let Some(raw) = line.strip_prefix("--- ") {
            if header_side(raw).is_none() {
                file.status = "added";
            }
        } else if let Some(raw) = line.strip_prefix("+++ ") {
            match header_side(raw) {
                None => file.status = "deleted",
                Some(path) => file.path = path,
            }
        } else if line.starts_with("new file mode") {
            file.status = "added";
        } else if line.starts_with("deleted file mode") {
            file.status = "deleted";
        } else if let Some(path) = line.strip_prefix("rename to ") {
            file.status = "renamed";
            file.path = path.to_owned();
        }
    }
    if let Some(file) = files.last_mut() {
        file.text = lines.join("\n");
    }
    files
}

struct ChangesPanel {
    folder: PathBuf,
    changes: Option<Option<desktop::Changes>>,
    loading: bool,
    composer: Entity<Composer>,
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
    /// One file's header: path, status, counts, and the open button unless
    /// the file was deleted.
    fn file_header(
        &self,
        file: &FileDiff,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let full_path = file.path.clone();
        let path = file.path.clone();
        let folder = self.folder.clone();
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(12.))
            .child(
                div()
                    .id(("git-file-path", index))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .tooltip(move |_, cx| cx.new(|_| Tooltip::new(full_path.clone())).into())
                    .child(file.path.clone()),
            )
            .when(file.status != "modified", |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_color(rgb(0xaaaaaa))
                        .child(file.status),
                )
            })
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(0xc3efd0))
                    .child(format!("+{}", file.added)),
            )
            .child(
                div()
                    .flex_none()
                    .text_color(rgb(0xffb0ad))
                    .child(format!("\u{2212}{}", file.removed)),
            )
            .when(file.status != "deleted", |row| {
                row.child(
                    Button::new(("git-open-file", index))
                        .small()
                        .ghost()
                        .tooltip("Open file")
                        .child(
                            gpui_component::Icon::new(gpui_kit::assets::IconName::ArrowUpRight)
                                .size(px(14.)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(file) =
                                super::details::workspace_output(&folder, Path::new(&path))
                            {
                                cx.open_with_system(&file);
                            } else {
                                this.composer.update(cx, |composer, cx| {
                                    composer.notice(
                                        "That file is outside the session folder.".into(),
                                        cx,
                                    );
                                });
                            }
                        })),
                )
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
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .children(split_files(&diff).iter().enumerate().map(
                                    |(index, file)| {
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(self.file_header(file, index, cx))
                                            .child(transcript::diff_block(
                                                format!("git-changes-diff-{index}"),
                                                &file.text,
                                                max_height,
                                                window,
                                                cx,
                                            ))
                                    },
                                ))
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
        let composer = self.composer.clone();
        let panel = cx.new(|cx| {
            let mut panel = ChangesPanel {
                folder,
                changes: None,
                loading: false,
                composer,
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

#[cfg(test)]
mod tests {
    use super::split_files;

    /// The parseDiff cases from the Svelte app's diff.test.ts.
    const SAMPLE: &str = r#"diff --git a/src/a.ts b/src/a.ts
index 1111111..2222222 100644
--- a/src/a.ts
+++ b/src/a.ts
@@ -1,3 +1,3 @@
 one
-two
+TWO
 three
@@ -10,2 +10,3 @@ function f() {
 ten
--- not a header, a removed line starting with dashes
+++ not a header, an added line
+more
\ No newline at end of file
diff --git a/old.txt b/old.txt
deleted file mode 100644
--- a/old.txt
+++ /dev/null
@@ -1 +0,0 @@
-bye
diff --git a/new file.txt b/new file.txt
new file mode 100644
--- /dev/null
+++ b/new file.txt
@@ -0,0 +1 @@
+hello
diff --git a/x.ts b/y.ts
similarity 90%
rename from x.ts
rename to y.ts
"#;

    #[test]
    fn split_files_reads_paths_status_and_counts() {
        let files = split_files(SAMPLE);
        let summary: Vec<_> = files
            .iter()
            .map(|file| (file.path.as_str(), file.status, file.added, file.removed))
            .collect();
        assert_eq!(
            summary,
            [
                ("src/a.ts", "modified", 3, 2),
                ("old.txt", "deleted", 0, 1),
                ("new file.txt", "added", 1, 0),
                ("y.ts", "renamed", 0, 0),
            ]
        );
        // The --- and +++ lines inside the hunk counted as content, and each
        // file keeps its own lines for the diff block.
        assert!(files[0].text.contains("--- not a header"));
        assert!(files[0].text.contains("+++ not a header"));
        assert!(files[0].text.starts_with("diff --git a/src/a.ts"));
        assert!(!files[0].text.contains("-bye"));
        assert!(files[1].text.contains("-bye"));
        assert!(files[2].text.contains("+hello"));
        assert!(files[3].text.contains("rename to y.ts"));
    }

    #[test]
    fn split_files_of_an_empty_diff_is_empty() {
        assert!(split_files("").is_empty());
    }
}
