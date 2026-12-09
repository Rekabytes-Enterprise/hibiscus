use super::{Action, Composer};
use gpui::{div, prelude::*, px, rgb, Anchor, AnyElement, App, Context, Entity, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    popover::Popover,
    tooltip::Tooltip,
    Disableable as _, Selectable, Sizable as _,
};

#[derive(Clone, Copy)]
pub(super) enum PickerPage {
    Models,
    Effort,
}

impl Composer {
    /// Opens on the effort slider when the model has levels. Allowed during a
    /// run: the choice applies to the next turn, and stopping is its own button.
    pub(crate) fn open_picker(&mut self, cx: &mut Context<Self>) {
        self.picker_page = if self.thinking_levels().len() > 1 {
            self.snap_thumb();
            Some(PickerPage::Effort)
        } else {
            self.open_model_list(cx);
            return;
        };
        cx.notify();
    }

    fn open_model_list(&mut self, cx: &mut Context<Self>) {
        self.picker_page = Some(PickerPage::Models);
        self.picker_index = 0;
        cx.emit(Action::LoadModels);
        cx.notify();
    }

    fn select_effort(&mut self, level: &str, cx: &mut Context<Self>) {
        if let Some(index) = self
            .thinking_levels()
            .iter()
            .position(|choice| choice == level)
        {
            self.thinking = Some(level.to_owned());
            self.glide_thumb_to(index, cx);
            cx.emit(Action::DetailsChanged);
            cx.notify();
        }
    }

    fn selected_level_index(&self) -> usize {
        let levels = self.thinking_levels();
        self.current_thinking()
            .and_then(|level| levels.iter().position(|choice| choice == level))
            .unwrap_or(0)
    }

    fn snap_thumb(&mut self) {
        self.effort_thumb_anim = None;
        self.effort_thumb = self.selected_level_index() as f32;
    }

    /// Slide the thumb to a segment over a short eased animation.
    fn glide_thumb_to(&mut self, target: usize, cx: &mut Context<Self>) {
        let start = self.effort_thumb;
        let end = target as f32;
        if (start - end).abs() < 0.02 {
            self.effort_thumb = end;
            return;
        }
        self.effort_thumb_anim = Some(cx.spawn(async move |view, cx| {
            let ease = gpui_component::animation::cubic_bezier(0.33, 0., 0.2, 1.);
            let frames = 9u32;
            for frame in 1..=frames {
                let value = start + (end - start) * ease(frame as f32 / frames as f32);
                let _ = view.update(cx, |this, cx| {
                    this.effort_thumb = value;
                    cx.notify();
                });
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
            }
            let _ = view.update(cx, |this, cx| {
                this.effort_thumb = end;
                this.effort_thumb_anim = None;
                cx.notify();
            });
        }));
    }

    pub(super) fn model_effort_picker(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let model_name = self
            .model
            .as_ref()
            .map_or("Choose model", |model| model.id.as_str());
        let effort = (self.thinking_levels().len() > 1)
            .then(|| self.current_thinking().map(effort_label))
            .flatten();
        let view = cx.entity();
        let menu_view = view.clone();
        let menu_height = (window.viewport_size().height - px(150.)).clamp(px(110.), px(290.));

        Popover::new("model-and-effort")
            .anchor(Anchor::BottomRight)
            .bg(rgb(0x262626))
            .open(self.picker_page.is_some())
            .trigger(PickerTrigger {
                composer: view.clone(),
                name: model_name.to_owned(),
                effort,
                disabled: false,
                selected: false,
            })
            .on_open_change(move |open, _, cx| {
                view.update(cx, |this, cx| {
                    if *open {
                        this.open_picker(cx);
                    } else {
                        this.picker_page = None;
                        cx.notify();
                    }
                });
            })
            .content(move |_, window, cx| {
                let (page, search) = {
                    let composer = menu_view.read(cx);
                    (composer.picker_page, composer.picker_search.clone())
                };
                if matches!(page, Some(PickerPage::Models)) {
                    search.update(cx, |search, cx| search.focus(window, cx));
                }
                let composer = menu_view.read(cx);
                match composer.picker_page {
                    Some(PickerPage::Effort) if composer.thinking_levels().len() > 1 => {
                        composer.effort_panel(&menu_view)
                    }
                    _ => composer.model_panel(&menu_view, menu_height, cx),
                }
            })
    }

