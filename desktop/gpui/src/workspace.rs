use super::providers::{Event as ProviderEvent, Providers};
use super::{
    chat_run,
    composer::{is_outage, Action, Composer},
    Account, HibiWindow, INSET_TITLEBAR,
};
use gpui::{
    div, prelude::*, px, rgb, Context, Entity, IntoElement, ScrollHandle, SharedString, Task,
    Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    theme::ActiveTheme,
    tooltip::Tooltip,
    Disableable as _, IconName, Selectable as _, Sizable as _, WindowExt as _,
};
use hibiscus::desktop::{self, ChatPreview, SavedSession, SessionKind};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
        Arc,
    },
    time::{Duration, Instant},
};

mod account_settings;
mod details;
mod git_changes;
mod markdown;
mod memories;
mod projects;
mod questions;
pub(crate) mod reply_style;
mod runs;
mod session_actions;
mod tasks;
mod transcript;
#[cfg(test)]
mod uat_2a;
use projects::ProjectPage;
use runs::Runs;
use transcript::LiveTranscript;
const SIDEBAR_CHAT_LIMIT: usize = 5;

/// The TUI spinner frames, shared by the reply activity indicator.
const FLOWERS: [&str; 4] = ["✿", "❀", "✾", "❁"];

/// What a chat row shows for a working run: the spinner glyph, if any, and
/// whether the actions menu is enabled. Pure so the decision is unit tested.
fn row_state(working: bool, frame: usize) -> (Option<&'static str>, bool) {
    if working {
        (Some(FLOWERS[frame % FLOWERS.len()]), false)
    } else {
        (None, true)
    }
}

struct Activity {
    started: Instant,
    frame: usize,
    phase: String,
    waiting: bool,
    _spinner: Task<()>,
}

fn tool_phase(name: &str) -> &'static str {
    if name.contains("read") {
        "Reading…"
    } else if name.contains("edit") || name.contains("write") || name.contains("apply") {
        "Editing…"
    } else if name.contains("grep") || name.contains("glob") || name.contains("search") {
        "Searching…"
    } else if name.contains("bash")
        || name.contains("shell")
        || name.contains("command")
        || name.contains("exec")
    {
        "Running command…"
    } else if name.contains("fetch") || name.contains("browse") {
        "Browsing…"
    } else {
        "Working…"
    }
}

gpui::actions!(hibi_search, [SearchNext, SearchPrevious, OpenSearchResult]);

pub(super) fn bind_search_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        gpui::KeyBinding::new("down", SearchNext, Some("HibiSearch > Input")),
        gpui::KeyBinding::new("up", SearchPrevious, Some("HibiSearch > Input")),
        gpui::KeyBinding::new("enter", OpenSearchResult, Some("HibiSearch > Input")),
    ]);
}

pub(super) struct Workspace {
    folder: PathBuf,
    chats: Option<Result<Vec<SavedSession>, String>>,
    selected: Option<SelectedChat>,
    scroll: ScrollHandle,
    composer: Entity<Composer>,
    opening: Option<Task<()>>,
    model: Option<chat_run::Model>,
    catalog_task: Option<Task<()>>,
    _composer_events: gpui::Subscription,
    runs: Runs<ActiveChat>,
    next_run_id: u64,
    /// Errors from runs that failed in the background, shown when their chat
    /// next opens.
    background_errors: HashMap<PathBuf, String>,
    details: details::Details,
    sidebar_width: gpui::Pixels,
    resizing: Option<gpui::Pixels>,
    settings_open: bool,
    providers_open: bool,
    profile_open: bool,
    show_thinking: bool,
    usage: Option<Result<desktop::RekaUsage, String>>,
    usage_task: Option<Task<()>>,
    providers: Entity<Providers>,
    _provider_events: gpui::Subscription,
    search: Entity<InputState>,
    search_index: usize,
    search_scroll: ScrollHandle,
    _search_events: gpui::Subscription,
    choosing_project: bool,
    project_error: Option<String>,
    project_page: Option<ProjectPage>,
    projects: Vec<desktop::Project>,
    standalone: Option<PathBuf>,
    chats_task: Option<Task<()>>,
    chat_older_skip: usize,
    chat_older_busy: bool,
    chat_restore: std::cell::Cell<Option<gpui::Pixels>>,
    activity: Option<Activity>,
    /// One frame counter and one timer drive every sidebar working spinner.
    working_frame: usize,
    working_tick: Option<Task<()>>,
    session_menu: Option<(u8, usize)>,
    open_groups: HashMap<String, bool>,
}

struct ActiveChat {
    id: u64,
    folder: PathBuf,
    prompt: String,
    transcript: LiveTranscript,
    attachments: Vec<String>,
    stop: Arc<AtomicBool>,
    controls: SyncSender<chat_run::Control>,
    queued: Vec<chat_run::QueuedPrompt>,
    clear_draft_on_accept: bool,
    /// The engine accepted this run's prompt; queuing is open. Restored into
    /// the composer when a parked run comes back on screen.
    accepted: bool,
    /// Where this run writes; the run store parks and finds runs by it.
    session: Option<PathBuf>,
    /// The chat as it was on screen when the run was parked. Reopening puts
    /// it back instead of reading the file, which already holds the prompt
    /// and finished steps the live transcript shows.
    view: Option<SelectedChat>,
}

impl runs::Run for ActiveChat {
    fn id(&self) -> u64 {
        self.id
    }

    fn session(&self) -> Option<&Path> {
        self.session.as_deref()
    }
}

struct SelectedChat {
    title: String,
    path: PathBuf,
    preview: Option<Result<ChatPreview, String>>,
    questions: Option<questions::QuestionForm>,
}

