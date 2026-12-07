use super::providers::{Event as ProviderEvent, Providers};
use super::{
    attachments::Attachment,
    chat_run,
    composer::{Action, Composer},
    Account, HibiWindow, INSET_TITLEBAR,
};
use gpui::{div, prelude::*, px, rgb, Context, Entity, IntoElement, ScrollHandle, Task, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    tooltip::Tooltip,
    Disableable as _, IconName, Selectable as _, Sizable as _, WindowExt as _,
};
use hibiscus::desktop::{self, ChatPreview, SavedSession, SessionKind};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

mod projects;
use projects::ProjectPage;
const SIDEBAR_CHAT_LIMIT: usize = 5;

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
    active: Option<ActiveChat>,
    sidebar_width: gpui::Pixels,
    resizing: Option<gpui::Pixels>,
    settings_open: bool,
    providers_open: bool,
    providers: Entity<Providers>,
    _provider_events: gpui::Subscription,
    search: Entity<InputState>,
    search_index: usize,
    search_scroll: ScrollHandle,
    _search_events: gpui::Subscription,
    choosing_project: bool,
    project_error: Option<String>,
    project_page: Option<ProjectPage>,
    projects: Vec<PathBuf>,
    chats_task: Option<Task<()>>,
}

struct ActiveChat {
    prompt: String,
    text: String,
    attachments: Vec<String>,
    stop: Arc<AtomicBool>,
}

struct SelectedChat {
    title: String,
    path: PathBuf,
    preview: Option<Result<ChatPreview, String>>,
}

