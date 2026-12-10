use super::{
    attachments::{self, Attachment},
    chat_run::{ContextUsage, Model, ModelCatalog},
};
use gpui::{
    div, img, prelude::*, px, rgb, AnyElement, App, ClipboardEntry, ClipboardItem, Context, Entity,
    EventEmitter, IntoElement, SharedString, Subscription, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{Enter, InputEvent, InputState, Textarea, TextareaState},
    theme::ActiveTheme,
    tooltip::Tooltip,
    Disableable as _, Icon, Sizable as _,
};
use gpui_kit::assets::IconName;
use hibiscus::desktop::RekaWindow;
use std::path::PathBuf;

mod picker;
#[cfg(test)]
mod uat_2a;
#[cfg(test)]
mod uat_2b;
use picker::PickerPage;

gpui::actions!(
    hibi_composer,
    [
        SendMessage,
        AcceptCommand,
        PickerNext,
        PickerPrevious,
        PickerAccept
    ]
);

/// What accepting a suggested command does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CommandKind {
    /// Put the command in the draft, with a space for its argument.
    Fill,
    /// Open the memories modal.
    Memories,
}

struct Command {
    name: &'static str,
    hint: &'static str,
    kind: CommandKind,
}

/// The commands the composer offers. Only ones the desktop can actually run:
/// the rest of the engine's slash commands belong to the terminal.
const COMMANDS: &[Command] = &[
    Command {
        name: "/compact",
        hint: "[instructions]",
        kind: CommandKind::Fill,
    },
    Command {
        name: "/memories",
        hint: "saved memory",
        kind: CommandKind::Memories,
    },
];

/// The commands the draft is a prefix of. Nothing is offered before the slash.
fn suggestions(text: &str) -> Vec<&'static Command> {
    if !text.starts_with('/') {
        return Vec::new();
    }
    COMMANDS
        .iter()
        .filter(|command| command.name.starts_with(text))
        .collect()
}

pub(super) fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        gpui::KeyBinding::new("enter", SendMessage, Some("HibiComposer > Input")),
        gpui::KeyBinding::new(
            "shift-enter",
            Enter {
                secondary: false,
                shift: true,
            },
            Some("HibiComposer > Input"),
        ),
        // The input binds Tab to indent. This binding is more specific and only
        // matches while a command is offered, so Tab indents as usual otherwise.
        gpui::KeyBinding::new(
            "tab",
            AcceptCommand,
            Some("HibiComposer && command_suggested"),
        ),
        // The model picker's search field owns the ordinary input keys; these
        // more specific bindings drive the list while the picker is open.
        gpui::KeyBinding::new("down", PickerNext, Some("HibiModelPicker && picking")),
        gpui::KeyBinding::new("up", PickerPrevious, Some("HibiModelPicker && picking")),
        gpui::KeyBinding::new("enter", PickerAccept, Some("HibiModelPicker && picking")),
    ]);
}

pub(super) enum Action {
    Send {
        text: String,
        attachments: Vec<Attachment>,
        thinking: Option<String>,
        /// Clear the draft and attachments once the engine accepts the
        /// prompt. False for a resend, which didn't come from the draft.
        clear_draft: bool,
    },
    Stop,
    Queue(String),
    LoadModels,
    SelectModel(Model),
    DetailsChanged,
    OpenMemories,
}

pub(super) struct Composer {
    draft: Entity<TextareaState>,
    suggestion: usize,
    picker_search: Entity<InputState>,
    picker_provider: Option<String>,
    picker_index: usize,
    attachments: Vec<Attachment>,
    file_picker: Option<Task<()>>,
    running: bool,
    queue_ready: bool,
    queue_pending: bool,
    waiting: bool,
    rejected: Vec<String>,
    notice: Option<String>,
    /// A Rooxcode outage ended the run: the inner Option is the failed prompt
    /// to resend, when nothing came back and it had no attachments. Cleared
    /// wherever the notice is cleared.
    outage: Option<Option<String>>,
    /// A notice for the run about to start, which `started` shows instead of
    /// clearing the notice line.
    next_notice: Option<String>,
    account_limit: Option<Option<u64>>,
    /// Which Rooxcode windows are full, loaded when the limit arrives.
    limit_five_hours: Option<RekaWindow>,
    limit_week: Option<RekaWindow>,
    /// Unix seconds when the limit arrived, the Svelte notice's observedAt.
    limit_observed: Option<i64>,
    context: Option<ContextUsage>,
    inline_context: bool,
    model: Option<Model>,
    picker_page: Option<PickerPage>,
    thinking: Option<String>,
    saved_thinking: Option<String>,
    catalog: Option<Result<ModelCatalog, String>>,
    effort_thumb: f32,
    effort_thumb_anim: Option<Task<()>>,
    _changes: Subscription,
    _picker_changes: Subscription,
}

impl EventEmitter<Action> for Composer {}

