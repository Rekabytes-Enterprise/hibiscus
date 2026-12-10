use gpui::{
    div, point, prelude::*, px, rgb, AnyElement, App, Div, IntoElement, Pixels, ScrollEvent,
    ScrollHandle, SharedString, Stateful, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    scroll::{Scrollbar, ScrollbarMode},
    InteractiveElementExt as _, Sizable as _,
};
use hibiscus::desktop::{ChatCompaction, ChatPreviewMessage, ChatPreviewTool, ToolActivity};
use std::collections::HashMap;
use std::rc::Rc;

/// Toggles one tool group by key; the bool is the default open state
/// (groups with a failed tool start open, like the desktop app).
pub(super) type GroupToggle = Rc<dyn Fn(SharedString, bool, &mut Window, &mut App)>;

#[derive(Default)]
pub(super) struct LiveTranscript {
    entries: Vec<Entry>,
    streaming: bool,
}

enum Entry {
    Message(ChatPreviewMessage),
    Reasoning(String),
    Tool {
        name: String,
        activity: ToolActivity,
    },
}

#[derive(Clone, Copy)]
enum TimelineRow<'a> {
    Message(&'a ChatPreviewMessage),
    Reasoning(&'a str),
    Running(&'a str, &'a ToolActivity),
}

#[derive(Clone, Copy)]
struct ToolRow<'a> {
    name: &'a str,
    running: bool,
    failed: bool,
    activity: Option<&'a ToolActivity>,
    diff: Option<&'a str>,
}

impl<'a> TimelineRow<'a> {
    fn tool(self) -> Option<ToolRow<'a>> {
        match self {
            Self::Running(name, activity) => Some(ToolRow {
                name,
                running: true,
                failed: false,
                activity: Some(activity),
                diff: None,
            }),
            Self::Message(ChatPreviewMessage::Tool(tool)) => Some(ToolRow {
                name: &tool.name,
                running: false,
                failed: tool.failed,
                activity: tool.activity.as_ref(),
                diff: tool.diff.as_deref(),
            }),
            _ => None,
        }
    }
}
/// "Read 3 files, ran 2 commands" for a run of tool calls, mirroring the
/// desktop app's summary().
fn group_summary(rows: &[ToolRow]) -> String {
    let count = |names: &[&str]| rows.iter().filter(|row| names.contains(&row.name)).count();
    let n = |k: usize, one: &str| {
        if k == 1 {
            format!("1 {one}")
        } else {
            format!("{k} {one}s")
        }
    };
    let reads = count(&["read"]);
    let writes = count(&["write"]);
    let edits = count(&["edit", "batch_edit"]);
    let runs = count(&["bash"]);
    let goals = count(&["goal"]);
    let other = rows.len() - reads - writes - edits - runs - goals;
    let mut parts: Vec<String> = Vec::new();
    if reads > 0 {
        parts.push(format!("read {}", n(reads, "file")));
    }
    if edits > 0 {
        parts.push(format!("made {}", n(edits, "edit")));
    }
    if writes > 0 {
        parts.push(format!("wrote {}", n(writes, "file")));
    }
    if runs > 0 {
        parts.push(format!("ran {}", n(runs, "command")));
    }
    if goals > 0 {
        parts.push("updated goals".into());
    }
    if other > 0 {
        parts.push(format!("used {}", n(other, "tool")));
    }
    let text = parts.join(", ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => text,
    }
}

fn disclosure_chevron(expanded: bool) -> impl IntoElement {
    use gpui_component::{Icon, IconName};

    div().flex_none().flex().items_center().child(
        Icon::new(if expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        })
        .size(px(12.))
        .text_color(rgb(0xa8a8a8)),
    )
}