    fn effort_panel(&self, view: &gpui::Entity<Self>) -> AnyElement {
        let levels = self.thinking_levels();
        let current = self.current_thinking();
        let default = levels[0].clone();
        let can_reset = current != Some(default.as_str());
        let model = self
            .model
            .as_ref()
            .map_or("Choose model", |model| model.id.as_str());
        let reset_view = view.clone();
        let models_view = view.clone();

        // The track is a row of equal segment cells; the pill is painted
        // inside the cells it covers (a half cell with a rounded cap at the
        // edge), so its end always lands exactly on a segment centre.
        let thumb = self.effort_thumb.clamp(0., levels.len() as f32 - 1.);
        let settled = (thumb - thumb.round()).abs() < 0.01;

        div()
            .w(px(272.))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .flex_none()
                            .w(px(24.))
                            .flex()
                            .justify_start()
                            .pt_1()
                            .child(
                                gpui::svg()
                                    .path("icons/bolt.svg")
                                    .size(px(15.))
                                    .text_color(rgb(0xededed)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_center()
                                    .child(effort_label(current.unwrap_or(default.as_str()))),
                            )
                            .child(
                                div()
                                    .id("show-model-options")
                                    .max_w_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .cursor_pointer()
                                    .hover(|style| style.bg(rgb(0x333333)))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_sm()
                                            .text_color(rgb(0xb3b3b3))
                                            .child(model.to_owned()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .text_sm()
                                            .text_color(rgb(0xb3b3b3))
                                            .child("›"),
                                    )
                                    .on_click(move |_, _, cx| {
                                        models_view.update(cx, |this, cx| {
                                            this.open_model_list(cx);
                                        });
                                    }),
                            ),
                    )
                    .child(
                        div().flex_none().w(px(24.)).flex().justify_end().child(
                            Button::new("reset-effort")
                                .small()
                                .ghost()
                                .child(
                                    gpui::svg()
                                        .path("icons/reset.svg")
                                        .size(px(15.))
                                        .text_color(rgb(0xb3b3b3)),
                                )
                                .tooltip(format!("Reset to {}", effort_label(&default)))
                                .disabled(!can_reset)
                                .on_click(move |_, _, cx| {
                                    reset_view.update(cx, |this, cx| {
                                        this.select_effort(&default, cx);
                                    });
                                }),
                        ),
                    ),
            )
            .child(
                // Explicit sizes, centred: padding/percentage insets proved
                // unreliable here, so the track and its cell row are fixed
                // boxes — 16 px side margins in the panel, 8 px inset in the
                // track.
                div()
                    .w(px(240.))
                    .mx_auto()
                    .h(px(40.))
                    .rounded_full()
                    .bg(rgb(0x4e4e4e))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().h(px(24.)).w(px(224.)).flex().children(
                        levels.iter().enumerate().map(|(index, level)| {
                            let view = view.clone();
                            let tip_level = level.clone();
                            let level = level.clone();
                            let cover = (thumb + 0.5 - index as f32).clamp(0., 1.);
                            let cell = div()
                                .id(("effort-segment", index))
                                .flex_1()
                                .h(px(24.))
                                .cursor_pointer()
                                .tooltip(move |_, cx| {
                                    cx.new(|_| Tooltip::new(effort_label(&tip_level))).into()
                                })
                                .on_click(move |_, _, cx| {
                                    view.update(cx, |this, cx| {
                                        this.select_effort(&level, cx);
                                    });
                                });
                            if cover >= 1. {
                                // Fully inside the pill.
                                cell.bg(rgb(0xf2f2f2))
                                    .when(index == 0, |cell| cell.rounded_l(px(12.)))
                                    .into_any_element()
                            } else if cover <= 0. {
                                // Ahead of the pill: a dot at the centre.
                                cell.flex()
                                    .items_center()
                                    .justify_center()
                                    .child(div().size(px(6.)).rounded_full().bg(rgb(0x6f6f6f)))
                                    .into_any_element()
                            } else {
                                // The pill edge falls inside this cell.
                                // At rest this is an exact half; mid
                                // glide the edge cell takes the
                                // coverage fraction and the empty part
                                // absorbs any rounding. A bigger round
                                // knob rides the pill edge as the
                                // slider handle.
                                cell.relative()
                                    .flex()
                                    .child(
                                        div()
                                            .when(settled, |half| half.flex_1())
                                            .when(!settled, |half| {
                                                half.flex_none().w(gpui::relative(cover))
                                            })
                                            .h(px(24.))
                                            .bg(rgb(0xf2f2f2))
                                            .rounded_r(px(12.))
                                            .when(index == 0, |half| half.rounded_l(px(12.))),
                                    )
                                    .child(div().flex_1().h(px(24.)))
                                    .child(
                                        div().absolute().size_full().child(
                                            div()
                                                .absolute()
                                                .left(gpui::relative(cover))
                                                .top(px(-4.))
                                                .ml(px(-16.))
                                                .size(px(32.))
                                                .rounded_full()
                                                .bg(rgb(0xf2f2f2))
                                                .shadow(vec![gpui::BoxShadow {
                                                    inset: false,
                                                    color: gpui::black().opacity(0.35),
                                                    offset: gpui::point(px(0.), px(1.)),
                                                    blur_radius: px(4.),
                                                    spread_radius: px(0.),
                                                }]),
                                        ),
                                    )
                                    .into_any_element()
                            }
                        }),
                    )),
            )
            .into_any_element()
    }

    fn model_panel(
        &self,
        view: &gpui::Entity<Self>,
        menu_height: gpui::Pixels,
        cx: &App,
    ) -> AnyElement {
        let (catalog, notice) = match &self.catalog {
            None => (None, Some("Loading models…")),
            Some(Err(error)) => (None, Some(error.as_str())),
            Some(Ok(catalog)) => (
                Some(catalog),
                catalog.notice.as_deref().or_else(|| {
                    catalog
                        .models
                        .is_empty()
                        .then_some("No models available. Sign in or configure a provider.")
                }),
            ),
        };
        let effort_view = view.clone();
        let entries = self.picker_entries(cx);
        let providers = self.picker_providers();
        let total: usize = providers.iter().map(|(_, count)| count).sum();
        let grouped = self.picker_provider.is_none();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut last_provider: Option<String> = None;
        for (index, entry) in entries.iter().enumerate() {
            let model = &entry.model;
            if grouped && last_provider.as_deref() != Some(model.provider.as_str()) {
                last_provider = Some(model.provider.clone());
                let count = entries
                    .iter()
                    .filter(|other| other.model.provider == model.provider)
                    .count();
                rows.push(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .pt_1()
                        .text_xs()
                        .text_color(rgb(0x8f8f8f))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(crate::providers::provider_label(&model.provider)),
                        )
                        .child(div().flex_none().child(count.to_string()))
                        .into_any_element(),
                );
            }
            let current = self.model.as_ref() == Some(model);
            let highlighted = index == self.picker_index;
            let choice = model.clone();
            let row_view = view.clone();
            let mut meta = div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(rgb(0x8f8f8f));
            if let Some(window) = entry.context_window {
                meta = meta.child(div().child(format!("{}k", window / 1000)));
            }
            if entry.reasoning {
                let effort = if current {
                    self.current_thinking().map(|level| format!(" {level}"))
                } else {
                    None
                };
                meta = meta.child(div().child(format!("✦{}", effort.unwrap_or_default())));
            }
            if entry.images {
                meta = meta.child(div().child("◫"));
            }
            if current {
                meta = meta.child(div().text_color(rgb(0xe8e8e8)).child("✓"));
            }
            rows.push(
                div()
                    .id(("choose-model", index))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .when(highlighted, |row| row.bg(rgb(0x333333)))
                    .when(current && !highlighted, |row| row.bg(rgb(0x2c2c2c)))
                    .hover(|row| row.bg(rgb(0x333333)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(rgb(if current { 0xf0f0f0 } else { 0xd7d7d7 }))
                            .child(model.id.clone()),
                    )
                    .child(meta)
                    .on_click(move |_, _, cx| {
                        row_view.update(cx, |this, cx| {
                            this.choose_model(choice.clone(), cx);
                            let show_effort = this.thinking_levels().len() > 1;
                            this.picker_page = show_effort.then_some(PickerPage::Effort);
                            cx.notify();
                        });
                    })
                    .into_any_element(),
            );
        }
        if rows.is_empty() && catalog.is_some() {
            rows.push(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(rgb(0x8f8f8f))
                    .child("No models match.")
                    .into_any_element(),
            );
        }
        let chip_view = view.clone();
        let chips = div()
            .id("provider-chips")
            .flex()
            .gap_1()
            .w_full()
            .overflow_x_scroll()
            .child(
                div()
                    .id(("provider-chip", 0usize))
                    .flex_none()
                    .cursor_pointer()
                    .rounded_full()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .bg(rgb(if self.picker_provider.is_none() {
                        0x3a3a3a
                    } else {
                        0x2c2c2c
                    }))
                    .hover(|chip| chip.bg(rgb(0x333333)))
                    .child(format!("All {total}"))
                    .on_click(move |_, _, cx| {
                        chip_view.update(cx, |this, cx| {
                            this.picker_provider = None;
                            this.picker_index = 0;
                            cx.notify();
                        });
                    }),
            )
            .children(
                providers
                    .iter()
                    .enumerate()
                    .map(|(index, (provider, count))| {
                        let provider = provider.clone();
                        let selected = self.picker_provider.as_deref() == Some(provider.as_str());
                        let chip_view = view.clone();
                        div()
                            .id(("provider-chip", index + 1))
                            .flex_none()
                            .cursor_pointer()
                            .rounded_full()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .bg(rgb(if selected { 0x3a3a3a } else { 0x2c2c2c }))
                            .hover(|chip| chip.bg(rgb(0x333333)))
                            .child(format!(
                                "{} {count}",
                                crate::providers::provider_label(&provider)
                            ))
                            .on_click(move |_, _, cx| {
                                chip_view.update(cx, |this, cx| {
                                    this.picker_provider = Some(provider.clone());
                                    this.picker_index = 0;
                                    cx.notify();
                                });
                            })
                    }),
            );
        let next_view = view.clone();
        let prev_view = view.clone();
        let accept_view = view.clone();
        div()
            .key_context("HibiModelPicker picking")
            .on_action(move |_: &super::PickerNext, _, cx| {
                next_view.update(cx, |this, cx| this.move_picker(1, cx));
            })
            .on_action(move |_: &super::PickerPrevious, _, cx| {
                prev_view.update(cx, |this, cx| this.move_picker(-1, cx));
            })
            .on_action(move |_: &super::PickerAccept, _, cx| {
                accept_view.update(cx, |this, cx| this.accept_picker(cx));
            })
            .w(px(420.))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Models"),
                    )
                    .children((self.thinking_levels().len() > 1).then(|| {
                        Button::new("return-to-effort")
                            .small()
                            .ghost()
                            .label("‹ Effort")
                            .on_click(move |_, _, cx| {
                                effort_view.update(cx, |this, cx| {
                                    this.picker_page = Some(PickerPage::Effort);
                                    cx.notify();
                                });
                            })
                    })),
            )
            .children(notice.map(|notice| {
                div()
                    .text_xs()
                    .text_color(rgb(0xbcbcbc))
                    .child(notice.to_owned())
            }))
            .child(crate::search::field(&self.picker_search))
            .child(chips)
            .child(
                div()
                    .id("model-options")
                    .max_h(menu_height)
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(rows),
            )
            .into_any_element()
    }

    /// The models the picker shows: the chosen provider, narrowed by the search.
    pub(super) fn picker_entries(&self, cx: &App) -> Vec<&crate::chat_run::CatalogModel> {
        let Some(Ok(catalog)) = &self.catalog else {
            return Vec::new();
        };
        let query = self.picker_search.read(cx).value().trim().to_lowercase();
        catalog
            .models
            .iter()
            .filter(|entry| {
                self.picker_provider
                    .as_ref()
                    .is_none_or(|provider| provider == &entry.model.provider)
                    && (query.is_empty() || entry.model.id.to_lowercase().contains(&query))
            })
            .collect()
    }

    /// Providers present in the catalog, with how many models each contributes.
    pub(super) fn picker_providers(&self) -> Vec<(String, usize)> {
        let Some(Ok(catalog)) = &self.catalog else {
            return Vec::new();
        };
        let mut counts: Vec<(String, usize)> = Vec::new();
        for entry in &catalog.models {
            match counts
                .iter_mut()
                .find(|(provider, _)| provider == &entry.model.provider)
            {
                Some((_, count)) => *count += 1,
                None => counts.push((entry.model.provider.clone(), 1)),
            }
        }
        counts
    }

    fn move_picker(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.picker_entries(cx).len();
        if count > 0 {
            self.picker_index =
                (self.picker_index as isize + delta).rem_euclid(count as isize) as usize;
            cx.notify();
        }
    }

    fn accept_picker(&mut self, cx: &mut Context<Self>) {
        let entries = self.picker_entries(cx);
        let Some(entry) = entries.get(self.picker_index) else {
            return;
        };
        let choice = entry.model.clone();
        self.choose_model(choice, cx);
        let show_effort = self.thinking_levels().len() > 1;
        self.picker_page = show_effort.then_some(PickerPage::Effort);
        cx.notify();
    }
}