impl Composer {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("Message Hibi…")
        });
        let changes = cx.subscribe(&draft, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        let picker_search = cx.new(|cx| InputState::new(window, cx).placeholder("Search models…"));
        let picker_changes = cx.subscribe(&picker_search, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.picker_index = 0;
                cx.notify();
            }
        });
        Self {
            draft,
            suggestion: 0,
            picker_search,
            picker_provider: None,
            picker_index: 0,
            attachments: Vec::new(),
            file_picker: None,
            running: false,
            queue_ready: false,
            queue_pending: false,
            waiting: false,
            rejected: Vec::new(),
            notice: None,
            outage: None,
            next_notice: None,
            account_limit: None,
            limit_five_hours: None,
            limit_week: None,
            limit_observed: None,
            context: None,
            inline_context: true,
            model: None,
            picker_page: None,
            thinking: None,
            saved_thinking: None,
            catalog: None,
            effort_thumb: 0.,
            effort_thumb_anim: None,
            _changes: changes,
            _picker_changes: picker_changes,
        }
    }

    /// The commands offered for the current draft.
    fn suggested(&self, cx: &App) -> Vec<&'static Command> {
        suggestions(self.draft.read(cx).value().as_str())
    }

    /// Runs the highlighted command: fills the draft, or opens what it names.
    fn accept_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.suggested(cx);
        let Some(command) = list.get(self.suggestion.min(list.len().saturating_sub(1))) else {
            return;
        };
        let text = match command.kind {
            CommandKind::Fill => format!("{} ", command.name),
            CommandKind::Memories => {
                cx.emit(Action::OpenMemories);
                String::new()
            }
        };
        self.draft.update(cx, |draft, cx| {
            draft.set_value(text, window, cx);
        });
        self.suggestion = 0;
        self.focus(window, cx);
        cx.notify();
    }

    /// One row per offered command. The highlighted row carries the Tab badge.
    fn suggestion_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let list = self.suggested(cx);
        let selected = self.suggestion.min(list.len().saturating_sub(1));
        list.iter()
            .enumerate()
            .map(|(index, command)| {
                let active = index == selected;
                div()
                    .id(("command-suggestion", index))
                    .flex()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(if active { 0x5a5a5a } else { 0x3d3d3d }))
                    .bg(rgb(if active { 0x2e2e2e } else { 0x242424 }))
                    .px_3()
                    .py_2()
                    .text_xs()
                    .cursor_pointer()
                    .focusable()
                    .tab_index(0)
                    .hover(|row| row.bg(rgb(0x333333)))
                    .child(
                        div()
                            .flex_none()
                            .font_family(SharedString::from("monospace"))
                            .text_color(rgb(0xe8e8e8))
                            .child(command.name),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(0x8f8f8f))
                            .child(command.hint),
                    )
                    .children(active.then(|| {
                        div()
                            .flex_none()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgb(0x454545))
                            .bg(rgb(0x2c2c2c))
                            .px(px(5.))
                            .py(px(1.))
                            .text_color(rgb(0xa8a8a8))
                            .child("Tab")
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.suggestion = index;
                        this.accept_suggestion(window, cx);
                    }))
                    .into_any_element()
            })
            .collect()
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // While the suggestion shows, Enter completes it rather than sending a
        // half-typed command.
        if !self.suggested(cx).is_empty() {
            self.accept_suggestion(window, cx);
            return;
        }
        let text = self.draft.read(cx).value().to_string();
        if self.running {
            if self.queue_ready && !self.queue_pending && !text.trim().is_empty() {
                self.queue_pending = true;
                cx.emit(Action::Queue(text));
                cx.notify();
            }
        } else if self.file_picker.is_none()
            && (!text.trim().is_empty() || !self.attachments.is_empty())
        {
            cx.emit(Action::Send {
                text,
                attachments: self.attachments.clone(),
                thinking: self.thinking.clone(),
                clear_draft: true,
            });
        }
    }

    fn choose_files(&mut self, cx: &mut Context<Self>) {
        if self.file_picker.is_some() || self.running {
            return;
        }
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach PDFs or images".into()),
        });
        self.file_picker = Some(cx.spawn(async move |view, cx| {
            let result = picker.await;
            let _ = view.update(cx, |this, cx| {
                this.file_picker.take();
                match result {
                    Ok(Ok(Some(files))) => {
                        this.notice = None;
                        this.add_attachments(files, cx);
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        this.notice = Some(format!("Couldn't open the file picker. {error}"))
                    }
                    Err(_) => {
                        this.notice = Some("The attachment picker closed unexpectedly.".into())
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The attachment checks shared by the file picker and paste: skip paths
    /// already attached, respect the four-per-kind limit, and surface the
    /// limit or format notice. Returns whether any path was a supported PDF
    /// or image.
    fn add_attachments(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) -> bool {
        let mut supported = false;
        for file in paths {
            match Attachment::from_path(file) {
                Ok(item) if self.attachments.iter().any(|old| old.path == item.path) => {
                    supported = true;
                }
                Ok(item) if item.can_add(&self.attachments) => {
                    supported = true;
                    self.attachments.push(item);
                }
                Ok(_) => {
                    supported = true;
                    self.notice = Some("Attach up to four PDFs and four images.".into());
                }
                Err(error) => self.notice = Some(error),
            }
        }
        cx.notify();
        supported
    }

    /// Attach pasted files and clipboard images; anything else falls through
    /// to the ordinary text paste. Like the `+` button, paste attaches nothing
    /// while a run is going.
    fn paste(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        if self.running {
            return false;
        }
        let mut paths = Vec::new();
        for entry in item.entries() {
            match entry {
                // Other copied files paste as text, as in the Svelte composer.
                ClipboardEntry::ExternalPaths(files) => paths.extend(
                    files
                        .0
                        .iter()
                        .filter(|path| Attachment::from_path(path.to_path_buf()).is_ok())
                        .cloned(),
                ),
                ClipboardEntry::Image(image) => match attachments::from_clipboard_image(image) {
                    Ok(attachment) => paths.push(attachment.path),
                    Err(error) => self.notice = Some(error),
                },
                ClipboardEntry::String(_) => {}
            }
        }
        if paths.is_empty() {
            // An unsupported image still earns its error notice.
            cx.notify();
            return false;
        }
        self.notice = None;
        self.add_attachments(paths, cx)
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.update(cx, |draft, cx| draft.focus(window, cx));
    }

    pub(super) fn started(&mut self, cx: &mut Context<Self>) {
        self.running = true;
        self.queue_ready = false;
        self.queue_pending = false;
        self.waiting = false;
        self.picker_page = None;
        self.notice = self.next_notice.take();
        self.outage = None;
        self.account_limit = None;
        self.limit_five_hours = None;
        self.limit_week = None;
        self.limit_observed = None;
        cx.notify();
    }

    pub(super) fn finished(
        &mut self,
        notice: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_running = std::mem::replace(&mut self.running, false);
        self.queue_ready = false;
        self.queue_pending = false;
        self.waiting = false;
        if !was_running && notice.is_none() {
            self.rejected.clear();
            self.file_picker.take();
            self.attachments.clear();
            self.draft
                .update(cx, |draft, cx| draft.set_value("", window, cx));
        }
        self.notice = notice;
        self.outage = None;
        cx.notify();
    }
    pub(super) fn accepted(
        &mut self,
        clear_draft: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.queue_ready = true;
        if clear_draft {
            self.attachments.clear();
            self.draft
                .update(cx, |draft, cx| draft.set_value("", window, cx));
        }
        cx.notify();
    }

    pub(super) fn queue_reply(
        &mut self,
        reply: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.queue_pending = false;
        match reply {
            Ok(()) => {
                self.notice = None;
                self.draft
                    .update(cx, |draft, cx| draft.set_value("", window, cx));
                self.focus(window, cx);
            }
            Err(error) => self.notice = Some(error),
        }
        cx.notify();
    }

    pub(super) fn notice(&mut self, notice: String, cx: &mut Context<Self>) {
        self.notice = Some(notice);
        cx.notify();
    }

    /// A Rooxcode outage ended the run. `resend` is the failed prompt when
    /// nothing came back and it had no attachments.
    pub(super) fn outage(&mut self, resend: Option<String>, cx: &mut Context<Self>) {
        self.outage = Some(resend);
        cx.notify();
    }

    /// The first model another provider offers, for when Rooxcode is down.
    fn outage_fallback(&self) -> Option<Model> {
        let catalog = self.catalog.as_ref()?.as_ref().ok()?;
        catalog
            .models
            .iter()
            .find(|entry| entry.model.provider != "rooxcode")
            .map(|entry| entry.model.clone())
    }

    /// Switch to the outage fallback and resend the failed prompt when there
    /// is one. The resend leaves the draft alone, and its run keeps the
    /// switch notice: `started` shows `next_notice` instead of clearing it.
    fn switch_outage_model(&mut self, cx: &mut Context<Self>) {
        let Some(fallback) = self.outage_fallback() else {
            return;
        };
        let resend = self.outage.take().flatten();
        self.choose_model(fallback.clone(), cx);
        let notice = format!(
            "Rooxcode is unavailable, so this session switched to {}/{}. Use the model button to change it.",
            fallback.provider, fallback.id
        );
        if let Some(text) = resend {
            self.next_notice = Some(notice.clone());
            cx.emit(Action::Send {
                text,
                attachments: Vec::new(),
                thinking: self.thinking.clone(),
                clear_draft: false,
            });
        }
        self.notice = Some(notice);
        cx.notify();
    }

    pub(super) fn rejected(&mut self, text: String, cx: &mut Context<Self>) {
        self.rejected.push(text);
        cx.notify();
    }

    pub(super) fn waiting(&mut self, waiting: bool, cx: &mut Context<Self>) {
        self.waiting = waiting;
        cx.notify();
    }

    pub(super) fn context(&mut self, context: Option<ContextUsage>, cx: &mut Context<Self>) {
        self.context = context;
        cx.notify();
    }

    pub(super) fn account_limit(&mut self, retry: Option<u64>, cx: &mut Context<Self>) {
        self.account_limit = Some(retry);
        self.limit_observed = Some(unix_now());
        self.limit_five_hours = None;
        self.limit_week = None;
        cx.notify();
    }

    /// The loaded Rooxcode windows behind the account-limit banner. A failed
    /// load never calls this, so the defaults stay.
    pub(super) fn limit_usage(
        &mut self,
        five_hours: Option<RekaWindow>,
        week: Option<RekaWindow>,
        cx: &mut Context<Self>,
    ) {
        self.limit_five_hours = five_hours;
        self.limit_week = week;
        cx.notify();
    }

    pub(super) fn set_inline_context(&mut self, inline: bool, cx: &mut Context<Self>) {
        if self.inline_context != inline {
            self.inline_context = inline;
            cx.notify();
        }
    }

    pub(super) fn current_model(&self) -> Option<&Model> {
        self.model.as_ref()
    }

    pub(super) fn extensions(&self) -> &[super::chat_run::ExtensionCommand] {
        self.catalog
            .as_ref()
            .and_then(|catalog| catalog.as_ref().ok())
            .map_or(&[], |catalog| catalog.extensions.as_slice())
    }

    pub(super) fn context_usage(&self) -> Option<ContextUsage> {
        let catalog = self
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.as_ref().ok());
        let mut usage = self
            .context
            .as_ref()
            .or_else(|| catalog?.context.as_ref())?
            .clone();
        if let Some(selected) = catalog.and_then(|catalog| {
            catalog
                .models
                .iter()
                .find(|entry| Some(&entry.model) == self.model.as_ref())
        }) {
            if selected.context_window != usage.context_window {
                usage.estimated = true;
                usage.context_window = selected.context_window;
            }
        }
        Some(usage)
    }

    fn context_label(&self) -> Option<String> {
        if !self.inline_context {
            return None;
        }
        let usage = self.context_usage()?;
        let window = usage.context_window.filter(|window| *window != 0)?;
        let tokens = usage.tokens?;
        Some(format!(
            "{}{:.0}% context",
            if usage.estimated { "≈" } else { "" },
            100.0 * tokens as f64 / window as f64
        ))
    }

    pub(super) fn reset_model(&mut self, cx: &mut Context<Self>) {
        self.picker_page = None;
        self.catalog = None;
        self.context = None;
        self.account_limit = None;
        self.limit_five_hours = None;
        self.limit_week = None;
        self.limit_observed = None;
        self.outage = None;
        self.show_model(None, None, cx);
    }

    pub(super) fn show_model(
        &mut self,
        model: Option<(String, String)>,
        thinking: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.model = model.map(|(provider, id)| Model { provider, id });
        self.thinking = None;
        self.saved_thinking = thinking;
        cx.notify();
    }

    pub(super) fn models_loaded(
        &mut self,
        result: Result<ModelCatalog, String>,
        cx: &mut Context<Self>,
    ) {
        if let Ok(catalog) = &result {
            if self.model.is_none() {
                self.model = catalog.current.clone();
            }
        }
        self.catalog = Some(result);
        if self
            .thinking
            .as_ref()
            .is_some_and(|level| !self.thinking_levels().contains(level))
            && self.catalog.as_ref().is_some_and(Result::is_ok)
        {
            self.thinking = None;
            self.notice =
                Some("That thinking level is no longer available. Using the model default.".into());
        }
        cx.notify();
    }

    fn choose_model(&mut self, model: Model, cx: &mut Context<Self>) {
        if self.model.as_ref() != Some(&model) {
            self.thinking = None;
            self.saved_thinking = None;
            self.effort_thumb_anim = None;
            self.effort_thumb = 0.;
        }
        self.model = Some(model.clone());
        cx.emit(Action::SelectModel(model));
        cx.notify();
    }

    fn thinking_levels(&self) -> &[String] {
        self.catalog
            .as_ref()
            .and_then(|result| result.as_ref().ok())
            .and_then(|catalog| {
                let model = self.model.as_ref()?;
                catalog.models.iter().find(|entry| &entry.model == model)
            })
            .map_or(&[], |entry| entry.thinking_levels.as_slice())
    }

    pub(super) fn current_thinking(&self) -> Option<&str> {
        let levels = self.thinking_levels();
        let catalog = self
            .catalog
            .as_ref()
            .and_then(|result| result.as_ref().ok());
        self.thinking
            .as_deref()
            .or(self
                .saved_thinking
                .as_deref()
                .filter(|level| levels.is_empty() || levels.iter().any(|choice| choice == level)))
            .or_else(|| {
                let catalog = catalog?;
                (catalog.current == self.model)
                    .then_some(catalog.thinking.as_deref())
                    .flatten()
                    .filter(|level| levels.iter().any(|choice| choice == level))
            })
            .or_else(|| levels.first().map(String::as_str))
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_secs() as i64)
        .unwrap_or(0)
}

/// "3h 20m" / "12m" for a retry duration.
fn retry_duration(seconds: u64) -> String {
    let minutes = seconds.div_ceil(60);
    if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

fn retry_message(seconds: Option<u64>) -> String {
    match seconds {
        None => "Try again later.".into(),
        Some(0) => "You can try again now.".into(),
        Some(seconds) => format!("Try again in {}.", retry_duration(seconds)),
    }
}

/// Which Rooxcode windows are full, as the Svelte usage notice titles it.
fn limit_title(five_hours_full: bool, week_full: bool) -> &'static str {
    match (five_hours_full, week_full) {
        (true, true) => "5-hour and weekly limits reached",
        (false, true) => "Weekly usage limit reached",
        (true, false) => "5-hour usage limit reached",
        (false, false) => "Rooxcode usage limit reached",
    }
}

/// Seconds until there is room again: Retry-After when the engine gave one,
/// else the latest drops_at of the full windows, kept only when it is in the
/// future and no more than 7 days ahead.
fn refresh_in(
    retry: Option<u64>,
    five_hours: Option<&RekaWindow>,
    week: Option<&RekaWindow>,
    now: i64,
) -> Option<u64> {
    if let Some(retry) = retry.filter(|seconds| *seconds > 0) {
        return Some(retry);
    }
    let mut latest = None;
    for window in [five_hours, week].into_iter().flatten() {
        if window.percent != 100 {
            continue;
        }
        let Some(drops_at) = window.drops_at else {
            continue;
        };
        if drops_at > now && drops_at <= now + 604_800 {
            latest = Some(latest.map_or(drops_at, |old: i64| old.max(drops_at)));
        }
    }
    latest.map(|drops_at| (drops_at - now) as u64)
}

/// The outage link's text, as the Svelte ChatView words it.
fn outage_label(fallback: &Model, resend: bool) -> String {
    let model = format!("{}/{}", fallback.provider, fallback.id);
    if resend {
        format!("Switch to {model} and send again")
    } else {
        format!("Switch to {model}")
    }
}

/// Rooxcode errors that mean the gateway or its upstream is down, the same
/// rule as the Svelte app's DOWN, without a regex dependency.
pub(super) fn is_outage(error: &str) -> bool {
    if let Some(rest) = error.strip_prefix("Rooxcode HTTP 5") {
        let bytes = rest.as_bytes();
        return bytes.len() >= 3
            && bytes[0].is_ascii_digit()
            && bytes[1].is_ascii_digit()
            && bytes[2] == b':';
    }
    error.starts_with("Rooxcode model discovery failed")
}

fn notice_text(
    account_limit: Option<Option<u64>>,
    notice: Option<&str>,
    five_hours: Option<&RekaWindow>,
    week: Option<&RekaWindow>,
    observed: Option<i64>,
    now: i64,
) -> Option<(&'static str, Option<String>)> {
    if let Some(retry) = account_limit {
        let title = limit_title(
            five_hours.is_some_and(|window| window.percent == 100),
            week.is_some_and(|window| window.percent == 100),
        );
        // The refresh time is fixed when the limit arrives, as Svelte's
        // refreshAt is; what's left of it counts from now.
        let observed = observed.unwrap_or(now);
        let body = refresh_in(retry, five_hours, week, observed)
            .map(|seconds| seconds as i64 - (now - observed))
            .filter(|left| *left > 0)
            .map(|left| format!("Room again in {}", retry_duration(left as u64)));
        return Some((title, body));
    }
    let notice = notice?;
    if notice.starts_with("Rooxcode HTTP 429: rate limit or shared capacity is exhausted")
        || notice.starts_with("Rooxcode HTTP 429: a temporary request rate limit was reached")
    {
        let retry = notice.split_once("Retry-After: ").and_then(|(_, value)| {
            value
                .split_once(" seconds")
                .and_then(|(seconds, _)| seconds.parse().ok())
        });
        Some(("Rooxcode is limiting requests", Some(retry_message(retry))))
    } else {
        Some(("Chat status", Some(notice.into())))
    }
}

impl Composer {
    fn notice_banner(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (title, body) = notice_text(
            self.account_limit,
            self.notice.as_deref(),
            self.limit_five_hours.as_ref(),
            self.limit_week.as_ref(),
            self.limit_observed,
            unix_now(),
        )?;
        Some(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .rounded_lg()
                .border_1()
                .border_color(rgb(0x49423b))
                .bg(rgb(0x282522))
                .px_3()
                .py_2()
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xeee1d0))
                                        .child(title),
                                )
                                .children(body.map(|body| {
                                    div().text_sm().text_color(rgb(0xcac1b8)).child(body)
                                }))
                                .children(self.outage_link(cx)),
                        )
                        .child(
                            Button::new("dismiss-chat-notice")
                                .small()
                                .ghost()
                                .label("×")
                                .tooltip("Dismiss")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.account_limit = None;
                                    this.limit_five_hours = None;
                                    this.limit_week = None;
                                    this.limit_observed = None;
                                    this.notice = None;
                                    this.outage = None;
                                    cx.notify();
                                })),
                        ),
                )
                .children(self.account_limit.is_some().then(|| {
                    div().w_full().flex().child(
                        Button::new("manage-rooxcode-usage")
                            .small()
                            .outline()
                            .label("Get more usage")
                            .on_click(|_, _, cx| cx.open_url("https://rooxcode.reka-bytes.my")),
                    )
                })),
        )
    }

    /// The outage fallback link under the notice body: switch to the first
    /// model another provider offers, resending the failed prompt when
    /// nothing came back.
    fn outage_link(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let resend = self.outage.as_ref()?;
        let fallback = self.outage_fallback()?;
        let label = outage_label(&fallback, resend.is_some());
        Some(
            div()
                .id("outage-switch-model")
                .debug_selector(|| "outage-switch-model".into())
                .w_full()
                .flex()
                .child(
                    Button::new("outage-switch-model-button")
                        .small()
                        .ghost()
                        .label(label)
                        .text_size(px(14.))
                        .text_color(cx.theme().colors.primary)
                        .justify_start()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.switch_outage_model(cx);
                        })),
                ),
        )
    }
}