/// The compaction block: a divider, one line saying what happened, and the
/// summary as plain text. None of the replaced conversation is drawn, and
/// nothing follows until a new turn is sent.
pub(super) fn compaction_block(
    compaction: &ChatCompaction,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().h(px(1.)).bg(rgb(0x3a3a3a)))
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(rgb(0xbcbcbc))
                        .child("Conversation compacted"),
                )
                .child(div().flex_1().h(px(1.)).bg(rgb(0x3a3a3a))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .rounded_lg()
                .border_1()
                .border_color(rgb(0x363636))
                .bg(rgb(0x212121))
                .p_4()
                .child(div().text_xs().text_color(rgb(0x8f8f8f)).child(format!(
                    "{} earlier messages summarized · full transcript archived",
                    compaction.summarized
                )))
                .child(super::markdown::render(
                    "compaction",
                    0,
                    &compaction.summary,
                    window,
                    cx,
                )),
        )
        .into_any_element()
}

/// Which way an inline scroll box travels. A box with only vertical travel takes
/// the wheel's horizontal travel too, the way GPUI's scroll containers do.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Axes {
    Vertical,
    Horizontal,
    Both,
}

/// An inline box that scrolls on its own inside the chat, with a real draggable
/// scrollbar. The scrollbar overlay lives on a wrapper that does not scroll, so
/// the thumb stays put while the content moves. The area locks its axis, so a
/// vertical wheel never drags a horizontal box sideways, and it stops the wheel
/// itself while it has room, so the chat behind it stays put.
pub(super) fn scroll_box(
    key: impl Into<SharedString>,
    axes: Axes,
    window: &mut Window,
    cx: &mut App,
    fill: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> impl IntoElement + 'static {
    let id = key.into();
    // The handle has to outlive the redraw: GPUI keeps a tracked box's scroll
    // offset in its handle, so a fresh handle each redraw would jump to the top.
    let scroll = window
        .use_keyed_state(id.clone(), cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone();
    let wheel_scroll = scroll.clone();
    let area = fill(div().id(id.clone()).min_w_0())
        .when(axes != Axes::Horizontal, |this| this.overflow_y_scroll())
        .when(axes != Axes::Vertical, |this| this.overflow_x_scroll())
        .lock_scroll_axis()
        .track_scroll(&scroll)
        .on_scroll(move |event: &ScrollEvent, window, cx| {
            let scroll = &wheel_scroll;
            let delta = event.delta.pixel_delta(window.line_height());
            let travel = match axes {
                Axes::Vertical => point(px(0.), delta.y),
                Axes::Horizontal => point(delta.x, px(0.)),
                Axes::Both => delta,
            };
            // This box's own handler already moved its offset by the event, so
            // step back to where it was to see whether that moved it at all.
            let before = scroll.offset() - travel;
            let limit = scroll.max_offset();
            if consumed(before.x, limit.x, travel.x) || consumed(before.y, limit.y, travel.y) {
                cx.stop_propagation();
            }
        });
    div()
        .id(id.clone())
        .relative()
        .flex()
        .w_full()
        .min_w_0()
        .when(axes == Axes::Horizontal, |this| this.flex_row())
        .when(axes != Axes::Horizontal, |this| this.flex_col())
        .child(area)
        // The overlay lives on the wrapper, which does not scroll, so the thumb
        // stays put. Hover mode: the track appears while the pointer is on the
        // box, instead of only mid-scroll.
        .when(axes != Axes::Horizontal, |this| {
            this.child(
                div().absolute().inset_0().child(
                    Scrollbar::vertical(&scroll)
                        .mode(ScrollbarMode::Hover)
                        .id((id.clone(), 0)),
                ),
            )
        })
        .when(axes != Axes::Vertical, |this| {
            this.child(
                div().absolute().inset_0().child(
                    Scrollbar::horizontal(&scroll)
                        .mode(ScrollbarMode::Hover)
                        .id((id.clone(), 1)),
                ),
            )
        })
}

/// Whether a box that sat at `before` moved for a travel of `delta`: it still had
/// room that way. Offsets run from 0 at the start back to `-limit`.
fn consumed(before: Pixels, limit: Pixels, delta: Pixels) -> bool {
    if delta < px(0.) {
        before > -limit
    } else {
        delta > px(0.) && before < px(0.)
    }
}

fn group_row(
    key: SharedString,
    rows: &[ToolRow],
    open: &HashMap<String, bool>,
    toggle: &GroupToggle,
    children: Vec<AnyElement>,
) -> AnyElement {
    let default_open = rows.iter().any(|row| row.failed);
    let open = *open.get(key.as_str()).unwrap_or(&default_open);
    let any_running = rows.iter().any(|row| row.running);
    let head_key = key.clone();
    let head_toggle = toggle.clone();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .id(key)
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .text_xs()
                .text_color(rgb(0xd4d4d4))
                .hover(|row| row.text_color(rgb(0xf0f0f0)))
                .on_click(move |_, window, cx| {
                    head_toggle(head_key.clone(), default_open, window, cx)
                })
                .child(disclosure_chevron(open))
                .child(group_summary(rows))
                .children(any_running.then(|| div().text_color(rgb(0x9a9a9a)).child("· running"))),
        )
        .when(open, |group| {
            group.child(div().flex().flex_col().gap_2().pl_4().children(children))
        })
        .into_any_element()
}