impl Workspace {
    pub(super) fn new(folder: PathBuf, window: &mut Window, cx: &mut Context<HibiWindow>) -> Self {
        let composer = cx.new(|cx| Composer::new(window, cx));
        let composer_events =
            cx.subscribe_in(
                &composer,
                window,
                |this, _, action, window, cx| match action {
                    Action::Send {
                        text,
                        attachments,
                        thinking,
                        clear_draft,
                    } => {
                        let prompt = chat_run::RunPrompt {
                            text: text.clone(),
                            attachments: attachments.clone(),
                            thinking: thinking.clone(),
                            model: this.workspace.model.clone(),
                        };
                        this.workspace.send(prompt, *clear_draft, window, cx)
                    }
                    Action::Queue(text) => {
                        if let Some(active) = &this.workspace.runs.shown {
                            if active
                                .controls
                                .try_send(chat_run::Control::Queue(text.clone()))
                                .is_err()
                            {
                                this.workspace.composer.update(cx, |composer, cx| {
                                    composer.queue_reply(
                                        Err(
                                            "Couldn't queue the message. Your draft is still here."
                                                .into(),
                                        ),
                                        window,
                                        cx,
                                    );
                                });
                            }
                        }
                    }
                    Action::LoadModels => this.workspace.load_models(true, cx),
                    Action::SelectModel(model) => {
                        this.workspace.model = Some(model.clone());
                        cx.notify();
                    }
                    Action::DetailsChanged => cx.notify(),
                    Action::OpenMemories => this.workspace.show_memories(window, cx),
                    Action::Stop => {
                        if let Some(active) = &this.workspace.runs.shown {
                            active.stop.store(true, Ordering::Relaxed);
                        }
                    }
                },
            );
        let providers = cx.new(|cx| Providers::new(window, cx));
        let provider_events = cx.subscribe(&providers, |this, _, event, cx| {
            match event {
                ProviderEvent::OpenRekaSignIn => this.browsing = false,
                ProviderEvent::CredentialsChanged => {
                    let was_connected = matches!(this.account, Account::SignedIn(_));
                    this.account = super::account();
                    this.workspace.usage_task.take();
                    this.workspace.usage = None;
                    if was_connected && matches!(this.account, Account::SignedOut) {
                        this.browsing = false;
                    }
                    if this.workspace.selected.is_none() {
                        this.workspace.model = None;
                        this.workspace.catalog_task.take();
                        this.workspace
                            .composer
                            .update(cx, |composer, cx| composer.reset_model(cx));
                        this.workspace.load_models(false, cx);
                    }
                }
            }
            cx.notify();
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search saved chats"));
        let search_events = cx.subscribe(&search, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.workspace.search_index = 0;
                this.workspace.search_scroll.scroll_to_item(0);
                cx.notify();
            }
        });
        let workspace = Self {
            folder,
            chats: None,
            selected: None,
            scroll: ScrollHandle::new(),
            composer,
            opening: None,
            model: None,
            catalog_task: None,
            _composer_events: composer_events,
            runs: Runs::new(),
            next_run_id: 0,
            background_errors: HashMap::new(),
            details: details::Details::default(),
            sidebar_width: px(224.),
            resizing: None,
            settings_open: false,
            providers_open: false,
            profile_open: false,
            show_thinking: false,
            usage: None,
            usage_task: None,
            providers,
            _provider_events: provider_events,
            search,
            search_index: 0,
            search_scroll: ScrollHandle::new(),
            _search_events: search_events,
            choosing_project: true,
            project_error: None,
            project_page: None,
            projects: Vec::new(),
            standalone: None,
            chats_task: None,
            chat_older_skip: 0,
            chat_older_busy: false,
            chat_restore: std::cell::Cell::new(None),
            activity: None,
            working_frame: 0,
            working_tick: None,
            session_menu: None,
            open_groups: HashMap::new(),
        };
        workspace.load_projects(cx);
        workspace
    }

    fn load_chats(&mut self, cx: &mut Context<HibiWindow>) {
        self.chats = None;
        let folder = self.folder.clone();
        let load = cx
            .background_executor()
            .spawn(async move { recent_chats(&folder) });
        self.chats_task = Some(cx.spawn(async move |view, cx| {
            let chats = load.await;
            let _ = view.update(cx, |this, cx| {
                this.workspace.chats = Some(chats);
                cx.notify();
            });
        }));
    }

    fn working_folder(&self) -> &std::path::Path {
        self.selected
            .as_ref()
            .and_then(|chat| chat.preview.as_ref()?.as_ref().ok())
            .map_or(self.folder.as_path(), |preview| {
                preview.working_directory.as_path()
            })
    }

    fn active_project(&self) -> Option<&desktop::Project> {
        self.projects
            .iter()
            .find(|project| project.folder == self.folder)
    }

    fn has_workspace(&self) -> bool {
        self.standalone.as_ref() == Some(&self.folder) || self.active_project().is_some()
    }

    /// Park the shown run so another chat can open. On refusal the composer
    /// shows why and nothing switches. Returns whether the caller may go on.
    fn park_run(&mut self, window: &mut Window, cx: &mut Context<HibiWindow>) -> bool {
        let Some(run) = self.runs.shown.as_mut() else {
            return true;
        };
        run.view = self.selected.take();
        if let Err(error) = self.runs.park() {
            self.selected = self.runs.shown.as_mut().and_then(|run| run.view.take());
            self.composer
                .update(cx, |composer, cx| composer.notice(error, cx));
            return false;
        }
        self.activity = None;
        // Leaves the running state but keeps the draft.
        self.composer
            .update(cx, |composer, cx| composer.finished(None, window, cx));
        // A parked new chat needs its sidebar row so it can be opened again.
        self.load_chats(cx);
        self.sync_working_tick(cx);
        true
    }

    fn show_standalone(&mut self, new: bool, window: &mut Window, cx: &mut Context<HibiWindow>) {
        if self.choosing_project {
            return;
        }
        let Some(folder) = self.standalone.clone() else {
            return;
        };
        let switching = self.folder != folder;
        // Only leaving the chat on screen parks its run.
        if (new || switching) && !self.park_run(window, cx) {
            return;
        }
        if switching {
            self.folder = folder;
            self.load_chats(cx);
        }
        if new || switching {
            self.new_chat(window, cx);
        } else {
            self.settings_open = false;
            self.project_page = None;
            cx.notify();
        }
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<HibiWindow>) {
        if self.choosing_project || !self.has_workspace() {
            return;
        }
        if !self.park_run(window, cx) {
            return;
        }
        self.settings_open = false;
        self.project_page = None;
        self.reset_chat(cx);
        self.composer.update(cx, |composer, cx| {
            composer.finished(None, window, cx);
            composer.focus(window, cx);
        });
        self.load_models(false, cx);
        self.refresh_details(cx);
        cx.notify();
    }

    fn reset_chat(&mut self, cx: &mut Context<HibiWindow>) {
        self.open_groups.clear();
        self.selected = None;
        self.opening.take();
        self.model = None;
        self.catalog_task.take();
        self.composer
            .update(cx, |composer, cx| composer.reset_model(cx));
    }