impl Composer {
    /// Attachments the way the Svelte composer shows them: images as 56 px
    /// thumbnails in one wrapping row, then PDFs as file chips in another.
    /// Indices stay indices into `self.attachments`, so each remove button
    /// keeps working whichever row it sits in.
    fn attachment_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let images: Vec<_> = self
            .attachments
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.is_pdf())
            .collect();
        if !images.is_empty() {
            rows.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .px_1()
                    .pb_1()
                    .children(images.into_iter().map(|(index, item)| {
                        let name = item.name.clone();
                        div()
                            .id(("attachment-image", index))
                            .debug_selector(move || format!("attachment-image-{index}"))
                            .relative()
                            .flex_none()
                            .size(px(56.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(rgb(0x515151))
                            .child(
                                img(item.path.clone())
                                    .w_full()
                                    .h_full()
                                    .object_fit(gpui::ObjectFit::Cover)
                                    .rounded(px(7.)),
                            )
                            .tooltip(move |_, cx| cx.new(|_| Tooltip::new(name.clone())).into())
                            .when(!self.running, |thumb| {
                                thumb.child(
                                    remove_attachment_button(index, "image", 12., cx)
                                        .absolute()
                                        .top(px(-6.))
                                        .right(px(-6.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(20.))
                                        .rounded_full()
                                        .bg(rgb(0x292929))
                                        .border_1()
                                        .border_color(rgb(0x515151))
                                        .hover(|style| style.bg(rgb(0x3b3b3b))),
                                )
                            })
                            .into_any_element()
                    }))
                    .into_any_element(),
            );
        }
        let pdfs: Vec<_> = self
            .attachments
            .iter()
            .enumerate()
            .filter(|(_, item)| item.is_pdf())
            .collect();
        if !pdfs.is_empty() {
            rows.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .px_1()
                    .pb_1()
                    .children(pdfs.into_iter().map(|(index, item)| {
                        let name = item.name.clone();
                        div()
                            .id(("attachment-pdf", index))
                            .debug_selector(move || format!("attachment-pdf-{index}"))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .max_w(px(220.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(0x515151))
                            .px(px(6.))
                            .py(px(2.))
                            .text_size(px(12.))
                            .child(
                                div()
                                    .flex_none()
                                    .child(Icon::new(IconName::FileText).size(px(15.))),
                            )
                            .child(
                                div()
                                    .id(("attachment-name", index))
                                    .min_w_0()
                                    .truncate()
                                    .debug_selector(move || format!("attachment-name-{index}"))
                                    .tooltip(move |_, cx| {
                                        cx.new(|_| Tooltip::new(name.clone())).into()
                                    })
                                    .child(item.name.clone()),
                            )
                            .when(!self.running, |chip| {
                                chip.child(
                                    remove_attachment_button(index, "pdf", 13., cx)
                                        .flex_none()
                                        .hover(|style| style.text_color(rgb(0xffffff))),
                                )
                            })
                            .into_any_element()
                    }))
                    .into_any_element(),
            );
        }
        rows
    }
}

