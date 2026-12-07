use super::{
    attachments::Attachment,
    chat_run::{Model, ModelCatalog},
};
use gpui::{
    div, prelude::*, px, rgb, Context, Entity, EventEmitter, IntoElement, Subscription, Task,
    Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{Enter, Input, InputEvent, InputState},
    popover::Popover,
    tooltip::Tooltip,
    Disableable as _, Selectable as _, Sizable as _,
};

gpui::actions!(hibi_composer, [SendMessage]);

pub(super) fn bind_keys(cx: &mut gpui::App) {
    cx.bind_keys([
        gpui::KeyBinding::new("enter", SendMessage, Some("HibiComposer > Input")),
        gpui::KeyBinding::new(
            "shift-enter",
            Enter { secondary: false },
            Some("HibiComposer > Input"),
        ),
    ]);
}

pub(super) enum Action {
    Send {
        text: String,
        attachments: Vec<Attachment>,
    },
    Stop,
    LoadModels,
    SelectModel(Model),
}

pub(super) struct Composer {
    draft: Entity<InputState>,
    attachments: Vec<Attachment>,
    file_picker: Option<Task<()>>,
    running: bool,
    notice: Option<String>,
    model: Option<Model>,
    model_open: bool,
    catalog: Option<Result<ModelCatalog, String>>,
    _changes: Subscription,
}

impl EventEmitter<Action> for Composer {}

impl Composer {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let draft = cx.new(|cx| {
            InputState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("Message Hibi…")
        });
        let changes = cx.subscribe(&draft, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            draft,
            attachments: Vec::new(),
            file_picker: None,
            running: false,
            notice: None,
            model: None,
            model_open: false,
            catalog: None,
            _changes: changes,
        }
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        if self.running {
            cx.emit(Action::Stop);
        } else {
            let text = self.draft.read(cx).value();
            if self.file_picker.is_none()
                && (!text.trim().is_empty() || !self.attachments.is_empty())
            {
                cx.emit(Action::Send {
                    text: text.to_string(),
                    attachments: self.attachments.clone(),
                });
            }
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
                        for file in files {
                            match Attachment::from_path(file) {
                                Ok(item)
                                    if this.attachments.iter().any(|old| old.path == item.path) => {
                                }
                                Ok(item) if item.can_add(&this.attachments) => {
                                    this.attachments.push(item)
                                }
                                Ok(_) => {
                                    this.notice =
                                        Some("Attach up to four PDFs and four images.".into())
                                }
                                Err(error) => this.notice = Some(error),
                            }
                        }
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

    pub(super) fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.update(cx, |draft, cx| draft.focus(window, cx));
    }

    pub(super) fn started(&mut self, cx: &mut Context<Self>) {
        self.running = true;
        self.model_open = false;
        self.notice = None;
        cx.notify();
    }

    pub(super) fn finished(
        &mut self,
        notice: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.running = false;
        if notice.is_none() {
            self.file_picker.take();
            self.attachments.clear();
            self.draft
                .update(cx, |draft, cx| draft.set_value("", window, cx));
        }
        self.notice = notice;
        cx.notify();
    }
    pub(super) fn reset_model(&mut self, cx: &mut Context<Self>) {
        self.model_open = false;
        self.show_model(None, cx);
    }

    pub(super) fn show_model(&mut self, model: Option<(String, String)>, cx: &mut Context<Self>) {
        self.model = model.map(|(provider, id)| Model { provider, id });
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
        cx.notify();
    }

    fn choose_model(&mut self, model: Model, cx: &mut Context<Self>) {
        self.model = Some(model.clone());
        self.model_open = false;
        cx.emit(Action::SelectModel(model));
        cx.notify();
    }

