use super::{chat_run, HibiWindow, Workspace};
use gpui::{div, prelude::*, px, rgb, Context, Entity, IntoElement, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    input::{InputEvent, Textarea, TextareaState},
    Disableable as _, Sizable as _,
};
use hibiscus::desktop::{ChatPreview, ChatPreviewMessage, ChatQuestion};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Option(usize),
    Other,
}

struct Question {
    prompt: ChatQuestion,
    choices: Vec<Choice>,
    skipped: bool,
    other: Option<Entity<TextareaState>>,
    _changes: Option<gpui::Subscription>,
}

impl Question {
    fn answer(&self, cx: &gpui::App) -> Option<String> {
        if self.skipped {
            return Some("Skipped by the user.".into());
        }
        let mut parts = self
            .prompt
            .options
            .iter()
            .enumerate()
            .filter(|(index, _)| self.choices.contains(&Choice::Option(*index)))
            .map(|(_, option)| option.clone())
            .collect::<Vec<_>>();
        if self.choices.contains(&Choice::Other) {
            let text = self.other.as_ref()?.read(cx).value();
            let text = text.trim();
            if text.is_empty() {
                return None;
            }
            parts.push(text.into());
        }
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    fn select(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<HibiWindow>) {
        self.skipped = false;
        if !self.prompt.multi_select {
            self.choices.clear();
        }
        if let Some(index) = self.choices.iter().position(|current| *current == choice) {
            self.choices.remove(index);
        } else {
            self.choices.push(choice);
            if choice == Choice::Other {
                let input = self.other.get_or_insert_with(|| {
                    let input = cx.new(|cx| {
                        TextareaState::new(window, cx)
                            .auto_grow(1, 4)
                            .placeholder("Type your own answer…")
                    });
                    self._changes = Some(cx.subscribe(&input, |_, _, event, cx| {
                        if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    }));
                    input
                });
                let input = input.clone();
                window.on_next_frame(move |window, cx| {
                    input.update(cx, |input, cx| input.focus(window, cx));
                });
            }
        }
        cx.notify();
    }
}

pub(super) struct QuestionForm {
    questions: Vec<Question>,
    page: usize,
}

impl QuestionForm {
    pub(super) fn from_preview(preview: &ChatPreview) -> Option<Self> {
        let mut questions = preview
            .messages
            .iter()
            .rev()
            .take_while(|message| !matches!(message, ChatPreviewMessage::User(_)))
            .filter_map(|message| match message {
                ChatPreviewMessage::Tool(tool) => Some(tool.questions.iter().rev()),
                _ => None,
            })
            .flatten()
            .take(4)
            .map(|question| Question {
                prompt: question.clone(),
                choices: Vec::new(),
                skipped: false,
                other: None,
                _changes: None,
            })
            .collect::<Vec<_>>();
        questions.reverse();
        (!questions.is_empty()).then_some(Self { questions, page: 0 })
    }