impl LiveTranscript {
    /// Appends streamed model reasoning, kept as one growing entry.
    pub fn thinking(&mut self, delta: &str) {
        if let Some(Entry::Reasoning(text)) = self.entries.last_mut() {
            text.push_str(delta);
        } else {
            self.entries.push(Entry::Reasoning(delta.to_owned()));
        }
    }

    pub fn text(&mut self, delta: &str) {
        if self.streaming {
            if let Some(Entry::Message(ChatPreviewMessage::Assistant(text))) =
                self.entries.last_mut()
            {
                text.push_str(delta);
                return;
            }
        }
        self.entries
            .push(Entry::Message(ChatPreviewMessage::Assistant(delta.into())));
        self.streaming = true;
    }

    pub fn finish_assistant(&mut self, final_text: Option<String>) {
        if let Some(text) = final_text {
            if self.streaming {
                self.entries.pop();
            }
            if !text.is_empty() {
                self.entries
                    .push(Entry::Message(ChatPreviewMessage::Assistant(text)));
            }
        }
        self.streaming = false;
    }

    pub fn user(&mut self, text: String) {
        self.streaming = false;
        self.entries
            .push(Entry::Message(ChatPreviewMessage::User(text)));
    }

    pub fn tool_started(&mut self, name: String, activity: ToolActivity) {
        self.streaming = false;
        self.entries.push(Entry::Tool { name, activity });
    }

    pub fn tool_finished(&mut self, id: String, mut tool: ChatPreviewTool) {
        if let Some(pending) = self
            .entries
            .iter_mut()
            .rev()
            .find(|entry| matches!(entry, Entry::Tool { activity, .. } if activity.id == id))
        {
            if let (Entry::Tool { activity, .. }, Some(result)) =
                (&mut *pending, &mut tool.activity)
            {
                result.target = std::mem::take(&mut activity.target);
            }
            *pending = Entry::Message(ChatPreviewMessage::Tool(tool));
        } else {
            self.entries
                .push(Entry::Message(ChatPreviewMessage::Tool(tool)));
        }
    }

    /// Whether nothing of the turn came back: no reply text and no tool rows.
    /// The outage fallback resends the failed prompt only when this holds.
    pub fn is_empty(&self) -> bool {
        !self.entries.iter().any(|entry| {
            matches!(
                entry,
                Entry::Message(ChatPreviewMessage::Assistant(_))
                    | Entry::Message(ChatPreviewMessage::Tool(_))
                    | Entry::Tool { .. }
            )
        })
    }

    pub(super) fn finished_tools(&self) -> impl DoubleEndedIterator<Item = &ChatPreviewTool> {
        self.entries.iter().filter_map(|entry| match entry {
            Entry::Message(ChatPreviewMessage::Tool(tool)) => Some(tool),
            _ => None,
        })
    }

    pub(super) fn running_tools(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().filter_map(|entry| match entry {
            Entry::Tool { name, .. } => Some(name.as_str()),
            _ => None,
        })
    }

