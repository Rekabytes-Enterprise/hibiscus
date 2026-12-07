use gpui::{div, prelude::*, px, rgb, Context, Entity, EventEmitter, IntoElement, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{Input, InputState},
    Disableable as _, Sizable as _,
};
use hibiscus::desktop::{self, ChatGptSignIn, ProviderInfo};
use tokio::sync::oneshot;

pub(super) enum Event {
    OpenRekaSignIn,
    CredentialsChanged,
}

pub(super) struct Providers {
    list: Option<Result<Vec<ProviderInfo>, String>>,
    reka_connected: bool,
    key: Entity<InputState>,
    editing: Option<String>,
    browser: Option<oneshot::Sender<()>>,
    error: Option<String>,
    busy: bool,
}

impl EventEmitter<Event> for Providers {}

impl Providers {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            list: None,
            reka_connected: false,
            key: cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder("Paste API key")
            }),
            editing: None,
            browser: None,
            error: None,
            busy: false,
        }
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.run_change(None, cx);
    }

    fn edit_key(&mut self, provider: String, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        self.editing = Some(provider);
        self.key.update(cx, |key, cx| {
            key.set_value("", window, cx);
            key.focus(window, cx);
        });
        cx.notify();
    }

    fn clear_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = None;
        self.key.update(cx, |key, cx| key.set_value("", window, cx));
        cx.notify();
    }

    fn save_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(provider) = self.editing.clone() else {
            return;
        };
        let key = self.key.read(cx).value().trim().to_owned();
        if key.is_empty() {
            self.error = Some("Enter an API key.".into());
            cx.notify();
            return;
        }
        self.clear_key(window, cx);
        self.run_change(Some(Change::SaveKey { provider, key }), cx);
    }

    fn run_change(&mut self, change: Option<Change>, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let changed = change.is_some();
        let task = cx.background_executor().spawn(async move {
            match change {
                Some(Change::SaveKey { provider, key }) => desktop::save_api_key(&provider, &key),
                Some(Change::Disconnect(provider)) => desktop::sign_out(&provider),
                None => Ok(()),
            }
            .map_err(|error| error.to_string())
        });
        cx.spawn(async move |view, cx| {
            let outcome = task.await;
            let (listing, reka_connected) = cx
                .background_executor()
                .spawn(async {
                    (
                        desktop::providers().map_err(|error| error.to_string()),
                        desktop::reka_account().is_some(),
                    )
                })
                .await;
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                this.list = Some(listing);
                this.reka_connected = reka_connected;
                this.error = outcome.as_ref().err().cloned();
                if changed && outcome.is_ok() {
                    cx.emit(Event::CredentialsChanged);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn open_chatgpt(&mut self, cx: &mut Context<Self>) {
        if self.browser.is_some() || self.busy {
            return;
        }

        self.error = None;
        let (cancel, cancelled) = oneshot::channel();
        let (launch, url) = oneshot::channel();
        let (finish, result) = oneshot::channel();
        let started = std::thread::Builder::new().name("hibi-chatgpt-auth".into()).spawn(move || {
            let outcome = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| runtime.block_on(async {
                    tokio::select! {
                        biased;
                        _ = cancelled => Ok(false),
                        result = async {
                            let login = ChatGptSignIn::start().map_err(|error| error.to_string())?;
                            launch.send(login.url().to_owned()).map_err(|_| "Settings closed.".to_string())?;
                            login.finish().await.map_err(|error| error.to_string())?;
                            Ok(true)
                        } => result,
                    }
                }));
            let _ = finish.send(outcome);
        });
        if let Err(error) = started {
            self.error = Some(format!("Couldn't start ChatGPT sign-in. {error}"));
            cx.notify();
            return;
        }
        self.browser = Some(cancel);
        self.busy = true;
        cx.spawn(async move |view, cx| {
            if let Ok(url) = url.await {
                let _ = view.update(cx, |this, cx| {
                    if this.browser.is_some() {
                        cx.open_url(&url);
                    }
                });
            }
            let outcome = result
                .await
                .unwrap_or_else(|_| Err("ChatGPT sign-in stopped. Try again.".into()));
            let (listing, reka_connected) = cx
                .background_executor()
                .spawn(async {
                    (
                        desktop::providers().map_err(|error| error.to_string()),
                        desktop::reka_account().is_some(),
                    )
                })
                .await;
            let _ = view.update(cx, |this, cx| {
                this.browser = None;
                this.busy = false;
                this.list = Some(listing);
                this.reka_connected = reka_connected;
                match outcome {
                    Ok(true) => cx.emit(Event::CredentialsChanged),
                    Ok(false) => {}
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn row(&self, provider: &ProviderInfo, cx: &mut Context<Self>) -> gpui::Div {
        let label = match provider.id.as_str() {
            "anthropic" => "Anthropic",
            "openai" => "OpenAI",
            "openai-chatgpt" => "ChatGPT plan",
            "openrouter" => "OpenRouter",
            "opencode-go" => "OpenCode Go",
            id => id,
        };
        let id = provider.id.clone();
        let mut actions = div().flex().items_center().gap_2().flex_wrap();
        if provider.signed_in && !provider.local {
            let disconnect = id.clone();
            actions = actions.child(
                Button::new(gpui::SharedString::from(format!(
                    "disconnect-provider-{id}"
                )))
                .small()
                .ghost()
                .label("Sign out")
                .disabled(self.busy)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run_change(Some(Change::Disconnect(disconnect.clone())), cx);
                })),
            );
        }
        if provider.api_key {
            let edit = id.clone();
            actions = actions.child(
                provider_button(gpui::SharedString::from(format!("provider-key-{id}")))
                    .label(if provider.signed_in {
                        "Replace key"
                    } else {
                        "Add key"
                    })
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.edit_key(edit.clone(), window, cx)
                    })),
            );
        } else if provider.browser && !provider.signed_in {
            actions = actions.child(if self.browser.is_some() {
                provider_button("cancel-chatgpt")
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(cancel) = this.browser.take() {
                            let _ = cancel.send(());
                            cx.notify();
                        }
                    }))
            } else {
                provider_button("connect-chatgpt")
                    .label("Continue with ChatGPT ↗")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.open_chatgpt(cx)))
            });
        }

        div()
            .flex()
            .flex_col()
            .gap_3()
            .px_4()
            .py_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .flex_wrap()
                    .child(connection(
                        label,
                        if provider.local {
                            "Local AI"
                        } else if provider.browser && self.browser.is_some() {
                            "Waiting for browser…"
                        } else if provider.signed_in {
                            "Connected"
                        } else {
                            "Not connected"
                        },
                        provider.signed_in,
                    ))
                    .child(actions),
            )
            .children((self.editing.as_deref() == Some(id.as_str())).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Input::new(&self.key).disabled(self.busy))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_2()
                            .flex_wrap()
                            .children(provider.key_page.map(|url| {
                                Button::new("create-provider-key")
                                    .small()
                                    .ghost()
                                    .label("Create API key ↗")
                                    .on_click(move |_, _, cx| {
                                        cx.open_url(&format!("https://{url}"))
                                    })
                            }))
                            .child(
                                Button::new("cancel-provider-key")
                                    .small()
                                    .ghost()
                                    .label("Cancel")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.clear_key(window, cx)
                                    })),
                            )
                            .child(
                                provider_button("save-provider-key")
                                    .label("Save key")
                                    .disabled(self.busy)
                                    .on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.save_key(window, cx)
                                        }),
                                    ),
                            ),
                    )
            }))
    }
}