    fn show_search(&mut self, window: &mut Window, cx: &mut Context<HibiWindow>) {
        if self.choosing_project || !self.has_workspace() {
            return;
        }
        self.search_index = 0;
        self.search_scroll = ScrollHandle::new();
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        let view = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let body = view.upgrade().map(|view| {
                view.read(cx)
                    .workspace
                    .search_panel(&view, window, cx)
                    .into_any_element()
            });
            dialog
                .width(px(600.).min(window.viewport_size().width - px(32.)))
                .margin_top((window.viewport_size().height * 0.12).clamp(px(20.), px(84.)))
                .close_button(false)
                .rounded(px(16.))
                .border_1()
                .border_color(rgb(0x444444))
                .bg(rgb(0x282828))
                .p_0()
                .children(body)
        });
        self.search.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn search_results<'a>(&'a self, query: &'a str) -> impl Iterator<Item = &'a SavedSession> {
        self.chats
            .as_ref()
            .and_then(|chats| chats.as_ref().ok())
            .into_iter()
            .flatten()
            .filter(move |chat| query.is_empty() || chat.title.to_lowercase().contains(query))
            .take(50)
    }

    fn move_search(&mut self, delta: isize, cx: &mut Context<HibiWindow>) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let count = self.search_results(&query).count();
        self.search_index = self
            .search_index
            .saturating_add_signed(delta)
            .min(count.saturating_sub(1));
        self.search_scroll.scroll_to_item(self.search_index);
        cx.notify();
    }

    fn open_search_result(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let chosen = self
            .search_results(&query)
            .nth(index)
            .map(|chat| (chat.path.clone(), chat.title.clone()));
        if let Some((path, title)) = chosen {
            window.close_dialog(cx);
            self.open(path, title, window, cx);
        }
    }

    fn search_panel(
        &self,
        view: &Entity<HibiWindow>,
        window: &Window,
        cx: &gpui::App,
    ) -> impl IntoElement {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let results = self.search_results(&query).collect::<Vec<_>>();
        let empty = match &self.chats {
            None => "Loading saved chats…",
            Some(Err(_)) => "Couldn't load saved chats.",
            Some(Ok(_)) if query.is_empty() => "No saved chats here.",
            Some(Ok(_)) => "No chats match your search.",
        };
        let next = view.clone();
        let previous = view.clone();
        let open = view.clone();
        let create = view.clone();

        div()
            .id("chat-search-panel")
            .key_context("HibiSearch")
            .on_action(move |_: &SearchNext, _, cx| {
                next.update(cx, |this, cx| this.workspace.move_search(1, cx));
            })
            .on_action(move |_: &SearchPrevious, _, cx| {
                previous.update(cx, |this, cx| this.workspace.move_search(-1, cx));
            })
            .on_action(move |_: &OpenSearchResult, window, cx| {
                open.update(cx, |this, cx| {
                    this.workspace
                        .open_search_result(this.workspace.search_index, window, cx);
                });
            })
            .flex()
            .flex_col()
            .child(
                div()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(0x3b3b3b))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(crate::search::field(&self.search)),
                    )
                    .child(
                        Button::new("close-chat-search")
                            .with_size(px(30.))
                            .ghost()
                            .icon(IconName::Close)
                            .tooltip("Close search · Esc")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
            .child(
                div()
                    .px_5()
                    .pt_3()
                    .pb_2()
                    .text_xs()
                    .text_color(rgb(0xbcbcbc))
                    .child(if query.is_empty() {
                        "Recent chats"
                    } else {
                        "Matching chats"
                    }),
            )
            .child(
                div()
                    .id("search-results")
                    .max_h((window.viewport_size().height - px(260.)).clamp(px(72.), px(288.)))
                    .overflow_y_scroll()
                    .track_scroll(&self.search_scroll)
                    .px_2()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .children(results.is_empty().then(|| sidebar_note(empty.into())))
                    .children(results.into_iter().enumerate().map(|(index, chat)| {
                        let view = view.clone();
                        let key_view = view.clone();
                        let (glyph, _) = row_state(self.is_working(&chat.path), self.working_frame);
                        div()
                            .id(("search-chat-result", index))
                            .rounded_md()
                            .px_3()
                            .h(px(34.))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .cursor_pointer()
                            .focusable()
                            .tab_index(0)
                            .hover(|row| row.bg(rgb(0x353535)))
                            .focus(|row| row.bg(rgb(0x404040)))
                            .when(index == self.search_index, |row| row.bg(rgb(0x3a3a3a)))
                            .on_click(move |_, window, cx| {
                                view.update(cx, |this, cx| {
                                    this.workspace.open_search_result(index, window, cx)
                                });
                            })
                            .on_key_down(move |event, window, cx| {
                                if !event.is_held
                                    && matches!(event.keystroke.key.as_str(), "enter" | "space")
                                {
                                    key_view.update(cx, |this, cx| {
                                        this.workspace.open_search_result(index, window, cx);
                                    });
                                }
                            })
                            .child(
                                gpui::svg()
                                    .path("sidebar/chat.svg")
                                    .size(px(15.))
                                    .flex_shrink_0()
                                    .text_color(rgb(0xbcbcbc)),
                            )
                            .child(div().min_w_0().truncate().child(chat.title.clone()))
                            .children(glyph.map(|glyph| self.working_spinner(glyph, index, cx)))
                    })),
            )
            .child(div().px_2().pb_2().child(
                sidebar_action("new-chat-from-search", "New Chat", "sidebar/plus.svg").on_click(
                    move |_, window, cx| {
                        window.close_dialog(cx);
                        create.update(cx, |this, cx| this.workspace.new_chat(window, cx));
                    },
                ),
            ))
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(0x3b3b3b))
                    .px_5()
                    .py_2()
                    .flex()
                    .justify_end()
                    .gap_4()
                    .children([("↑ ↓", "Navigate"), ("↵", "Open"), ("Esc", "Close")].map(
                        |(key, label)| {
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_xs()
                                .text_color(rgb(0xaaaaaa))
                                .child(
                                    div()
                                        .rounded_sm()
                                        .border_1()
                                        .border_color(rgb(0x494949))
                                        .px_1()
                                        .child(key),
                                )
                                .child(label)
                        },
                    )),
            )
    }

    pub(super) fn load_models(&mut self, refresh: bool, cx: &mut Context<HibiWindow>) {
        if !refresh && self.catalog_task.is_some() {
            return;
        }
        let folder = self.folder.clone();
        let selected = self.selected.as_ref().map(|chat| chat.path.clone());
        let load = cx
            .background_executor()
            .spawn(async move { chat_run::model_catalog(&folder, selected, refresh) });
        self.catalog_task = Some(cx.spawn(async move |view, cx| {
            let result = load.await;
            let _ = view.update(cx, |this, cx| {
                this.workspace
                    .composer
                    .update(cx, |composer, cx| composer.models_loaded(result, cx));
                cx.notify();
            });
        }));
    }

    /// The `…` button plus Rename/Delete menu shared by every session row,
    /// in the sidebar list and the project Sessions page. Keyed by
    /// (list, index) so opening one row's menu never opens the same chat's
    /// row in the other list.
    pub(super) fn session_menu_button(
        &self,
        cx: &mut Context<HibiWindow>,
        source: u8,
        index: usize,
        path: &Path,
        title: &str,
    ) -> impl IntoElement {
        let key = (source, index);
        let menu_id = source as usize * 100_000 + index;
        let open = self.session_menu == Some(key);
        let (_, menu_enabled) = row_state(self.is_working(path), self.working_frame);
        let close_view = cx.entity();
        let menu_view = cx.entity();
        let rename_path = path.to_path_buf();
        let rename_title = title.to_owned();
        let delete_path = path.to_path_buf();
        let delete_title = title.to_owned();
        div().flex_none().flex().items_center().child(
            gpui_component::popover::Popover::new(("session-menu", menu_id))
                .anchor(gpui::Anchor::TopRight)
                .bg(rgb(0x262626))
                .open(open)
                .trigger(
                    Button::new(("session-menu-trigger", menu_id))
                        .small()
                        .ghost()
                        .flex_none()
                        .text_color(rgb(0x9a9a9a))
                        .disabled(!menu_enabled)
                        .when(!menu_enabled, |button| {
                            button.tooltip("Wait for this chat to finish")
                        })
                        .child(
                            // The glyph needs a line box as tall as it is wide, or
                            // the dots sit on the baseline and look low in the row.
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_base()
                                .line_height(px(22.))
                                .child("⋯"),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.workspace.session_menu =
                                if this.workspace.session_menu == Some(key) {
                                    None
                                } else {
                                    Some(key)
                                };
                            cx.notify();
                            cx.stop_propagation();
                        })),
                )
                .on_open_change(move |is_open, _, cx| {
                    if !*is_open {
                        close_view.update(cx, |this, cx| {
                            if this.workspace.session_menu == Some(key) {
                                this.workspace.session_menu = None;
                                cx.notify();
                            }
                        });
                    }
                })
                .content(move |_, _, _| {
                    let rename_view = menu_view.clone();
                    let delete_view = menu_view.clone();
                    let rename = (rename_path.clone(), rename_title.clone());
                    let delete = (delete_path.clone(), delete_title.clone());
                    div()
                        .w(px(160.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            Button::new("rename-session")
                                .small()
                                .ghost()
                                .w_full()
                                .justify_start()
                                .rounded(px(6.))
                                .text_sm()
                                .child(div().w_full().text_left().child("Rename"))
                                .on_click(move |_, window, cx| {
                                    let (path, title) = rename.clone();
                                    rename_view.update(cx, |this, cx| {
                                        this.workspace.session_menu = None;
                                        this.workspace.show_rename(path, title, window, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("delete-session")
                                .small()
                                .ghost()
                                .w_full()
                                .justify_start()
                                .rounded(px(6.))
                                .text_sm()
                                .text_color(rgb(0xd9775f))
                                .child(div().w_full().text_left().child("Delete"))
                                .on_click(move |_, window, cx| {
                                    let (path, title) = delete.clone();
                                    delete_view.update(cx, |this, cx| {
                                        this.workspace.session_menu = None;
                                        this.workspace.confirm_delete(path, title, window, cx);
                                    });
                                }),
                        )
                }),
        )
    }

    fn toggle_group(
        &mut self,
        key: SharedString,
        default_open: bool,
        cx: &mut Context<HibiWindow>,
    ) {
        let current = self
            .open_groups
            .get(key.as_str())
            .copied()
            .unwrap_or(default_open);
        self.open_groups.insert(key.to_string(), !current);
        cx.notify();
    }

    /// Whether a run, shown or parked, is working this chat's session.
    fn is_working(&self, path: &Path) -> bool {
        self.runs.working().any(|session| session == path)
    }

    /// How many runs are going, shown and parked. The quit warning counts them.
    pub(super) fn working_count(&self) -> usize {
        self.runs.len()
    }

    /// Stop every run, shown and parked, for quitting.
    pub(super) fn stop_all_runs(&mut self) {
        for run in self.runs.iter_mut() {
            run.stop.store(true, Ordering::Relaxed);
        }
    }

    /// One FLOWERS frame after a working chat's title, in the reply activity
    /// line's colour. flex_none so a long title truncates before it.
    fn working_spinner(
        &self,
        glyph: &'static str,
        index: usize,
        cx: &gpui::App,
    ) -> impl IntoElement {
        div()
            .id(("chat-working", index))
            .flex_none()
            .text_color(cx.theme().colors.primary)
            .tooltip(|_, cx| cx.new(|_| Tooltip::new("Working")).into())
            .child(glyph)
    }

    /// One 320 ms timer drives every sidebar spinner, at begin_activity's
    /// speed. It runs only while some run has a session; idle means no timer.
    fn sync_working_tick(&mut self, cx: &mut Context<HibiWindow>) {
        if self.runs.working().next().is_none() {
            self.working_tick = None;
            return;
        }
        if self.working_tick.is_some() {
            return;
        }
        self.working_tick = Some(cx.spawn(async move |view, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(320))
                .await;
            let keep = view.update(cx, |this, cx| {
                if this.workspace.runs.working().next().is_none() {
                    return false;
                }
                this.workspace.working_frame = (this.workspace.working_frame + 1) % FLOWERS.len();
                cx.notify();
                true
            });
            if !matches!(keep, Ok(true)) {
                break;
            }
        }));
    }

    fn begin_activity(&mut self, cx: &mut Context<HibiWindow>) {
        // Each run starts with its thinking closed; opening is a deliberate click.
        self.show_thinking = false;
        let spinner = cx.spawn(async move |view, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(320))
                .await;
            let keep = view.update(cx, |this, cx| {
                let Some(activity) = &mut this.workspace.activity else {
                    return false;
                };
                activity.frame = (activity.frame + 1) % FLOWERS.len();
                cx.notify();
                true
            });
            if !matches!(keep, Ok(true)) {
                break;
            }
        });
        self.activity = Some(Activity {
            started: Instant::now(),
            frame: 0,
            phase: "Thinking…".into(),
            waiting: false,
            _spinner: spinner,
        });
    }

    fn send(
        &mut self,
        prompt: chat_run::RunPrompt,
        clear_draft_on_accept: bool,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        if self.runs.shown.is_some()
            || self.choosing_project
            || !self.has_workspace()
            || self.project_page.is_some()
            || self.settings_open
        {
            return;
        }
        let id = self.next_run_id;
        self.next_run_id += 1;
        let folder = self.folder.clone();
        let run_folder = folder.clone();
        let selected = self.selected.as_ref().map(|chat| chat.path.clone());
        let session = selected.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let transcript_prompt = prompt.text.clone();
        let attachment_names = prompt
            .attachments
            .iter()
            .map(|item| item.name.clone())
            .collect();
        let (send, mut receive) = tokio::sync::mpsc::channel(8);
        let (controls, control_rx) = std::sync::mpsc::sync_channel(8);
        let worker = std::thread::Builder::new()
            .name("hibi-chat".into())
            .spawn(move || {
                let result =
                    chat_run::run(&folder, selected, prompt, &worker_stop, control_rx, &send);
                let result = result.map(|finished| (finished, recent_chats(&folder)));
                let _ = send.blocking_send(chat_run::Update::Finished(result));
            });
        if let Err(error) = worker {
            self.composer.update(cx, |composer, cx| {
                composer.finished(Some(format!("Couldn't start chat. {error}")), window, cx);
            });
            return;
        }
        self.runs.shown = Some(ActiveChat {
            id,
            folder: run_folder,
            prompt: transcript_prompt,
            transcript: LiveTranscript::default(),
            attachments: attachment_names,
            stop,
            controls,
            queued: Vec::new(),
            clear_draft_on_accept,
            accepted: false,
            session,
            view: None,
        });
        self.begin_activity(cx);
        self.composer
            .update(cx, |composer, cx| composer.started(cx));
        self.sync_working_tick(cx);
        self.scroll.scroll_to_bottom();
        cx.notify();

        cx.spawn_in(window, async move |view, cx| {
            while let Some(event) = receive.recv().await {
                if let chat_run::Update::Finished(result) = event {
                    let _ = view.update_in(cx, |this, window, cx| {
                        this.workspace.finish_run(id, result, window, cx);
                    });
                    return;
                }
                if view
                    .update_in(cx, |this, window, cx| {
                        let workspace = &mut this.workspace;
                        let follow = workspace.following_chat();
                        let Some((run, shown)) = workspace.runs.get_mut(id) else {
                            return;
                        };
                        let transcript = &mut run.transcript;
                        let mut session_arrived = false;
                        // Run state always goes to its own run, parked or not.
                        // Screen state (composer, activity, scroll) only
                        // applies while the run is the one on screen.
                        match event {
                            chat_run::Update::Accepted => {
                                run.accepted = true;
                                if shown {
                                    // A queued or steered run starts here too, so an
                                    // open thinking panel never carries into it.
                                    workspace.show_thinking = false;
                                    if let Some(activity) = &mut workspace.activity {
                                        activity.phase = "Thinking…".into();
                                    }
                                    workspace.composer.update(cx, |composer, cx| {
                                        composer.accepted(run.clear_draft_on_accept, window, cx)
                                    })
                                }
                            }
                            chat_run::Update::QueueReply(reply) => {
                                if shown {
                                    workspace.composer.update(cx, |composer, cx| {
                                        composer.queue_reply(reply, window, cx)
                                    })
                                }
                            }
                            chat_run::Update::Session(path) => {
                                run.session = Some(path);
                                session_arrived = true;
                            }
                            chat_run::Update::Queue(items) => run.queued = items,
                            chat_run::Update::Notice(text) => {
                                if shown {
                                    workspace
                                        .composer
                                        .update(cx, |composer, cx| composer.notice(text, cx))
                                }
                            }
                            chat_run::Update::Rejected(text) => {
                                if shown {
                                    workspace
                                        .composer
                                        .update(cx, |composer, cx| composer.rejected(text, cx))
                                }
                            }
                            chat_run::Update::AccountLimit(retry) => {
                                if shown {
                                    workspace.composer.update(cx, |composer, cx| {
                                        composer.account_limit(retry, cx)
                                    });
                                    // Load which windows are full; a failed
                                    // load leaves the banner's defaults.
                                    let load = Self::fetch_usage(cx);
                                    cx.spawn(async move |view, cx| {
                                        let usage = load.await;
                                        let _ = view.update(cx, |this, cx| {
                                            if let Ok(usage) = usage {
                                                this.workspace.composer.update(
                                                    cx,
                                                    |composer, cx| {
                                                        composer.limit_usage(
                                                            usage.five_hours,
                                                            usage.week,
                                                            cx,
                                                        )
                                                    },
                                                );
                                            }
                                        });
                                    })
                                    .detach();
                                }
                            }
                            chat_run::Update::Text(text) => {
                                transcript.text(&text);
                                if shown {
                                    if let Some(activity) = &mut workspace.activity {
                                        if !matches!(activity.phase.as_str(), "Working…") {
                                            activity.phase = "Working…".into();
                                        }
                                        activity.waiting = false;
                                    }
                                    workspace
                                        .composer
                                        .update(cx, |composer, cx| composer.waiting(false, cx));
                                }
                            }
                            chat_run::Update::User(text) => transcript.user(text),
                            chat_run::Update::AssistantDone(text) => {
                                transcript.finish_assistant(text)
                            }
                            chat_run::Update::ToolStarted {
                                name,
                                activity: tool,
                            } => {
                                if shown {
                                    if let Some(activity) = &mut workspace.activity {
                                        activity.phase = tool_phase(&name).into();
                                    }
                                }
                                transcript.tool_started(name, tool)
                            }
                            chat_run::Update::ToolDone { id: tool_id, tool } => {
                                if shown {
                                    if let Some(activity) = &mut workspace.activity {
                                        activity.phase = "Working…".into();
                                    }
                                }
                                transcript.tool_finished(tool_id, tool)
                            }
                            chat_run::Update::Thinking(delta) => {
                                transcript.thinking(&delta);
                            }
                            chat_run::Update::Compacting(compacting) => {
                                if shown {
                                    if let Some(activity) = &mut workspace.activity {
                                        if compacting {
                                            activity.phase = "Compacting…".into();
                                        }
                                    }
                                }
                            }
                            chat_run::Update::Waiting(waiting) => {
                                if shown {
                                    if let Some(activity) = &mut workspace.activity {
                                        activity.waiting = waiting;
                                    }
                                    workspace
                                        .composer
                                        .update(cx, |composer, cx| composer.waiting(waiting, cx));
                                }
                            }
                            chat_run::Update::Finished(_) => return,
                        }
                        if shown {
                            if follow {
                                workspace.scroll.scroll_to_bottom();
                            }
                            cx.notify();
                        }
                        if session_arrived {
                            // A new chat's row can now show a working spinner.
                            workspace.sync_working_tick(cx);
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = view.update_in(cx, |this, window, cx| {
                this.workspace.finish_run(
                    id,
                    Err("The chat stopped unexpectedly.".into()),
                    window,
                    cx,
                );
            });
        })
        .detach();
    }

    fn following_chat(&self) -> bool {
        self.scroll.max_offset().y + self.scroll.offset().y <= px(24.)
    }

    /// A run settled. Remove it from the store, then update the screen only
    /// if it was the shown one; a parked run just refreshes its folder's chat
    /// list, or keeps its error for the next time its chat opens.
    fn finish_run(
        &mut self,
        id: u64,
        result: Result<(chat_run::Finished, Result<Vec<SavedSession>, String>), String>,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        let Some((run, shown)) = self.runs.remove(id) else {
            return;
        };
        self.sync_working_tick(cx);
        if shown {
            let outage = result.as_ref().err().and_then(|error| {
                outage_resend(error, &run.prompt, &run.attachments, &run.transcript)
            });
            self.finish(result, window, cx);
            if let Some(resend) = outage {
                self.composer
                    .update(cx, |composer, cx| composer.outage(resend, cx));
            }
            return;
        }
        match result {
            Ok((_, chats)) => {
                if run.folder == self.folder {
                    self.chats = Some(chats);
                    cx.notify();
                }
            }
            Err(error) => {
                if let Some(session) = run.session {
                    self.background_errors.insert(session, error);
                }
            }
        }
    }

    fn finish(
        &mut self,
        result: Result<(chat_run::Finished, Result<Vec<SavedSession>, String>), String>,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        let follow = self.following_chat();
        let notice = match result {
            Ok((finished, chats)) => {
                self.composer
                    .update(cx, |composer, cx| composer.context(finished.context, cx));
                if let Some((path, preview)) = finished.saved {
                    let title = chats
                        .as_ref()
                        .ok()
                        .and_then(|chats| chats.iter().find(|item| item.path == path))
                        .map(|item| item.title.clone())
                        .unwrap_or_else(|| "Chat".into());
                    self.composer.update(cx, |composer, cx| {
                        composer.show_model(
                            preview.model.clone(),
                            Some(preview.thinking.clone()),
                            cx,
                        );
                    });
                    self.selected = Some(SelectedChat {
                        title,
                        path,
                        questions: questions::QuestionForm::from_preview(&preview),
                        preview: Some(Ok(preview)),
                    });
                }
                self.chats = Some(chats);
                finished.notice
            }
            Err(error) => Some(error),
        };
        self.activity = None;
        self.refresh_details(cx);
        self.composer
            .update(cx, |composer, cx| composer.finished(notice, window, cx));
        if follow {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    fn open(
        &mut self,
        path: PathBuf,
        title: String,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        if self.choosing_project || !self.has_workspace() {
            return;
        }
        self.settings_open = false;
        self.project_page = None;
        cx.notify();
        if self
            .selected
            .as_ref()
            .is_some_and(|chat| chat.path == path && !matches!(chat.preview, Some(Err(_))))
        {
            return;
        }
        if self
            .runs
            .shown
            .as_ref()
            .is_some_and(|run| run.session.as_deref() == Some(path.as_path()))
        {
            return;
        }
        if !self.park_run(window, cx) {
            return;
        }
        // A parked run for this chat comes back on screen with the chat as it
        // was when you left it, plus its live transcript.
        if let Some(mut run) = self.runs.take(&path) {
            let view = run.view.take();
            let accepted = run.accepted;
            self.runs.shown = Some(run);
            self.reset_chat(cx);
            let model = view
                .as_ref()
                .and_then(|chat| chat.preview.as_ref()?.as_ref().ok())
                .map(|preview| (preview.model.clone(), preview.thinking.clone()));
            self.selected = view;
            self.composer.update(cx, |composer, cx| {
                if let Some((model, thinking)) = model {
                    composer.show_model(model, Some(thinking), cx);
                }
                composer.started(cx);
                if accepted {
                    composer.accepted(false, window, cx);
                }
            });
            self.begin_activity(cx);
            self.scroll.scroll_to_bottom();
            self.load_models(false, cx);
            self.refresh_details(cx);
            cx.notify();
            return;
        }
        if let Some(error) = self.background_errors.remove(&path) {
            self.composer
                .update(cx, |composer, cx| composer.notice(error, cx));
        }

        self.model = None;
        self.catalog_task.take();
        self.composer
            .update(cx, |composer, cx| composer.reset_model(cx));
        self.open_groups.clear();
        self.selected = Some(SelectedChat {
            title,
            path: path.clone(),
            preview: None,
            questions: None,
        });
        let folder = self.folder.clone();
        let load = cx.background_executor().spawn(async move {
            desktop::chat_preview(&folder, &path).map_err(|error| error.to_string())
        });
        // Replacing the task prevents an earlier selection from updating the visible chat.
        self.opening = Some(cx.spawn(async move |view, cx| {
            let preview = load.await;
            let _ = view.update(cx, |this, cx| {
                if let Some(chat) = &mut this.workspace.selected {
                    let model = preview
                        .as_ref()
                        .ok()
                        .and_then(|preview| preview.model.clone());
                    let thinking = preview
                        .as_ref()
                        .ok()
                        .map(|preview| preview.thinking.clone());
                    if this.workspace.model.is_none() {
                        this.workspace
                            .composer
                            .update(cx, |composer, cx| composer.show_model(model, thinking, cx));
                    }
                    chat.questions = preview
                        .as_ref()
                        .ok()
                        .and_then(questions::QuestionForm::from_preview);
                    let older = preview
                        .as_ref()
                        .is_ok_and(|preview| preview.has_older_messages);
                    chat.preview = Some(preview);
                    this.workspace.chat_older_skip = if older { 40 } else { 0 };
                    this.workspace.chat_older_busy = false;
                    this.workspace.chat_restore.set(None);
                    this.workspace.scroll.scroll_to_bottom();
                    this.workspace.load_models(false, cx);
                    this.workspace.refresh_details(cx);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn render(
        &self,
        account: &Account,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) -> impl IntoElement {
        let chats = match self.chats.as_ref() {
            Some(Ok(chats)) if chats.is_empty() => sidebar_note("No saved chats".into()),
            Some(Ok(chats)) => div().flex().flex_col().gap_1().children(
                chats
                    .iter()
                    .take(SIDEBAR_CHAT_LIMIT)
                    .enumerate()
                    .map(|(index, chat)| {
                        let active = self
                            .selected
                            .as_ref()
                            .is_some_and(|saved| saved.path == chat.path);
                        let (glyph, _) = row_state(self.is_working(&chat.path), self.working_frame);
                        let path = chat.path.clone();
                        let title = chat.title.clone();
                        let key_path = path.clone();
                        let key_title = title.clone();
                        let menu_path = path.clone();
                        let menu_title = title.clone();
                        div()
                            .id(("saved-chat", index))
                            .w_full()
                            .pl_7()
                            .pr_2()
                            .py(px(4.))
                            .rounded_md()
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .text_sm()
                            .text_color(rgb(0xd7d7d7))
                            .cursor_pointer()
                            .focusable()
                            .tab_index(0)
                            .hover(|row| row.bg(rgb(0x303030)))
                            .focus(|row| row.border_color(rgb(0xefefef)))
                            .when(active, |row| {
                                row.bg(rgb(0x383838)).text_color(rgb(0xf5f5f5))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.workspace.open(path.clone(), title.clone(), window, cx);
                            }))
                            .on_key_down(cx.listener(
                                move |this, event: &gpui::KeyDownEvent, window, cx| {
                                    if !event.is_held
                                        && matches!(event.keystroke.key.as_str(), "enter" | "space")
                                    {
                                        this.workspace.open(
                                            key_path.clone(),
                                            key_title.clone(),
                                            window,
                                            cx,
                                        );
                                    }
                                },
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(chat.title.clone()),
                                    )
                                    .children(
                                        glyph.map(|glyph| self.working_spinner(glyph, index, cx)),
                                    )
                                    .child(self.session_menu_button(
                                        cx,
                                        0,
                                        index,
                                        &menu_path,
                                        &menu_title,
                                    )),
                            )
                    }),
            ),
            Some(Err(error)) => sidebar_note(format!("Couldn't load saved chats. {error}")),
            None => sidebar_note("Loading saved chats…".into()),
        };

        let footer = self.profile_button(account, cx);

        div()
            .id("workspace")
            .relative()
            .flex()
            .size_full()
            .on_mouse_move(
                cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                    if let Some(offset) = this.workspace.resizing {
                        if event.pressed_button != Some(gpui::MouseButton::Left) {
                            this.workspace.resizing = None;
                        } else {
                            let maximum = (window.viewport_size().width - px(390.)).min(px(340.));
                            this.workspace.sidebar_width =
                                (event.position.x - offset).clamp(px(160.), maximum.max(px(160.)));
                        }
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.workspace.resizing.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .bg(rgb(0x171717))
            .text_color(rgb(0xf3f3f3))
            .child(
                div()
                    .w(self.sidebar_width)
                    .flex_none()
                    .flex()
                    .flex_col()
                    .border_r_1()
                    .border_color(rgb(0x363636))
                    .bg(rgb(0x212121))
                    .children(INSET_TITLEBAR.then(|| div().h(px(44.)).flex_none()))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .px_2()
                            .pb_3()
                            .child(
                                sidebar_action("new-chat", "New Chat", "sidebar/plus.svg")
                                    .disabled(self.choosing_project || self.standalone.is_none())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.workspace.show_standalone(true, window, cx)
                                    })),
                            )
                            .child(
                                sidebar_action("search-chats", "Search", "sidebar/search.svg")
                                    .disabled(
                                        self.runs.shown.is_some()
                                            || self.choosing_project
                                            || !self.has_workspace(),
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.workspace.show_search(window, cx)
                                    })),
                            )
                            .child(
                                sidebar_action("projects", "Projects", "sidebar/folder.svg")
                                    .selected(!self.settings_open && self.project_page.is_some())
                                    .disabled(self.runs.shown.is_some() || self.choosing_project)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.workspace.show_projects(cx);
                                    })),
                            ),
                    )
                    .child(self.project_sidebar(chats, cx))
                    .child(
                        div()
                            .border_t_1()
                            .border_color(rgb(0x363636))
                            .px_3()
                            .py_2()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(div().flex_1().min_w_0().pl_1().child(footer))
                            .child(self.settings_button(cx)),
                    ),
            )
            .child(if self.settings_open {
                self.settings(account, cx).into_any_element()
            } else if let Some(page) = self.project_page {
                self.projects_view(page, window, cx).into_any_element()
            } else {
                self.conversation(window, cx).into_any_element()
            })
            .children(
                self.details_visible(window)
                    .then(|| self.right_sidebar(window, cx)),
            )
            .child(
                div()
                    .id("sidebar-divider")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(self.sidebar_width - px(3.))
                    .w(px(6.))
                    .cursor(gpui::CursorStyle::ResizeColumn)
                    .hover(|handle| handle.bg(rgb(0x626262)))
                    .when(self.resizing.is_some(), |handle| handle.bg(rgb(0x828282)))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            this.workspace.resizing =
                                Some(event.position.x - this.workspace.sidebar_width);
                            cx.notify();
                        }),
                    ),
            )
    }

    fn toggle_settings(&mut self, signed_in: bool, cx: &mut Context<HibiWindow>) {
        self.settings_open = !self.settings_open;
        if self.settings_open {
            if self.providers_open {
                self.refresh_providers(cx);
            } else if signed_in {
                self.load_account_usage(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn refresh_providers(&self, cx: &mut Context<HibiWindow>) {
        self.providers.update(cx, |list, cx| list.refresh(cx));
    }

    fn settings_button(&self, cx: &mut Context<HibiWindow>) -> impl IntoElement {
        div()
            .id("workspace-settings")
            .size(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .text_base()
            .text_color(rgb(0xc6c6c6))
            .when(self.settings_open, |button| {
                button.bg(rgb(0x383838)).text_color(rgb(0xffffff))
            })
            .cursor_pointer()
            .focusable()
            .tab_index(0)
            .hover(|button| button.bg(rgb(0x303030)).text_color(rgb(0xffffff)))
            .focus(|button| button.bg(rgb(0x454545)))
            .tooltip(|_, cx| cx.new(|_| Tooltip::new("Settings")).into())
            .on_click(cx.listener(|this, _, _, cx| {
                this.workspace
                    .toggle_settings(matches!(this.account, Account::SignedIn(_)), cx)
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.workspace
                        .toggle_settings(matches!(this.account, Account::SignedIn(_)), cx);
                }
            }))
            .child("⚙︎")
    }

    fn settings(&self, account: &Account, cx: &mut Context<HibiWindow>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .h(px(44.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_5()
                    .child(
                        div()
                            .id("settings-back")
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .text_sm()
                            .text_color(rgb(0xc6c6c6))
                            .cursor_pointer()
                            .focusable()
                            .tab_index(0)
                            .hover(|button| button.bg(rgb(0x303030)))
                            .focus(|button| button.bg(rgb(0x454545)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.workspace.toggle_settings(
                                    matches!(this.account, Account::SignedIn(_)),
                                    cx,
                                )
                            }))
                            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                                if !event.is_held
                                    && matches!(event.keystroke.key.as_str(), "enter" | "space")
                                {
                                    this.workspace.toggle_settings(
                                        matches!(this.account, Account::SignedIn(_)),
                                        cx,
                                    );
                                }
                            }))
                            .child("‹  Back to chat"),
                    ),
            )
            .child(
                div()
                    .id("settings-content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_6()
                    .py_4()
                    .child(
                        div()
                            .mx_auto()
                            .max_w(px(600.))
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(
                                div()
                                    .text_size(px(28.))
                                    .line_height(px(34.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Settings"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .w(px(182.))
                                    .gap_1()
                                    .p_1()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(rgb(0x333333))
                                    .bg(rgb(0x202020))
                                    .child(
                                        Button::new("account-settings-tab")
                                            .small()
                                            .w(px(84.))
                                            .ghost()
                                            .label("Account")
                                            .selected(!self.providers_open)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.workspace.providers_open = false;
                                                if matches!(this.account, Account::SignedIn(_)) {
                                                    this.workspace.load_account_usage(cx);
                                                }
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("providers-settings-tab")
                                            .small()
                                            .w(px(84.))
                                            .ghost()
                                            .label("Providers")
                                            .selected(self.providers_open)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.workspace.providers_open = true;
                                                this.workspace.refresh_providers(cx);
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(if self.providers_open {
                                self.providers.clone().into_any_element()
                            } else {
                                self.account_settings(account, cx).into_any_element()
                            }),
                    ),
            )
    }

    fn reply_activity(&self, cx: &mut Context<HibiWindow>) -> Option<gpui::AnyElement> {
        let activity = self.activity.as_ref()?;
        let phase = if activity.waiting {
            "Waiting…"
        } else {
            activity.phase.as_str()
        };
        let elapsed = activity.started.elapsed().as_secs();
        Some(
            div()
                .id("open-effort")
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .cursor_pointer()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(cx.theme().colors.primary)
                .tooltip(|_, cx| cx.new(|_| Tooltip::new("Show the model's thinking")).into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.workspace.show_thinking = !this.workspace.show_thinking;
                    cx.notify();
                }))
                .child("Hibi")
                .child(FLOWERS[activity.frame])
                .child(phase.to_owned())
                .child(div().flex_none().child(format!("· {elapsed}s")))
                .into_any_element(),
        )
    }

    fn conversation(&self, window: &mut Window, cx: &mut Context<HibiWindow>) -> impl IntoElement {
        // After older entries prepend, keep the reader where they were: restore
        // the distance from the bottom once the new content has been laid out.
        if let Some(dist) = self.chat_restore.take() {
            let max = self.scroll.max_offset().y;
            self.scroll.set_offset(gpui::point(px(0.), -(max - dist)));
        }
        let show_details = self.details_visible(window);
        let toggle: transcript::GroupToggle = {
            let view = cx.entity();
            Rc::new(move |key, default_open, _, cx| {
                view.update(cx, |this, cx| {
                    this.workspace.toggle_group(key, default_open, cx);
                });
            })
        };
        self.composer.update(cx, |composer, cx| {
            composer.set_inline_context(!show_details, cx)
        });
        let title = self
            .selected
            .as_ref()
            .map_or("Chats", |chat| chat.title.as_str());
        let content = match self.selected.as_ref().map(|chat| &chat.preview) {
            None if self.runs.shown.is_some() => div(),
            None => transcript_note("Start a conversation or choose a saved chat.".into()),
            Some(None) => transcript_note("Loading conversation…".into()),
            Some(Some(Err(error))) => transcript_note(format!("Couldn't open this chat. {error}")),
            Some(Some(Ok(preview)))
                if preview.messages.is_empty() && preview.compaction.is_none() =>
            {
                transcript_note("This chat has no saved messages.".into())
            }
            Some(Some(Ok(preview))) => {
                // A compaction restarts the visible chat at its boundary: the
                // summary block stands in for the turns it replaced.
                let hidden = preview.compaction.as_ref().map_or(0, |c| c.hidden);
                let after_last_user = preview
                    .messages
                    .iter()
                    .skip(hidden)
                    .rposition(|message| matches!(message, desktop::ChatPreviewMessage::User(_)))
                    .map_or(0, |index| index + 1);
                let show_questions = self.runs.shown.is_none()
                    && self
                        .selected
                        .as_ref()
                        .is_some_and(|chat| chat.questions.is_some());
                div()
                    .flex()
                    .flex_col()
                    .gap_6()
                    .children(preview.compaction.as_ref().map(|compaction| {
                        transcript::compaction_block(compaction, window, cx)
                    }))
                    .children(self.chat_older_busy.then(|| {
                        div()
                            .text_xs()
                            .text_color(rgb(0xaaaaaa))
                            .child("Loading older messages…")
                    }))
                    .children(transcript::render_messages(
                        &preview
                            .messages
                            .iter()
                            .skip(hidden)
                            .enumerate()
                            .filter(|(index, message)| {
                                !(show_questions
                                    && *index >= after_last_user
                                    && matches!(message, desktop::ChatPreviewMessage::Tool(tool) if !tool.questions.is_empty()))
                            })
                            .collect::<Vec<_>>(),
                        "saved-message",
                        &self.open_groups,
                        &toggle,
                        window,
                        cx,
                    ))
            }
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .h(px(44.))
                    .px_6()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .gap_3()
                    .child(div().flex_1().min_w_0().truncate().child(title.to_owned()))
                    .child(self.details_button(window, cx)),
            )
            .child(
                div()
                    .id("workspace-conversation")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll(cx.listener(|this, _, _, cx| {
                        let ws = &this.workspace;
                        if ws.chat_older_busy || ws.scroll.offset().y < px(-80.) {
                            return;
                        }
                        let Some(chat) = &ws.selected else { return };
                        let Some(Ok(preview)) = &chat.preview else {
                            return;
                        };
                        if !preview.has_older_messages {
                            return;
                        }
                        let path = chat.path.clone();
                        let folder = ws.folder.clone();
                        let skip = ws.chat_older_skip;
                        let ws = &mut this.workspace;
                        ws.chat_older_busy = true;
                        let load = cx.background_executor().spawn(async move {
                            desktop::chat_preview_older(&folder, &path, skip, 40)
                                .map_err(|error| error.to_string())
                        });
                        cx.spawn(async move |view, cx| {
                            let page = load.await;
                            let _ = view.update(cx, |this, cx| {
                                let handle = &this.workspace.scroll;
                                let dist = handle.max_offset().y + handle.offset().y;
                                let ws = &mut this.workspace;
                                ws.chat_older_busy = false;
                                if let Ok(page) = page {
                                    ws.chat_older_skip += 40;
                                    ws.chat_restore.set(Some(dist));
                                    if let Some(chat) = &mut ws.selected {
                                        if let Some(Ok(preview)) = &mut chat.preview {
                                            preview.messages.splice(0..0, page.messages);
                                            preview.has_older_messages = page.has_older;
                                        }
                                    }
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                        cx.notify();
                    }))
                    .px_6()
                    .py_6()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(720.))
                            .mx_auto()
                            .child(content)
                            .children(self.pending_questions(cx))
                            .children(self.runs.shown.as_ref().map(|run| {
                                div()
                                    .pt_5()
                                    .flex()
                                    .flex_col()
                                    .gap_4()
                                    .child(
                                        div()
                                            .ml_auto()
                                            .rounded_lg()
                                            .bg(rgb(0x303030))
                                            .px_4()
                                            .py_2()
                                            .text_sm()
                                            .child(run.prompt.clone())
                                            .children((!run.attachments.is_empty()).then(|| {
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(0xbbbbbb))
                                                    .child(run.attachments.join(", "))
                                            })),
                                    )
                                    .child(run.transcript.render(
                                        &self.open_groups,
                                        &toggle,
                                        self.reply_activity(cx),
                                        self.show_thinking,
                                        window,
                                        cx,
                                    ))
                            })),
                    ),
            )
            .children(
                self.runs
                    .shown
                    .as_ref()
                    .filter(|run| !show_details && !run.queued.is_empty())
                    .map(|run| {
                        div().px_6().pb_2().child(
                            div()
                                .w_full()
                                .max_w(px(720.))
                                .mx_auto()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children(run.queued.iter().enumerate().map(|(index, prompt)| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .rounded_md()
                                        .bg(rgb(0x272727))
                                        .px_3()
                                        .py_1()
                                        .text_xs()
                                        .child(div().text_color(rgb(0xaaaaaa)).child(
                                            if prompt.steer { "Steering" } else { "Queued" },
                                        ))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(prompt.text.clone()),
                                        )
                                        .children(
                                            (!prompt.steer).then(|| {
                                                self.send_now(prompt.id.clone(), index, cx)
                                            }),
                                        )
                                })),
                        )
                    }),
            )
            .child(self.composer.clone())
    }
}

fn sidebar_action(
    id: impl Into<gpui::ElementId>,
    label: impl IntoElement,
    icon: &'static str,
) -> Button {
    Button::new(id)
        .small()
        .ghost()
        .w_full()
        .h(px(31.))
        .justify_start()
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    gpui::svg()
                        .path(icon)
                        .size(px(16.))
                        .flex_none()
                        .text_color(rgb(0xbebebe)),
                )
                .child(label),
        )
}

fn sidebar_note(text: String) -> gpui::Div {
    div()
        .px_3()
        .py_2()
        .text_xs()
        .text_color(rgb(0xaaaaaa))
        .child(text)
}

fn transcript_note(text: String) -> gpui::Div {
    div()
        .py_8()
        .text_center()
        .text_sm()
        .text_color(rgb(0xaaaaaa))
        .child(text)
}

/// A Rooxcode outage offers another model: `Some(resend)`. The failed prompt
/// is resent only when nothing came back and it had no attachments.
fn outage_resend(
    error: &str,
    prompt: &str,
    attachments: &[String],
    transcript: &LiveTranscript,
) -> Option<Option<String>> {
    is_outage(error)
        .then(|| (attachments.is_empty() && transcript.is_empty()).then(|| prompt.to_owned()))
}

fn recent_chats(folder: &std::path::Path) -> Result<Vec<SavedSession>, String> {
    desktop::sessions(folder)
        .map(|sessions| {
            sessions
                .into_iter()
                .filter(|session| session.kind == SessionKind::Chat)
                .collect()
        })
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::{row_state, FLOWERS};

    #[test]
    fn row_state_spins_only_for_working_chats() {
        assert_eq!(row_state(false, 0), (None, true));
        assert_eq!(row_state(false, 3), (None, true));
        for (frame, glyph) in FLOWERS.iter().enumerate() {
            assert_eq!(row_state(true, frame), (Some(*glyph), false));
        }
        // The frame counter wraps around the four glyphs.
        assert_eq!(row_state(true, FLOWERS.len()), (Some(FLOWERS[0]), false));
    }
}