    pub fn render(
        &self,
        open: &HashMap<String, bool>,
        toggle: &GroupToggle,
        activity: Option<AnyElement>,
        show_thinking: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        let rows = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| show_thinking || !matches!(entry, Entry::Reasoning(_)))
            .map(|(index, entry)| {
                let row = match entry {
                    Entry::Message(message) => TimelineRow::Message(message),
                    Entry::Reasoning(text) => TimelineRow::Reasoning(text),
                    Entry::Tool { name, activity } => TimelineRow::Running(name, activity),
                };
                (index, row)
            })
            .collect::<Vec<_>>();
        div().flex().flex_col().gap_3().children(render_timeline(
            &rows,
            "live-message",
            open,
            toggle,
            activity,
            window,
            cx,
        ))
    }
}

pub(super) fn render_messages(
    items: &[(usize, &ChatPreviewMessage)],
    scope: &'static str,
    open: &HashMap<String, bool>,
    toggle: &GroupToggle,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let rows = items
        .iter()
        .map(|(index, message)| (*index, TimelineRow::Message(message)))
        .collect::<Vec<_>>();
    render_timeline(&rows, scope, open, toggle, None, window, cx)
}

fn timeline_runs<'a, 'b>(
    rows: &'a [(usize, TimelineRow<'b>)],
) -> impl Iterator<Item = &'a [(usize, TimelineRow<'b>)]> {
    rows.chunk_by(|(_, current), (_, next)| current.tool().is_some() && next.tool().is_some())
}

fn render_timeline(
    rows: &[(usize, TimelineRow<'_>)],
    scope: &'static str,
    open: &HashMap<String, bool>,
    toggle: &GroupToggle,
    mut activity: Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let mut rendered = Vec::new();
    let mut turns = rows
        .chunk_by(|_, (_, next)| !matches!(next, TimelineRow::Message(ChatPreviewMessage::User(_))))
        .peekable();
    while let Some(mut turn) = turns.next() {
        if let Some((_, TimelineRow::Message(ChatPreviewMessage::User(text)))) = turn.first() {
            rendered.push(bubble("You", div().child(text.clone()), true).into_any_element());
            turn = &turn[1..];
        }

        let mut reply = Vec::new();
        for run in timeline_runs(turn) {
            let (index, row) = run[0];
            match row {
                TimelineRow::Message(ChatPreviewMessage::Assistant(text)) => {
                    reply.push(super::markdown::render(scope, index, text, window, cx));
                }
                TimelineRow::Message(ChatPreviewMessage::Reasoning(text)) => {
                    reply.push(reasoning_row(scope, index, text, open, toggle, window, cx));
                }
                TimelineRow::Reasoning(text) => {
                    reply.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .border_l_1()
                            .border_color(rgb(0x3a3a3a))
                            .pl_3()
                            .text_xs()
                            .text_color(rgb(0x8f8f8f))
                            .child("Thinking")
                            .child(
                                div()
                                    .text_color(rgb(0x9a9a9a))
                                    .child(super::markdown::render(scope, index, text, window, cx)),
                            )
                            .into_any_element(),
                    );
                }
                _ => {
                    let tools: Vec<_> = run.iter().filter_map(|(_, row)| row.tool()).collect();
                    let mut children = run
                        .iter()
                        .zip(&tools)
                        .map(|((index, _), tool)| {
                            tool_row(tool, scope, *index, open, toggle, window, cx)
                        })
                        .collect::<Vec<_>>();
                    if children.len() > 1 {
                        reply.push(group_row(
                            format!("{scope}:tools:{index}").into(),
                            &tools,
                            open,
                            toggle,
                            children,
                        ));
                    } else {
                        reply.append(&mut children);
                    }
                }
            }
        }

        let status = if turns.peek().is_none() {
            activity.take()
        } else {
            None
        };
        if !reply.is_empty() || status.is_some() {
            let label = status.unwrap_or_else(|| "Hibi".into_any_element());
            rendered.push(
                bubble(
                    label,
                    div().min_w_0().flex().flex_col().gap_3().children(reply),
                    false,
                )
                .into_any_element(),
            );
        }
    }
    rendered.extend(activity);
    rendered
}

fn bubble(label: impl IntoElement, content: impl IntoElement, user: bool) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .when(user, |row| row.items_end())
        .child(
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(0xd7d7d7))
                .child(label),
        )
        .child(
            div()
                .text_sm()
                .line_height(px(23.))
                .min_w_0()
                .when(user, |bubble| {
                    bubble
                        .max_w(gpui::relative(0.87))
                        .bg(rgb(0x303030))
                        .rounded_lg()
                        .px_4()
                        .py_2()
                })
                .child(content),
        )
}