/// The remove button both attachment kinds share: click, Enter or Space
/// removes the attachment at `index`. Callers add their own placement.
fn remove_attachment_button(
    index: usize,
    kind: &'static str,
    icon: f32,
    cx: &mut Context<Composer>,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(("remove-attachment", index))
        .debug_selector(move || format!("remove-attachment-{kind}-{index}"))
        .cursor_pointer()
        .focusable()
        .tab_index(0)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.attachments.remove(index);
            cx.notify();
        }))
        .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, _, cx| {
            if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                this.attachments.remove(index);
                cx.notify();
            }
        }))
        .tooltip(|_, cx| cx.new(|_| Tooltip::new("Remove")).into())
        .child(Icon::new(IconName::X).size(px(icon)))
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_text = !self.draft.read(cx).value().trim().is_empty();
        let show_suggestions = !self.suggested(cx).is_empty();
        let active = if self.running {
            self.queue_ready && !self.queue_pending && has_text
        } else {
            self.file_picker.is_none() && (has_text || !self.attachments.is_empty())
        };
        let can_attach = !self.running && self.file_picker.is_none();
        div()
            .key_context(if show_suggestions {
                "HibiComposer command_suggested"
            } else {
                "HibiComposer"
            })
            .on_action(cx.listener(|this, _: &SendMessage, window, cx| {
                this.submit(window, cx)
            }))
            .on_action(cx.listener(|this, _: &AcceptCommand, window, cx| {
                this.accept_suggestion(window, cx)
            }))
            .flex_none().px_6().pb_5().child(
            div()
                .w_full()
                .max_w(px(720.))
                .mx_auto()
                .flex()
                .flex_col()
                .gap_2()
                .children(self.notice_banner(cx))
                .children(self.rejected.iter().enumerate().map(|(index, text)| {
                    div().flex().items_center().gap_2().text_xs()
                        .child(div().flex_1().min_w_0().truncate().child(text.clone()))
                        .child(Button::new(("restore-queued", index)).small().ghost()
                            .label("Restore draft").disabled(has_text || self.running)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let text = this.rejected.remove(index);
                                this.draft.update(cx, |draft, cx| draft.set_value(text, window, cx));
                                this.focus(window, cx);
                                cx.notify();
                            })))
                }))
                .children(self.suggestion_rows(cx))
                .child(
                    div()
                        .rounded_xl()
                        .border_1()
                        .border_color(rgb(0x515151))
                        .bg(rgb(0x292929))
                        .px_3()
                        .pt_2()
                        .pb_2()
                        .children(self.attachment_rows(cx))
                        .child(
                            Textarea::new(&self.draft)
                                .w_full()
                                .appearance(false)
                                .disabled(self.running && (!self.queue_ready || self.queue_pending))
                                .on_paste({
                                    let composer = cx.entity().downgrade();
                                    move |item, _window, cx| {
                                        let Some(composer) = composer.upgrade() else {
                                            return false;
                                        };
                                        composer.update(cx, |this, cx| this.paste(item, cx))
                                    }
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .w_full()
                                .gap_2()
                                .pl_1()
                                .pt_1()
                                .child(
                                    div().flex_none().flex().items_center().gap_2()
                                        .child(
                                            div().id("add-attachment").flex_none().flex().items_center().justify_center()
                                                .size(px(30.)).rounded_full().text_lg().text_color(rgb(0xaaaaaa))
                                                .tooltip(|_, cx| cx.new(|_| Tooltip::new("Attach PDFs or images")).into())
                                                .when(can_attach, |button| {
                                                    button.cursor_pointer().focusable().tab_index(0)
                                                        .hover(|style| style.bg(rgb(0x454545)))
                                                        .focus(|style| style.bg(rgb(0x535353)))
                                                        .on_click(cx.listener(|this, _, _, cx| this.choose_files(cx)))
                                                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                                                            if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                                                this.choose_files(cx);
                                                            }
                                                        }))
                                                })
                                                .child("+"),
                                        )
                                )
                                .children(self.context_label().map(|label| div().flex_none().text_xs().text_color(rgb(0xaaaaaa)).child(label)))
                                .child(div().flex_1().min_w_0().child(self.model_effort_picker(window, cx)))
                                .child(
                                    div().flex_none().flex().items_center().gap_2()
                                    .children(self.running.then(|| Button::new("stop-response")
                                        .small().ghost().label("■").tooltip("Stop response")
                                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Action::Stop)))))
                                    .child(
                                    div()
                                        .id("send-message")
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .size(px(34.))
                                        .rounded_full()
                                        .text_lg()
                                        .tooltip({
                                            let label = if self.running { "Queue message · Enter" } else { "Send · Enter" };
                                            move |_, cx| cx.new(|_| Tooltip::new(label)).into()
                                        })
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .bg(rgb(0x3a3a3a))
                                        .text_color(rgb(0xaaaaaa))
                                        .when(active, |button| {
                                            button
                                                .bg(rgb(0xefefef))
                                                .text_color(rgb(0x212121))
                                                .cursor_pointer()
                                                .focusable()
                                                .tab_index(0)
                                                .hover(|style| style.bg(rgb(0xffffff)))
                                                .focus(|style| style.underline())
                                                .on_click(
                                                    cx.listener(|this, _, window, cx| {
                                                        this.submit(window, cx)
                                                    }),
                                                )
                                                .on_key_down(cx.listener(
                                                    |this, event: &gpui::KeyDownEvent, window, cx| {
                                                        if !event.is_held
                                                            && matches!(
                                                                event.keystroke.key.as_str(),
                                                                "enter" | "space"
                                                            )
                                                        {
                                                            this.submit(window, cx);
                                                        }
                                                    },
                                                ))
                                        })
                                        .child(if self.running { "↳" } else { "↑" }),
                                    ),
                                ),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        bind_keys, is_outage, limit_title, notice_text, refresh_in, suggestions, Composer,
        RekaWindow,
    };
    use crate::attachments::TEST_PNG as PNG;
    use gpui::{point, prelude::*, px, size, Keystroke, TestAppContext, VisualTestContext};
    use std::path::PathBuf;

    #[test]
    fn commands_are_offered_for_any_prefix_after_the_slash() {
        let names = |text: &str| {
            suggestions(text)
                .iter()
                .map(|command| command.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names("/"), ["/compact", "/memories"]);
        assert_eq!(names("/c"), ["/compact"]);
        assert_eq!(names("/comp"), ["/compact"]);
        assert_eq!(names("/compact"), ["/compact"]);
        assert_eq!(names("/m"), ["/memories"]);
        assert_eq!(names("/memories"), ["/memories"]);
        for text in [
            "",
            "hello",
            "compact",
            "/compact ",
            "/memories now",
            "/x",
            "//",
        ] {
            assert!(names(text).is_empty(), "{text:?} should offer nothing");
        }
    }

    /// Draws the composer so the key context and action handlers are live.
    fn draw_composer(cx: &mut VisualTestContext, composer: &gpui::Entity<Composer>) {
        let composer = composer.clone();
        cx.draw(
            point(px(0.), px(0.)),
            size(px(600.), px(200.)),
            move |_, _| composer.into_any_element(),
        );
    }

    fn set_draft(cx: &mut VisualTestContext, composer: &gpui::Entity<Composer>, text: &str) {
        let text = text.to_owned();
        cx.update(|window, cx| {
            composer.update(cx, |composer, cx| {
                composer
                    .draft
                    .update(cx, |draft, cx| draft.set_value(text, window, cx));
                composer.focus(window, cx);
            })
        });
        draw_composer(cx, composer);
    }

    fn draft(cx: &mut VisualTestContext, composer: &gpui::Entity<Composer>) -> String {
        cx.update(|_, cx| composer.read(cx).draft.read(cx).value().to_string())
    }

    fn key(cx: &mut VisualTestContext, name: &'static str) -> bool {
        let keystroke = Keystroke::parse(name).unwrap();
        cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx))
    }

    #[gpui::test]
    fn tab_completes_the_offered_command_and_enter_still_sends(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
        });
        let (composer, cx) = cx.add_window_view(Composer::new);

        // "/" offers both; the first is highlighted, so Tab fills /compact.
        set_draft(cx, &composer, "/");
        assert!(key(cx, "tab"));
        assert_eq!(draft(cx, &composer), "/compact ");

        // Typing more of the name narrows to one command. /memories opens the
        // modal and clears the draft instead of filling it.
        set_draft(cx, &composer, "/m");
        assert!(key(cx, "tab"));
        assert_eq!(draft(cx, &composer), "");

        // Enter completes too, rather than sending half a command.
        set_draft(cx, &composer, "/comp");
        assert!(key(cx, "enter"));
        assert_eq!(draft(cx, &composer), "/compact ");

        // With nothing offered, Tab indents and Enter still sends. Both keys
        // must stay bound outside the suggestion context.
        set_draft(cx, &composer, "hello");
        assert!(key(cx, "tab"));
        assert_eq!(draft(cx, &composer), "\thello");
        assert!(
            key(cx, "enter"),
            "Enter must send when no command is offered"
        );
        assert_eq!(draft(cx, &composer), "\thello");
    }

    #[gpui::test]
    fn paste_attaches_images_and_still_inserts_text(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
        });
        let (composer, cx) = cx.add_window_view(Composer::new);

        // A copied image becomes an attachment; the draft stays untouched.
        set_draft(cx, &composer, "hello");
        let image = gpui::Image {
            format: gpui::ImageFormat::Png,
            bytes: PNG.to_vec(),
            id: 3,
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&image));
        cx.dispatch_action(gpui_component::input::Paste);
        assert_eq!(cx.update(|_, cx| composer.read(cx).attachments.len()), 1);
        assert_eq!(draft(cx, &composer), "hello");

        // A plain string still pastes as text, with no attachment.
        cx.update(|_, cx| composer.update(cx, |c, _| c.attachments.clear()));
        set_draft(cx, &composer, "");
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("pasted text".into()));
        cx.dispatch_action(gpui_component::input::Paste);
        assert_eq!(draft(cx, &composer), "pasted text");
        assert_eq!(cx.update(|_, cx| composer.read(cx).attachments.len()), 0);

        // A copied file that can't be attached pastes its path as text, with
        // no notice, the way the Svelte composer leaves it alone.
        set_draft(cx, &composer, "");
        cx.write_to_clipboard(gpui::ClipboardItem {
            entries: vec![
                gpui::ClipboardEntry::ExternalPaths(gpui::ExternalPaths(
                    [PathBuf::from("/tmp/notes.txt")].into_iter().collect(),
                )),
                gpui::ClipboardEntry::String(gpui::ClipboardString::new("/tmp/notes.txt".into())),
            ],
        });
        cx.dispatch_action(gpui_component::input::Paste);
        assert_eq!(draft(cx, &composer), "/tmp/notes.txt");
        assert_eq!(cx.update(|_, cx| composer.read(cx).attachments.len()), 0);
        assert!(cx.update(|_, cx| composer.read(cx).notice.is_none()));
    }

    /// Writes a real PNG and a minimal PDF for the attachment render tests.
    fn attachment_files(tag: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("hibiscus-attachment-test-{tag}"));
        std::fs::create_dir_all(&dir).unwrap();
        let image = dir.join("shot.png");
        std::fs::write(&image, PNG).unwrap();
        let pdf = dir.join("report-q3.pdf");
        std::fs::write(&pdf, b"%PDF-1.4\n%%EOF\n").unwrap();
        (image, pdf)
    }

    /// Attaches one image (index 0) and one PDF (index 1), then draws.
    fn attach_files(
        cx: &mut VisualTestContext,
        composer: &gpui::Entity<Composer>,
        files: (PathBuf, PathBuf),
    ) {
        cx.update(|_, cx| {
            composer.update(cx, |c, _| {
                c.attachments = vec![
                    crate::attachments::Attachment::from_path(files.0).unwrap(),
                    crate::attachments::Attachment::from_path(files.1).unwrap(),
                ];
            })
        });
        draw_composer(cx, composer);
    }

    #[gpui::test]
    fn attachments_render_as_thumbnails_and_pdf_chips(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (composer, cx) = cx.add_window_view(Composer::new);
        attach_files(cx, &composer, attachment_files("render"));

        let thumb = cx
            .debug_bounds("attachment-image-0")
            .expect("the image renders as a thumbnail");
        assert_eq!(thumb.size.width, px(56.));
        assert_eq!(thumb.size.height, px(56.));
        assert!(
            cx.debug_bounds("attachment-name-0").is_none(),
            "the thumbnail shows no file name"
        );
        assert!(
            cx.debug_bounds("attachment-pdf-1").is_some(),
            "the PDF renders as a chip"
        );
        assert!(
            cx.debug_bounds("attachment-name-1").is_some(),
            "the PDF chip shows its name"
        );
    }

    #[gpui::test]
    fn removing_one_attachment_keeps_the_other(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (composer, cx) = cx.add_window_view(Composer::new);
        let files = attachment_files("remove");

        // Removing the image leaves the PDF.
        attach_files(cx, &composer, files.clone());
        let button = cx.debug_bounds("remove-attachment-image-0").unwrap();
        cx.simulate_click(button.center(), gpui::Modifiers::default());
        draw_composer(cx, &composer);
        assert_eq!(cx.update(|_, cx| composer.read(cx).attachments.len()), 1);
        assert!(cx.update(|_, cx| composer.read(cx).attachments[0].is_pdf()));
        assert!(cx.debug_bounds("attachment-pdf-0").is_some());

        // Removing the PDF leaves the image.
        attach_files(cx, &composer, files);
        let button = cx.debug_bounds("remove-attachment-pdf-1").unwrap();
        cx.simulate_click(button.center(), gpui::Modifiers::default());
        draw_composer(cx, &composer);
        assert_eq!(cx.update(|_, cx| composer.read(cx).attachments.len()), 1);
        assert!(!cx.update(|_, cx| composer.read(cx).attachments[0].is_pdf()));
        assert!(cx.debug_bounds("attachment-image-0").is_some());
    }

    #[test]
    fn outage_matches_only_rooxcode_server_errors() {
        assert!(is_outage("Rooxcode HTTP 503: x"));
        assert!(is_outage("Rooxcode model discovery failed: x"));
        assert!(!is_outage("Rooxcode HTTP 429: x"));
        assert!(!is_outage("OpenRouter HTTP 503: x"));
        assert!(!is_outage("Rooxcode HTTP 5: x"));
    }

    fn outage_catalog() -> super::ModelCatalog {
        let entry = |provider: &str, id: &str| crate::chat_run::CatalogModel {
            model: super::Model {
                provider: provider.into(),
                id: id.into(),
            },
            thinking_levels: vec![],
            context_window: None,
            reasoning: false,
            images: false,
        };
        super::ModelCatalog {
            models: vec![
                entry("rooxcode", "Omni-v1-flash"),
                entry("openrouter", "qwen3.7-max"),
            ],
            thinking: None,
            context: None,
            current: None,
            notice: None,
            extensions: vec![],
        }
    }

    #[gpui::test]
    fn the_outage_link_switches_model_and_resends(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (composer, cx) = cx.add_window_view(Composer::new);

        let sends = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let sink = sends.clone();
        let _events = cx.update(|_, cx| {
            // Start the run the way the workspace does, so the test sees what
            // `started` does to the notice line.
            cx.subscribe(&composer, move |composer, action, cx| {
                if let super::Action::Send {
                    text,
                    attachments,
                    clear_draft,
                    ..
                } = action
                {
                    assert!(attachments.is_empty(), "the resend carries no attachments");
                    assert!(!clear_draft, "the resend leaves the draft alone");
                    sink.borrow_mut().push(text.clone());
                    composer.update(cx, |composer, cx| composer.started(cx));
                }
            })
        });

        let show_outage = |cx: &mut VisualTestContext, resend: Option<&str>| {
            cx.update(|_, cx| {
                composer.update(cx, |c, cx| {
                    c.catalog = Some(Ok(outage_catalog()));
                    c.notice(
                        "Rooxcode HTTP 503: the upstream service is unavailable".into(),
                        cx,
                    );
                    c.outage(resend.map(str::to_owned), cx);
                })
            });
            draw_composer(cx, &composer);
        };
        let click_link = |cx: &mut VisualTestContext| {
            let link = cx
                .debug_bounds("outage-switch-model")
                .expect("the outage link shows");
            // The button sits at the left edge of the full-width row.
            cx.simulate_click(
                point(link.origin.x + px(10.), link.center().y),
                gpui::Modifiers::default(),
            );
            draw_composer(cx, &composer);
        };
        let openrouter = super::Model {
            provider: "openrouter".into(),
            id: "qwen3.7-max".into(),
        };

        // With a prompt to resend, the link switches model and sends it.
        show_outage(cx, Some("hello"));
        click_link(cx);
        assert_eq!(sends.borrow().as_slice(), ["hello"]);
        assert_eq!(
            cx.update(|_, cx| composer.read(cx).current_model().cloned()),
            Some(openrouter.clone())
        );
        assert_eq!(
            cx.update(|_, cx| composer.read(cx).notice.clone())
                .as_deref(),
            Some("Rooxcode is unavailable, so this session switched to openrouter/qwen3.7-max. Use the model button to change it.")
        );

        // Without a prompt, the link only switches the model.
        sends.borrow_mut().clear();
        show_outage(cx, None);
        click_link(cx);
        assert!(sends.borrow().is_empty(), "no prompt means no send");
        assert_eq!(
            cx.update(|_, cx| composer.read(cx).current_model().cloned()),
            Some(openrouter)
        );
    }

    #[test]
    fn rooxcode_throttling_and_account_limits_are_distinct() {
        let notice = "Rooxcode HTTP 429: rate limit or shared capacity is exhausted. Nothing was retried or switched automatically. Retry-After: 71584 seconds; retry manually later.";
        assert_eq!(
            notice_text(None, Some(notice), None, None, None, 0),
            Some((
                "Rooxcode is limiting requests",
                Some("Try again in 19h 54m.".into())
            ))
        );
        assert_eq!(
            notice_text(Some(Some(61)), Some(notice), None, None, Some(0), 0),
            Some((
                "Rooxcode usage limit reached",
                Some("Room again in 2m".into())
            ))
        );
        let quota = "Rooxcode HTTP 429: the shared daily quota is exhausted.";
        assert_eq!(
            notice_text(None, Some(quota), None, None, None, 0)
                .unwrap()
                .1,
            Some(quota.into())
        );
    }

    #[test]
    fn limit_title_names_the_full_windows() {
        assert_eq!(limit_title(true, true), "5-hour and weekly limits reached");
        assert_eq!(limit_title(false, true), "Weekly usage limit reached");
        assert_eq!(limit_title(true, false), "5-hour usage limit reached");
        assert_eq!(limit_title(false, false), "Rooxcode usage limit reached");
    }

    #[test]
    fn refresh_in_prefers_retry_after_then_the_latest_full_window() {
        let window = |percent: u8, drops_at: Option<i64>| RekaWindow {
            percent,
            drops_at,
            retry_after: None,
        };
        let now = 1_000_000;
        let five = window(100, Some(now + 3_600));
        let week = window(100, Some(now + 7_200));

        // Retry-After wins when above 0, even against full windows.
        assert_eq!(
            refresh_in(Some(120), Some(&five), Some(&week), now),
            Some(120)
        );
        assert_eq!(refresh_in(Some(0), Some(&five), None, now), Some(3_600));
        assert_eq!(refresh_in(None, Some(&five), None, now), Some(3_600));

        // Otherwise the later drops_at of the full windows.
        assert_eq!(refresh_in(None, Some(&five), Some(&week), now), Some(7_200));

        // A window that isn't full is ignored, even with a later time.
        let partial = window(80, Some(now + 9_000));
        assert_eq!(
            refresh_in(None, Some(&five), Some(&partial), now),
            Some(3_600)
        );

        // A past time and one more than 7 days ahead give nothing.
        let past = window(100, Some(now - 10));
        let far = window(100, Some(now + 604_801));
        assert_eq!(refresh_in(None, Some(&past), None, now), None);
        assert_eq!(refresh_in(None, Some(&far), None, now), None);
        assert_eq!(refresh_in(None, None, None, now), None);
        // Exactly 7 days ahead still counts.
        let edge = window(100, Some(now + 604_800));
        assert_eq!(refresh_in(None, Some(&edge), None, now), Some(604_800));
    }
    #[gpui::test]
    fn choosing_a_model_renders_the_row_without_a_hover_conflict(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (composer, cx) = cx.add_window_view(Composer::new);
        let model = super::Model {
            provider: "qwen-cloud".into(),
            id: "qwen3.8-flash".into(),
        };
        cx.update(|_, cx| {
            composer.update(cx, |c, _| {
                c.catalog = Some(Ok(super::ModelCatalog {
                    models: vec![crate::chat_run::CatalogModel {
                        model: model.clone(),
                        thinking_levels: vec![
                            "off".into(),
                            "low".into(),
                            "medium".into(),
                            "high".into(),
                        ],
                        context_window: None,
                        reasoning: true,
                        images: false,
                    }],
                    thinking: None,
                    context: None,
                    current: None,
                    notice: None,
                    extensions: vec![],
                }));
            })
        });
        cx.update(|_, cx| {
            composer.update(cx, |c, cx| {
                c.choose_model(model.clone(), cx);
                // The popover's deferred surface cannot be prepainted across
                // manual test draws, so verify the closed-picker render here.
                c.picker_page = None;
            })
        });
        draw_composer(cx, &composer);
        draw_composer(cx, &composer);
    }
    #[gpui::test]
    fn the_picker_filters_by_provider_and_search(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (composer, cx) = cx.add_window_view(Composer::new);
        let entry = |provider: &str, id: &str| crate::chat_run::CatalogModel {
            model: super::Model {
                provider: provider.into(),
                id: id.into(),
            },
            thinking_levels: vec![],
            context_window: None,
            reasoning: false,
            images: false,
        };
        cx.update(|_, cx| {
            composer.update(cx, |c, _| {
                c.catalog = Some(Ok(super::ModelCatalog {
                    models: vec![
                        entry("qwen-cloud", "qwen3.8-flash"),
                        entry("qwen-cloud", "qwen4-max"),
                        entry("rooxcode", "Omni-v1-flash"),
                    ],
                    thinking: None,
                    context: None,
                    current: None,
                    notice: None,
                    extensions: vec![],
                }));
            })
        });
        let ids = |cx: &mut VisualTestContext| -> Vec<String> {
            cx.update(|_, cx| {
                composer
                    .read(cx)
                    .picker_entries(cx)
                    .iter()
                    .map(|e| e.model.id.clone())
                    .collect()
            })
        };
        assert_eq!(ids(cx).len(), 3, "All shows everything");
        cx.update(|window, cx| {
            composer.update(cx, |c, cx| {
                c.picker_search
                    .update(cx, |s, cx| s.set_value("flash", window, cx));
            })
        });
        assert_eq!(ids(cx), ["qwen3.8-flash", "Omni-v1-flash"]);
        cx.update(|_, cx| {
            composer.update(cx, |c, _| {
                c.picker_provider = Some("qwen-cloud".into());
            })
        });
        assert_eq!(ids(cx), ["qwen3.8-flash"], "search stays inside the chip");
        assert_eq!(
            cx.update(|_, cx| composer.read(cx).picker_providers()),
            vec![("qwen-cloud".to_string(), 2), ("rooxcode".to_string(), 1)]
        );
    }
}