enum Change {
    SaveKey { provider: String, key: String },
    Disconnect(String),
}

fn provider_button(id: impl Into<gpui::ElementId>) -> Button {
    Button::new(id)
        .small()
        .outline()
        .h(px(30.))
        .px_3()
        .bg(rgb(0x2c2c2c))
        .border_color(rgb(0x454545))
        .text_color(rgb(0xf2f2f2))
}

fn connection(label: &str, status: &str, connected: bool) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(label.to_owned()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(rgb(0xb0b0b0))
                .child(div().size(px(5.)).rounded_full().bg(rgb(if connected {
                    0xd9d9d9
                } else {
                    0x686868
                })))
                .child(status.to_owned()),
        )
}

fn section(label: &'static str, rows: Vec<gpui::Div>) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .px_1()
                .text_sm()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(0xbcbcbc))
                .child(label),
        )
        .child(
            div()
                .rounded_xl()
                .border_1()
                .border_color(rgb(0x353535))
                .bg(rgb(0x202020))
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    row.when(index > 0, |row| {
                        row.border_t_1().border_color(rgb(0x303030))
                    })
                })),
        )
}

impl Render for Providers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reka_connected = self.reka_connected;
        let reka = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .flex_wrap()
            .px_4()
            .py_3()
            .child(connection(
                "Reka Bytes · Rooxcode",
                if reka_connected {
                    "Connected"
                } else {
                    "Not connected"
                },
                reka_connected,
            ))
            .child(
                provider_button("reka-provider")
                    .label(if reka_connected {
                        "Sign out"
                    } else {
                        "Sign in ↗"
                    })
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if reka_connected {
                            this.run_change(Some(Change::Disconnect("rooxcode".into())), cx);
                        } else {
                            cx.emit(Event::OpenRekaSignIn);
                        }
                    })),
            );

        let mut browser = vec![reka];
        let mut api_keys = Vec::new();
        let mut local = Vec::new();
        let notice = match self.list.as_ref() {
            Some(Ok(providers)) => {
                for provider in providers
                    .iter()
                    .filter(|provider| provider.id != "rooxcode")
                {
                    if provider.local {
                        local.push(self.row(provider, cx));
                    } else if provider.browser {
                        browser.push(self.row(provider, cx));
                    } else if provider.api_key {
                        api_keys.push(self.row(provider, cx));
                    }
                }
                None
            }
            Some(Err(error)) => Some(format!("Couldn't load providers. {error}")),
            None => Some("Loading providers…".into()),
        };

        div()
            .flex()
            .flex_col()
            .gap_5()
            .children(self.error.as_ref().map(|error| {
                div()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(0x4d4d4d))
                    .bg(rgb(0x262626))
                    .text_sm()
                    .child(error.clone())
            }))
            .child(section("Browser sign-in", browser))
            .children((!api_keys.is_empty()).then(|| section("API keys", api_keys)))
            .children((!local.is_empty()).then(|| section("Local AI", local)))
            .children(notice.map(|notice| {
                div()
                    .px_1()
                    .text_sm()
                    .text_color(rgb(0xbcbcbc))
                    .child(notice)
            }))
    }
}