/// The model's reasoning for a reply: a quiet collapsed line that expands to
/// the full thought. Hidden by default so the transcript stays readable.
fn reasoning_row(
    scope: &'static str,
    index: usize,
    text: &str,
    open: &HashMap<String, bool>,
    toggle: &GroupToggle,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let key: SharedString = format!("{scope}:reasoning:{index}").into();
    let expanded = open.get(key.as_str()).copied().unwrap_or(false);
    let row_key = key.clone();
    let toggle = toggle.clone();
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .id(key)
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(rgb(0x8f8f8f))
                .cursor_pointer()
                .focusable()
                .tab_index(0)
                .hover(|row| row.text_color(rgb(0xbcbcbc)))
                .on_click(move |_, window, cx| toggle(row_key.clone(), false, window, cx))
                .child(disclosure_chevron(expanded))
                .child("Thinking"),
        )
        .when(expanded, |this| {
            this.child(
                div()
                    .border_l_1()
                    .border_color(rgb(0x3a3a3a))
                    .pl_3()
                    .text_color(rgb(0x9a9a9a))
                    .child(super::markdown::render(scope, index, text, window, cx)),
            )
        })
        .into_any_element()
}

fn tool_row(
    row: &ToolRow,
    scope: &'static str,
    index: usize,
    open: &HashMap<String, bool>,
    toggle: &GroupToggle,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let key: SharedString = row
        .activity
        .map_or_else(
            || format!("{scope}:tool:{index}"),
            |activity| format!("tool:{}", activity.id),
        )
        .into();
    let expanded = open.get(key.as_str()).copied().unwrap_or(row.failed);
    let (active, done, noun) = match row.name {
        "bash" => ("Running", "Ran", "Shell command"),
        "glob" => ("Searching", "Searched", "Files"),
        "grep" => ("Searching", "Searched", "Text"),
        "read" => ("Reading", "Read", "File"),
        "write" => ("Writing", "Wrote", "File"),
        "edit" | "batch_edit" => ("Editing", "Edited", "Files"),
        "browser" => ("Browsing", "Browsed", "Browser"),
        _ => ("Using", "Used", row.name),
    };
    let (status, color) = if row.failed {
        (format!("{done} · Failed"), 0xffb0ad)
    } else if row.running {
        (active.to_owned(), 0xbdbdbd)
    } else {
        (done.to_owned(), 0xe0e0e0)
    };
    let target = row.activity.map_or("", |activity| activity.target.as_str());
    let output = row.activity.map_or("", |activity| activity.output.as_str());
    let preview = target
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or(noun)
        .to_owned();
    let duration = row.activity.and_then(|activity| activity.duration_ms);
    let failed = row.failed;
    let running = row.running;
    let toggle = toggle.clone();
    let row_key = key.clone();
    div()
        .id(key.clone())
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child({
            let keyboard_toggle = toggle.clone();
            let keyboard_key = row_key.clone();
            div()
                .id("tool-command")
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .rounded_md()
                .px_2()
                .py_1()
                .text_sm()
                .cursor_pointer()
                .focusable()
                .tab_index(0)
                .hover(|row| row.bg(rgb(0x2b2b2b)))
                .focus(|row| row.bg(rgb(0x333333)))
                .on_click(move |_, window, cx| toggle(row_key.clone(), failed, window, cx))
                .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                    if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        keyboard_toggle(keyboard_key.clone(), failed, window, cx);
                        cx.stop_propagation();
                    }
                })
                .child(div().flex_none().text_color(rgb(color)).child(status))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(0xc2c2c2))
                        .font_family(SharedString::from("monospace"))
                        .child(preview),
                )
                .child(disclosure_chevron(expanded))
                .children(duration.filter(|ms| *ms >= 100).map(|ms| {
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(rgb(0xa8a8a8))
                        .child(format!("{:.1}s", ms as f64 / 1000.))
                }))
        })
        .when(expanded, |element| {
            element.child(
                div()
                    .min_w_0()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(0x383838))
                    .bg(rgb(0x202020))
                    .p_2()
                    .child({
                        let target = target.to_owned();
                        let output = output.to_owned();
                        let name = row.name.to_owned();
                        scroll_box(
                            format!("{key}-output"),
                            Axes::Vertical,
                            window,
                            cx,
                            move |area| {
                                area.max_h(px(224.))
                                    .text_xs()
                                    .font_family(SharedString::from("monospace"))
                                    .children((!target.is_empty()).then(|| {
                                        div()
                                            .min_w_0()
                                            .whitespace_normal()
                                            .pb_2()
                                            .text_color(rgb(0xe3e3e3))
                                            .child(if name == "bash" {
                                                format!("$ {target}")
                                            } else {
                                                target.to_owned()
                                            })
                                    }))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .whitespace_normal()
                                            .text_color(rgb(color))
                                            .child(if running {
                                                "Running…".into()
                                            } else if output.is_empty() {
                                                "No output".into()
                                            } else {
                                                output.to_owned()
                                            }),
                                    )
                            },
                        )
                    })
                    .children(
                        row.diff.filter(|diff| !diff.is_empty()).map(|diff| {
                            diff_block(format!("{key}-diff"), diff, px(224.), window, cx)
                        }),
                    )
                    .children((!running && !output.is_empty()).then(|| {
                        let output = output.to_owned();
                        div().flex().justify_end().child(
                            Button::new("copy-tool-output")
                                .small()
                                .ghost()
                                .label("Copy output")
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        output.clone(),
                                    ))
                                }),
                        )
                    })),
            )
        })
        .into_any_element()
}