    fn model_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let label = self
            .model
            .as_ref()
            .map_or("Choose model", |model| model.id.as_str());
        let trigger = Button::new("model-picker-trigger")
            .small()
            .ghost()
            .tooltip("Choose model")
            .disabled(self.running)
            .child(div().max_w(px(168.)).truncate().child(label.to_owned()));
        let view = cx.entity();
        let menu_view = view.clone();
        Popover::new("model-picker")
            .anchor(gpui::Corner::BottomRight)
            .open(self.model_open && !self.running)
            .on_open_change(move |open, _, cx| {
                view.update(cx, |this, cx| {
                    if this.running {
                        return;
                    }
                    this.model_open = *open;
                    if *open {
                        this.catalog = None;
                        cx.emit(Action::LoadModels);
                    }
                    cx.notify();
                });
            })
            .trigger(trigger)
            .content(move |_, _, cx| {
                let composer = menu_view.read(cx);
                let notice = match &composer.catalog {
                    None => Some("Loading models…"),
                    Some(Err(error)) => Some(error.as_str()),
                    Some(Ok(catalog)) if catalog.models.is_empty() => Some(
                        catalog
                            .notice
                            .as_deref()
                            .unwrap_or("No models available. Sign in or configure a provider."),
                    ),
                    Some(Ok(catalog)) => catalog.notice.as_deref(),
                };
                div()
                    .w(px(300.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .px_2()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Models"),
                    )
                    .children(notice.map(|notice| {
                        div()
                            .px_2()
                            .text_xs()
                            .text_color(rgb(0xbcbcbc))
                            .child(notice.to_owned())
                    }))
                    .children(
                        composer
                            .catalog
                            .as_ref()
                            .and_then(|catalog| catalog.as_ref().ok())
                            .map(|catalog| {
                                div()
                                    .id("model-options")
                                    .max_h(px(264.))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(catalog.models.iter().enumerate().map(
                                        |(index, model)| {
                                            let view = menu_view.clone();
                                            let choice = model.clone();
                                            Button::new(("choose-model", index))
                                                .ghost()
                                                .w_full()
                                                .selected(composer.model.as_ref() == Some(model))
                                                .justify_start()
                                                .tooltip(format!(
                                                    "{} / {}",
                                                    model.provider, model.id
                                                ))
                                                .child(
                                                    div()
                                                        .w(px(266.))
                                                        .min_w_0()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .child(model.id.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_none()
                                                                .max_w(px(80.))
                                                                .truncate()
                                                                .text_xs()
                                                                .text_color(rgb(0xaaaaaa))
                                                                .child(model.provider.clone()),
                                                        ),
                                                )
                                                .on_click(move |_, _, cx| {
                                                    view.update(cx, |this, cx| {
                                                        this.choose_model(choice.clone(), cx);
                                                    })
                                                })
                                        },
                                    ))
                            }),
                    )
            })
    }
}

impl Render for Composer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.running
            || (self.file_picker.is_none()
                && (!self.draft.read(cx).value().trim().is_empty()
                    || !self.attachments.is_empty()));
        let can_attach = !self.running && self.file_picker.is_none();
        div()
            .key_context("HibiComposer")
            .on_action(cx.listener(|this, _: &SendMessage, _, cx| {
                if !this.running {
                    this.submit(cx);
                }
            }))
            .flex_none().px_6().pb_5().child(
            div()
                .w_full()
                .max_w(px(720.))
                .mx_auto()
                .flex()
                .flex_col()
                .gap_2()
                .children(self.notice.as_ref().map(|notice| {
                    div()
                        .text_sm()
                        .text_color(rgb(0xe4e4e4))
                        .child(notice.clone())
                }))
                .child(
                    div()
                        .rounded_xl()
                        .border_1()
                        .border_color(rgb(0x515151))
                        .bg(rgb(0x292929))
                        .px_3()
                        .pt_2()
                        .pb_2()
                        .children((!self.attachments.is_empty()).then(|| {
                            div().flex().flex_wrap().gap_2().px_1().pb_1()
                                .children(self.attachments.iter().enumerate().map(|(index, item)| {
                                    div().flex().items_center().gap_2().max_w(px(220.)).rounded_md()
                                        .bg(rgb(0x3b3b3b)).px_2().py_1().text_xs()
                                        .child(div().min_w_0().truncate().child(item.name.clone()))
                                        .when(!self.running, |chip| chip.child(
                                            div().id(("remove-attachment", index)).flex_none()
                                                .cursor_pointer().focusable().tab_index(0)
                                                .hover(|style| style.text_color(rgb(0xffffff)))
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
                                                .tooltip(|_, cx| cx.new(|_| Tooltip::new("Remove attachment")).into())
                                                .child("×")
                                        ))
                                }))
                        }))
                        .child(
                            Input::new(&self.draft)
                                .w_full()
                                .appearance(false)
                                .disabled(self.running),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .pl_1()
                                .pt_1()
                                .child(
                                    div().flex().items_center().gap_2()
                                        .child(
                                            div().id("add-attachment").flex().items_center().justify_center()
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
                                        .children(self.running.then(|| div().text_xs().text_color(rgb(0xaaaaaa)).child("Working…"))),
                                )
                                .child(
                                    div().flex().items_center().gap_2()
                                    .child(self.model_picker(cx))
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
                                            let label = if self.running { "Stop response" } else { "Send · Enter" };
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
                                                    cx.listener(|this, _, _, cx| this.submit(cx)),
                                                )
                                                .on_key_down(cx.listener(
                                                    |this, event: &gpui::KeyDownEvent, _, cx| {
                                                        if !event.is_held
                                                            && matches!(
                                                                event.keystroke.key.as_str(),
                                                                "enter" | "space"
                                                            )
                                                        {
                                                            this.submit(cx);
                                                        }
                                                    },
                                                ))
                                        })
                                        .child(if self.running { "■" } else { "↑" }),
                                    ),
                                ),
                        ),
                ),
        )
    }
}