impl Workspace {
    pub(super) fn new(folder: PathBuf, window: &mut Window, cx: &mut Context<HibiWindow>) -> Self {
        let composer = cx.new(|cx| Composer::new(window, cx));
        let composer_events =
            cx.subscribe_in(
                &composer,
                window,
                |this, _, action, window, cx| match action {
                    Action::Send { text, attachments } => {
                        this.workspace
                            .send(text.clone(), attachments.clone(), window, cx)
                    }
                    Action::LoadModels => this.workspace.load_models(true, cx),
                    Action::SelectModel(model) => this.workspace.model = Some(model.clone()),
                    Action::Stop => {
                        if let Some(active) = &this.workspace.active {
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
            active: None,
            sidebar_width: px(224.),
            resizing: None,
            settings_open: false,
            providers_open: false,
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
            chats_task: None,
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

    fn has_project(&self) -> bool {
        self.projects.contains(&self.folder)
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<HibiWindow>) {
        if self.active.is_some() || self.choosing_project || !self.has_project() {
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
        cx.notify();
    }

    fn reset_chat(&mut self, cx: &mut Context<HibiWindow>) {
        self.selected = None;
        self.opening.take();
        self.model = None;
        self.catalog_task.take();
        self.composer
            .update(cx, |composer, cx| composer.reset_model(cx));
    }

    fn show_search(&mut self, window: &mut Window, cx: &mut Context<HibiWindow>) {
        if self.choosing_project || !self.has_project() {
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
            self.open(path, title, cx);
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
            Some(Ok(_)) if query.is_empty() => "No saved chats in this project.",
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
                            .rounded_md()
                            .bg(rgb(0x1f1f1f))
                            .child(
                                Input::new(&self.search).appearance(false).w_full().prefix(
                                    gpui::svg()
                                        .path("sidebar/search.svg")
                                        .size(px(16.))
                                        .text_color(rgb(0xadadad)),
                                ),
                            ),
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
            });
        }));
    }

    fn send(
        &mut self,
        prompt: String,
        attachments: Vec<Attachment>,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        if self.active.is_some()
            || self.choosing_project
            || !self.has_project()
            || self.project_page.is_some()
            || self.settings_open
        {
            return;
        }
        let folder = self.folder.clone();
        let selected = self.selected.as_ref().map(|chat| chat.path.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let worker_prompt = prompt.clone();
        let model = self.model.clone();
        let attachment_names = attachments.iter().map(|item| item.name.clone()).collect();
        let (send, mut receive) = tokio::sync::mpsc::channel(8);
        let worker = std::thread::Builder::new()
            .name("hibi-chat".into())
            .spawn(move || {
                let result = chat_run::run(
                    &folder,
                    selected,
                    &worker_prompt,
                    &attachments,
                    model.as_ref(),
                    &worker_stop,
                    &send,
                );
                let result = result.map(|finished| (finished, recent_chats(&folder)));
                let _ = send.blocking_send(chat_run::Update::Finished(result));
            });
        if let Err(error) = worker {
            self.composer.update(cx, |composer, cx| {
                composer.finished(Some(format!("Couldn't start chat. {error}")), window, cx);
            });
            return;
        }
        self.active = Some(ActiveChat {
            prompt,
            text: String::new(),
            attachments: attachment_names,
            stop,
        });
        self.composer
            .update(cx, |composer, cx| composer.started(cx));
        self.scroll.scroll_to_bottom();
        cx.notify();

        cx.spawn_in(window, async move |view, cx| {
            while let Some(event) = receive.recv().await {
                let done = match event {
                    chat_run::Update::Text(text) => {
                        if view
                            .update_in(cx, |this, _, cx| {
                                if let Some(active) = &mut this.workspace.active {
                                    active.text.push_str(&text);
                                    this.workspace.scroll.scroll_to_bottom();
                                    cx.notify();
                                }
                            })
                            .is_err()
                        {
                            return;
                        }
                        false
                    }
                    chat_run::Update::Finished(result) => {
                        let _ = view.update_in(cx, |this, window, cx| {
                            this.workspace.finish(result, window, cx);
                        });
                        true
                    }
                };
                if done {
                    return;
                }
            }
            let _ = view.update_in(cx, |this, window, cx| {
                this.workspace
                    .finish(Err("The chat stopped unexpectedly.".into()), window, cx);
            });
        })
        .detach();
    }

    fn finish(
        &mut self,
        result: Result<(chat_run::Finished, Result<Vec<SavedSession>, String>), String>,
        window: &mut Window,
        cx: &mut Context<HibiWindow>,
    ) {
        let notice = match result {
            Ok((finished, chats)) => {
                if let Some((path, preview)) = finished.saved {
                    let title = chats
                        .as_ref()
                        .ok()
                        .and_then(|chats| chats.iter().find(|item| item.path == path))
                        .map(|item| item.title.clone())
                        .unwrap_or_else(|| "Chat".into());
                    self.composer.update(cx, |composer, cx| {
                        composer.show_model(preview.model.clone(), cx);
                    });
                    self.selected = Some(SelectedChat {
                        title,
                        path,
                        preview: Some(Ok(preview)),
                    });
                }
                self.chats = Some(chats);
                finished.notice
            }
            Err(error) => Some(error),
        };
        self.active = None;
        self.composer
            .update(cx, |composer, cx| composer.finished(notice, window, cx));
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn open(&mut self, path: PathBuf, title: String, cx: &mut Context<HibiWindow>) {
        if self.active.is_some() || self.choosing_project || !self.has_project() {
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

        self.model = None;
        self.catalog_task.take();
        self.composer
            .update(cx, |composer, cx| composer.reset_model(cx));
        self.selected = Some(SelectedChat {
            title,
            path: path.clone(),
            preview: None,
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
                    if this.workspace.model.is_none() {
                        this.workspace
                            .composer
                            .update(cx, |composer, cx| composer.show_model(model, cx));
                    }
                    chat.preview = Some(preview);
                    this.workspace.scroll.scroll_to_bottom();
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    pub(super) fn render(
        &self,
        account: &Account,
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
                        let path = chat.path.clone();
                        let title = chat.title.clone();
                        let key_path = path.clone();
                        let key_title = title.clone();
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
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.workspace.open(path.clone(), title.clone(), cx);
                            }))
                            .on_key_down(cx.listener(
                                move |this, event: &gpui::KeyDownEvent, _, cx| {
                                    if !event.is_held
                                        && matches!(event.keystroke.key.as_str(), "enter" | "space")
                                    {
                                        this.workspace.open(
                                            key_path.clone(),
                                            key_title.clone(),
                                            cx,
                                        );
                                    }
                                },
                            ))
                            .child(div().truncate().child(chat.title.clone()))
                    }),
            ),
            Some(Err(error)) => sidebar_note(format!("Couldn't load saved chats. {error}")),
            None => sidebar_note("Loading saved chats…".into()),
        };

        let footer = match account {
            Account::SignedIn(name) => div()
                .text_sm()
                .truncate()
                .child(name.clone())
                .into_any_element(),
            Account::SignedOut => div()
                .id("workspace-sign-in")
                .text_sm()
                .text_color(rgb(0xefefef))
                .cursor_pointer()
                .focusable()
                .tab_index(0)
                .focus(|button| button.underline())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.browsing = false;
                    cx.notify();
                }))
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        this.browsing = false;
                        cx.notify();
                    }
                }))
                .child("Sign in to Reka Bytes")
                .into_any_element(),
            Account::Loading => div()
                .text_sm()
                .child("Checking account…")
                .into_any_element(),
        };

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
                                    .disabled(
                                        self.active.is_some()
                                            || self.choosing_project
                                            || !self.has_project(),
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.workspace.new_chat(window, cx)
                                    })),
                            )
                            .child(
                                sidebar_action("search-chats", "Search", "sidebar/search.svg")
                                    .disabled(
                                        self.active.is_some()
                                            || self.choosing_project
                                            || !self.has_project(),
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.workspace.show_search(window, cx)
                                    })),
                            )
                            .child(
                                sidebar_action("projects", "Projects", "sidebar/folder.svg")
                                    .selected(!self.settings_open && self.project_page.is_some())
                                    .disabled(self.active.is_some() || self.choosing_project)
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
                self.projects_view(page, cx).into_any_element()
            } else {
                self.conversation().into_any_element()
            })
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

    fn toggle_settings(&mut self, cx: &mut Context<HibiWindow>) {
        self.settings_open = !self.settings_open;
        if self.settings_open && self.providers_open {
            self.refresh_providers(cx);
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
            .on_click(cx.listener(|this, _, _, cx| this.workspace.toggle_settings(cx)))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.workspace.toggle_settings(cx);
                }
            }))
            .child("⚙︎")
    }

    fn settings(&self, account: &Account, cx: &mut Context<HibiWindow>) -> impl IntoElement {
        let status = match account {
            Account::SignedIn(name) => name.as_str(),
            Account::SignedOut => "Signed out",
            Account::Loading => "Checking account…",
        };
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
                            .on_click(
                                cx.listener(|this, _, _, cx| this.workspace.toggle_settings(cx)),
                            )
                            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                                if !event.is_held
                                    && matches!(event.keystroke.key.as_str(), "enter" | "space")
                                {
                                    this.workspace.toggle_settings(cx);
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
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .rounded_lg()
                                    .border_1()
                                    .border_color(rgb(0x363636))
                                    .bg(rgb(0x212121))
                                    .p_4()
                                    .text_sm()
                                    .child(div().flex_none().child("Reka Bytes"))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(rgb(0xbcbcbc))
                                            .child(status.to_owned()),
                                    )
                                    .into_any_element()
                            }),
                    ),
            )
    }

    fn conversation(&self) -> impl IntoElement {
        let title = self
            .selected
            .as_ref()
            .map_or("Chats", |chat| chat.title.as_str());
        let content = match self.selected.as_ref().map(|chat| &chat.preview) {
            None if self.active.is_some() => div(),
            None => transcript_note("Start a conversation or choose a saved chat.".into()),
            Some(None) => transcript_note("Loading conversation…".into()),
            Some(Some(Err(error))) => transcript_note(format!("Couldn't open this chat. {error}")),
            Some(Some(Ok(preview))) if preview.messages.is_empty() => {
                transcript_note("This chat has no saved text messages.".into())
            }
            Some(Some(Ok(preview))) => div()
                .flex()
                .flex_col()
                .gap_6()
                .children(preview.has_older_messages.then(|| {
                    div()
                        .text_xs()
                        .text_color(rgb(0xaaaaaa))
                        .child("Showing the latest 40 text messages")
                }))
                .children(preview.messages.iter().map(|message| {
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .when(message.from_user, |turn| turn.items_end())
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(if message.from_user {
                                    rgb(0xcbcbcb)
                                } else {
                                    rgb(0xefefef)
                                })
                                .child(if message.from_user { "You" } else { "Hibi" }),
                        )
                        .child(
                            div()
                                .text_sm()
                                .line_height(px(23.))
                                .min_w_0()
                                .when(message.from_user, |bubble| {
                                    bubble
                                        .max_w(gpui::relative(0.87))
                                        .bg(rgb(0x303030))
                                        .rounded_lg()
                                        .px_4()
                                        .py_2()
                                })
                                .child(message.text.clone()),
                        )
                })),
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
                    .child(div().min_w_0().truncate().child(title.to_owned())),
            )
            .child(
                div()
                    .id("workspace-conversation")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px_6()
                    .py_6()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(720.))
                            .mx_auto()
                            .child(content)
                            .children(self.active.as_ref().map(|run| {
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
                                    .children((!run.text.is_empty()).then(|| {
                                        div().text_sm().line_height(px(23.)).child(run.text.clone())
                                    }))
                            })),
                    ),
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
            gpui::svg()
                .path(icon)
                .size(px(16.))
                .text_color(rgb(0xbebebe)),
        )
        .child(label)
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