    fn answers(&self, cx: &gpui::App) -> Option<String> {
        let answers = self
            .questions
            .iter()
            .map(|question| {
                Some(format!(
                    "{}\n{}",
                    question.prompt.question,
                    question.answer(cx)?
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(format!(
            "Answers to your questions\n\n{}",
            answers.join("\n\n")
        ))
    }

    fn navigate(&mut self, offset: isize) {
        self.page = self
            .page
            .saturating_add_signed(offset)
            .min(self.questions.len() - 1);
    }
}

impl Workspace {
    pub(super) fn pending_questions(
        &self,
        cx: &mut Context<HibiWindow>,
    ) -> Option<impl IntoElement> {
        if self.runs.shown.is_some() {
            return None;
        }
        let form = self.selected.as_ref()?.questions.as_ref()?;
        let page = form.page;
        let total = form.questions.len();
        let last = page + 1 == total;
        let question = &form.questions[page];
        let other = question
            .other
            .as_ref()
            .filter(|_| question.choices.contains(&Choice::Other));

        Some(
            div().id("pending-questions").w_full().max_w(px(500.)).mt_4().mb_2()
                .flex().flex_col().gap_2()
                .child(div().text_xs().font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(0xd4bc91)).child("Hibi is waiting for your answer"))
                .child(
                    div().id(("question-panel", page)).w_full().rounded_xl().overflow_hidden()
                        .border_1().border_color(rgb(0x414141)).bg(rgb(0x212121))
                        .flex().flex_col()
                        .child(
                            div().w_full().flex().items_center().gap_2().bg(rgb(0x2b2b2b)).px_3().py_2()
                                .child(div().flex_1().min_w_0().text_sm().font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(question.prompt.question.clone()))
                                .children((total > 1).then(|| {
                                    div().flex_none().flex().items_center().gap_1()
                                        .child(question_nav(-1, page == 0, cx))
                                        .child(div().text_xs().text_color(rgb(0xbdbdbd)).child(format!("{} / {total}", page + 1)))
                                        .child(question_nav(1, last, cx))
                                })),
                        )
                        .children(question.prompt.options.iter().cloned().map(Some)
                            .chain(std::iter::once(None)).enumerate()
                            .map(|(index, label)| {
                                let choice = if label.is_some() { Choice::Option(index) } else { Choice::Other };
                                let checked = question.choices.contains(&choice) && !question.skipped;
                                let multi = question.prompt.multi_select;
                                let description = question.prompt.option_descriptions.get(index)
                                    .filter(|description| !description.trim().is_empty());
                                div().w_full().border_t_1().border_color(rgb(0x343434))
                                    .child(
                                        div().id(("question-choice", index))
                                            .flex().items_start().w_full().gap_3().px_3().py_2()
                                            .cursor_pointer().focusable().tab_index(0)
                                            .hover(|row| row.bg(rgb(0x2c2c2c)))
                                            .focus(|row| row.bg(rgb(0x343434)))
                                            .when(checked, |row| row.bg(rgb(0x2c342e)))
                                            .child(
                                                div().flex_none().flex().items_center().justify_center()
                                                    .mt(px(2.)).size(px(16.)).border_1()
                                                    .border_color(rgb(if checked { 0xb0d5b5 } else { 0x777777 }))
                                                    .when(multi, |indicator| indicator.rounded_sm())
                                                    .when(!multi, |indicator| indicator.rounded_full())
                                                    .children(checked.then(|| {
                                                        if multi {
                                                            div().text_xs().text_color(rgb(0xb0d5b5)).child("✓")
                                                        } else {
                                                            div().size(px(6.)).rounded_full().bg(rgb(0xb0d5b5))
                                                        }
                                                    })),
                                            )
                                            .child(div().flex_1().min_w_0().flex().flex_col().gap_1()
                                                .child(div().text_sm().child(label.unwrap_or_else(|| "Other".into())))
                                                .children(description.map(|description| {
                                                    div().text_xs().text_color(rgb(0xbdbdbd)).child(description.clone())
                                                })))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.workspace.select_answer(choice, window, cx);
                                            }))
                                            .on_key_down(cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                                                if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                                    this.workspace.select_answer(choice, window, cx);
                                                }
                                            })),
                                    )
                                    .children((choice == Choice::Other && checked).then_some(other).flatten().map(|input| {
                                        div().pl(px(40.)).pr_3().pb_2().child(Textarea::new(input).w_full())
                                    }))
                            }))
                        .child(
                            div().w_full().flex().items_center().gap_2().px_3().py_2()
                                .border_t_1().border_color(rgb(0x343434))
                                .child(div().flex_1().text_xs().text_color(rgb(0xbdbdbd))
                                    .child(if question.skipped { "Skipped" } else if question.prompt.multi_select { "Select all that apply" } else { "Choose one" }))
                                .child(Button::new("skip-question").small().ghost().label("Skip")
                                    .on_click(cx.listener(|this, _, window, cx| this.workspace.advance_question(true, window, cx))))
                                .child(Button::new("advance-question").small().primary()
                                    .label(if last { "Submit answers" } else { "Next" })
                                    .disabled(question.answer(cx).is_none())
                                    .on_click(cx.listener(|this, _, window, cx| this.workspace.advance_question(false, window, cx)))),
                        ),
                ),
        )
    }

    fn question_form_mut(&mut self) -> Option<&mut QuestionForm> {
        if self.runs.shown.is_some() {
            return None;
        }
        self.selected.as_mut()?.questions.as_mut()
    }

    fn select_answer(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<HibiWindow>) {
        if let Some(form) = self.question_form_mut() {
            form.questions[form.page].select(choice, window, cx);
            if choice == Choice::Other {
                self.scroll.scroll_to_bottom();
            }
        }
    }

    fn advance_question(&mut self, skip: bool, window: &mut Window, cx: &mut Context<HibiWindow>) {
        let Some(form) = self.question_form_mut() else {
            return;
        };
        let current = &mut form.questions[form.page];
        if skip {
            current.skipped = true;
        } else if current.answer(cx).is_none() {
            return;
        }
        if form.page + 1 < form.questions.len() {
            form.navigate(1);
            self.scroll.scroll_to_bottom();
            cx.notify();
            return;
        }
        let Some(text) = form.answers(cx) else {
            form.page = form
                .questions
                .iter()
                .position(|question| question.answer(cx).is_none())
                .unwrap_or(0);
            self.scroll.scroll_to_bottom();
            cx.notify();
            return;
        };
        let thinking = self.composer.read(cx).current_thinking().map(str::to_owned);
        let model = self.model.clone();
        self.send(
            chat_run::RunPrompt {
                text,
                attachments: Vec::new(),
                model,
                thinking,
            },
            false,
            window,
            cx,
        );
    }
}

fn question_nav(offset: isize, disabled: bool, cx: &mut Context<HibiWindow>) -> Button {
    let (id, label, hint) = if offset < 0 {
        ("question-back", "‹", "Previous question")
    } else {
        ("question-forward", "›", "Next question")
    };
    Button::new(id)
        .small()
        .ghost()
        .label(label)
        .tooltip(hint)
        .disabled(disabled)
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(form) = this.workspace.question_form_mut() {
                form.navigate(offset);
                this.workspace.scroll.scroll_to_bottom();
                cx.notify();
            }
        }))
}