#[derive(gpui::IntoElement)]
struct PickerTrigger {
    composer: Entity<Composer>,
    name: String,
    effort: Option<String>,
    disabled: bool,
    selected: bool,
}

impl Selectable for PickerTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }
}

impl RenderOnce for PickerTrigger {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let hint = format!("Model and effort · {}", self.name);
        div().w_full().min_w_0().flex().justify_end().child(
            div()
                .id("model-effort-trigger")
                .min_w_0()
                .max_w_full()
                .flex()
                .flex_wrap()
                .justify_end()
                .items_center()
                .gap_x_2()
                .rounded_lg()
                .px_2()
                .py_1()
                .bg(rgb(if self.selected { 0x3a3a3a } else { 0x303030 }))
                .text_sm()
                .line_height(px(19.))
                .tooltip(move |_, cx| cx.new(|_| Tooltip::new(hint.clone())).into())
                .when(!self.disabled, |trigger| {
                    trigger
                        .cursor_pointer()
                        .focusable()
                        .tab_index(0)
                        .hover(|trigger| trigger.bg(rgb(0x414141)))
                        .focus(|trigger| trigger.bg(rgb(0x454545)))
                })
                .on_mouse_down(gpui::MouseButton::Left, move |_, _, cx| {
                    if self.disabled {
                        cx.stop_propagation();
                    }
                })
                .on_key_down(move |event: &gpui::KeyDownEvent, _, cx| {
                    if !self.disabled
                        && !event.is_held
                        && matches!(event.keystroke.key.as_str(), "enter" | "space" | "escape")
                    {
                        self.composer.update(cx, |composer, cx| {
                            if composer.picker_page.is_some() {
                                composer.picker_page = None;
                                cx.notify();
                            } else if event.keystroke.key != "escape" {
                                composer.open_picker(cx);
                            }
                        });
                        cx.stop_propagation();
                    }
                })
                .child(
                    div()
                        .min_w_0()
                        .max_w_full()
                        .whitespace_normal()
                        .text_right()
                        .child(self.name),
                )
                .children(self.effort.map(|effort| {
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(rgb(0xbebebe))
                        .child(effort)
                })),
        )
    }
}

fn effort_label(level: &str) -> String {
    match level {
        "xhigh" => "Extra high".into(),
        _ => {
            let mut chars = level.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
    }
}