pub(super) fn diff_block(
    key: impl Into<SharedString>,
    diff: &str,
    max_height: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + 'static {
    let diff = diff.to_owned();
    scroll_box(key, Axes::Both, window, cx, move |area| {
        area.max_h(max_height)
            .rounded_md()
            .bg(rgb(0x222222))
            .p_2()
            .font_family(SharedString::from("monospace"))
            .text_xs()
            .children(diff.lines().map(|line| {
                let (background, foreground) = if line.starts_with('+') && !line.starts_with("+++")
                {
                    (0x24382e, 0xc3efd0)
                } else if line.starts_with('-') && !line.starts_with("---") {
                    (0x40272a, 0xffb0ad)
                } else {
                    (0x222222, 0xc5c5c5)
                };
                div()
                    .whitespace_nowrap()
                    .bg(rgb(background))
                    .text_color(rgb(foreground))
                    .child(line.to_owned())
            }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        point, size, Modifiers, Point, ScrollDelta, ScrollEvent, ScrollHandle, TestAppContext,
        VisualTestContext,
    };

    /// The chat scroller with one inline output box in it, `content` tall.
    fn nested(
        chat: &ScrollHandle,
        content: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        div()
            .id("chat")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(chat)
            .p_2()
            .child(scroll_box("output", Axes::Vertical, window, cx, |area| {
                area.max_h(px(60.))
                    .child(div().w_full().h(content).bg(rgb(0xff0000)))
            }))
            .child(div().w_full().h(px(2000.)).bg(rgb(0x0000ff)))
            .into_any_element()
    }

    struct Chat {
        chat: ScrollHandle,
        content: Pixels,
    }

    impl Render for Chat {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            nested(&self.chat, self.content, window, cx)
        }
    }

    fn draw_chat(cx: &mut VisualTestContext, chat: &ScrollHandle, content: Pixels) {
        let chat = chat.clone();
        cx.draw(
            point(px(0.), px(0.)),
            size(px(400.), px(300.)),
            move |_window, cx| cx.new(|_| Chat { chat, content }).into_any_element(),
        );
    }

    /// Wheel at a point, then draw again so the next event sees clamped offsets.
    fn wheel_at(
        cx: &mut VisualTestContext,
        chat: &ScrollHandle,
        content: Pixels,
        at: Point<Pixels>,
        dy: f32,
    ) {
        cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            ..Default::default()
        });
        draw_chat(cx, chat, content);
    }

    fn hover(cx: &mut VisualTestContext, chat: &ScrollHandle, content: Pixels, at: Point<Pixels>) {
        draw_chat(cx, chat, content);
        cx.simulate_mouse_move(at, None, Modifiers::default());
        draw_chat(cx, chat, content);
    }

    #[test]
    fn only_consecutive_tools_group_in_chronological_order() {
        let first = ChatPreviewMessage::User("Find files".into());
        let progress = ChatPreviewMessage::Assistant("I’ll check the files.".into());
        let reply = ChatPreviewMessage::Assistant("I found the matching files.".into());
        let second = ChatPreviewMessage::User("Read one".into());
        let tool = ToolActivity::new(
            "glob",
            "glob-1",
            &serde_json::json!({"pattern":"*.rs"}),
            "",
            None,
        );
        let rows = [
            (0, TimelineRow::Message(&first)),
            (1, TimelineRow::Message(&progress)),
            (2, TimelineRow::Running("glob", &tool)),
            (3, TimelineRow::Running("read", &tool)),
            (4, TimelineRow::Message(&reply)),
            (5, TimelineRow::Running("grep", &tool)),
            (6, TimelineRow::Message(&second)),
            (7, TimelineRow::Running("read", &tool)),
        ];
        let runs = timeline_runs(&rows)
            .map(|run| run.iter().map(|(index, _)| *index).collect::<Vec<_>>())
            .collect::<Vec<_>>();
        assert_eq!(
            runs,
            vec![
                vec![0],
                vec![1],
                vec![2, 3],
                vec![4],
                vec![5],
                vec![6],
                vec![7]
            ]
        );
    }

    #[gpui::test]
    fn wheeling_inside_the_output_box_does_not_drag_the_chat(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        let chat = ScrollHandle::new();
        let inside = point(px(30.), px(30.));
        hover(cx, &chat, px(300.), inside);
        wheel_at(cx, &chat, px(300.), inside, -50.);
        assert_eq!(
            chat.offset().y,
            px(0.),
            "the box took the wheel, not the chat"
        );
        wheel_at(cx, &chat, px(300.), inside, -500.);
        assert_eq!(chat.offset().y, px(0.), "still only the box moved");
    }

    #[gpui::test]
    fn wheeling_outside_the_box_scrolls_the_chat(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        let chat = ScrollHandle::new();
        let outside = point(px(30.), px(200.));
        hover(cx, &chat, px(300.), outside);
        wheel_at(cx, &chat, px(300.), outside, -50.);
        assert_eq!(chat.offset().y, px(-50.));
    }

    #[gpui::test]
    fn a_short_output_lets_the_chat_scroll(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        let chat = ScrollHandle::new();
        let inside = point(px(30.), px(30.));
        hover(cx, &chat, px(20.), inside);
        wheel_at(cx, &chat, px(20.), inside, -50.);
        assert_eq!(chat.offset().y, px(-50.), "nothing to scroll in the box");
    }

    #[test]
    fn live_thinking_accumulates_into_one_growing_entry() {
        let mut transcript = LiveTranscript::default();
        transcript.thinking("weigh ");
        transcript.thinking("options");
        transcript.text("answer");
        transcript.thinking("more");
        assert!(
            matches!(&transcript.entries[0], Entry::Reasoning(text) if text == "weigh options")
        );
        assert!(matches!(
            &transcript.entries[1],
            Entry::Message(ChatPreviewMessage::Assistant(text)) if text == "answer"
        ));
        assert!(matches!(&transcript.entries[2], Entry::Reasoning(text) if text == "more"));
    }
}
