use super::*;
use gpui::ScrollHandle;
use gpui_component::StyledExt as _;

/// The memories modal: one memory per page, a fixed body that scrolls when a
/// memory is long, and the same size whether the memory is short or long.
pub(super) struct MemoriesView {
    entries: Option<Result<Vec<desktop::MemoryEntry>, String>>,
    page: usize,
    scroll: ScrollHandle,
}

impl MemoriesView {
    fn load(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let load = cx
            .background_executor()
            .spawn(async move { desktop::memories(&folder).map_err(|error| error.to_string()) });
        cx.spawn(async move |view, cx| {
            let entries = load.await;
            let _ = view.update(cx, |this, cx| {
                this.entries = Some(entries);
                this.page = 0;
                cx.notify();
            });
        })
        .detach();
    }

    fn turn(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(Ok(entries)) = &self.entries else {
            return;
        };
        let last = entries.len().saturating_sub(1);
        let page = (self.page as isize + delta).clamp(0, last as isize) as usize;
        if page != self.page {
            self.page = page;
            self.scroll.set_offset(gpui::point(px(0.), px(0.)));
            cx.notify();
        }
    }
}

impl Render for MemoriesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = self.entries.as_ref();
        let count = entries
            .and_then(|entries| entries.as_ref().ok())
            .map_or(0, Vec::len);
        let current = entries
            .and_then(|entries| entries.as_ref().ok())
            .and_then(|entries| entries.get(self.page));
        div()
            .flex()
            .flex_col()
            .w_full()
            // Fixed height: a short memory leaves space below instead of
            // shrinking the modal.
            .h(px(420.))
            .gap_3()
            .child(match current {
                Some(entry) => div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(div().font_semibold().child(entry.name.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(0xbcbcbc))
                            .child(entry.scope),
                    )
                    .into_any_element(),
                None => match entries {
                    None => sidebar_note("Loading memories…".into()).into_any_element(),
                    Some(Err(error)) => {
                        sidebar_note(format!("Couldn't read memories. {error}")).into_any_element()
                    }
                    Some(Ok(_)) => sidebar_note("No saved memories yet.".into()).into_any_element(),
                },
            })
            .child(
                div()
                    .id("memories-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(0x363636))
                    .bg(rgb(0x212121))
                    .p_3()
                    .text_sm()
                    .children(current.map(|entry| {
                        super::markdown::render("memory", self.page, &entry.text, window, cx)
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("memories-prev")
                            .small()
                            .outline()
                            .label("Previous")
                            .disabled(self.page == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.turn(-1, cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_center()
                            .text_xs()
                            .text_color(rgb(0xbcbcbc))
                            .child(if count == 0 {
                                "Nothing to show".into()
                            } else {
                                format!("{} of {count}", self.page + 1)
                            }),
                    )
                    .child(
                        Button::new("memories-next")
                            .small()
                            .outline()
                            .label("Next")
                            .disabled(count == 0 || self.page + 1 >= count)
                            .on_click(cx.listener(|this, _, _, cx| this.turn(1, cx))),
                    ),
            )
    }
}

impl Workspace {
    /// Opens the memories modal and loads the folder's saved memory into it.
    pub(super) fn show_memories(&self, window: &mut Window, cx: &mut Context<HibiWindow>) {
        let view = cx.new(|_| MemoriesView {
            entries: None,
            page: 0,
            scroll: ScrollHandle::new(),
        });
        view.update(cx, |this, cx| this.load(self.folder.clone(), cx));
        let content = view.clone();
        window.open_dialog(cx, move |dialog, window, _| {
            dialog
                .title("Memories")
                .centered()
                .width(px(640.).min(window.viewport_size().width - px(36.)))
                .child(content.clone())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    fn entry(name: &str) -> desktop::MemoryEntry {
        desktop::MemoryEntry {
            scope: "Global",
            name: name.into(),
            text: format!("body of {name}"),
        }
    }

    #[gpui::test]
    fn paging_stays_inside_the_entries_and_rewinds_the_scroll(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|_, _| MemoriesView {
            entries: Some(Ok(vec![entry("first"), entry("second")])),
            page: 0,
            scroll: ScrollHandle::new(),
        });
        let page = |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| view.read(cx).page);

        assert_eq!(page(cx), 0);
        cx.update(|_, cx| view.update(cx, |this, cx| this.turn(-1, cx)));
        assert_eq!(page(cx), 0, "no page before the first");
        cx.update(|_, cx| view.update(cx, |this, cx| this.turn(1, cx)));
        assert_eq!(page(cx), 1);
        cx.update(|_, cx| view.update(cx, |this, cx| this.turn(1, cx)));
        assert_eq!(page(cx), 1, "no page past the last");
        cx.update(|_, cx| view.update(cx, |this, cx| this.turn(-1, cx)));
        assert_eq!(page(cx), 0);
    }

    #[gpui::test]
    fn an_empty_or_failed_load_never_pages(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|_, _| MemoriesView {
            entries: Some(Ok(Vec::new())),
            page: 0,
            scroll: ScrollHandle::new(),
        });
        cx.update(|_, cx| view.update(cx, |this, cx| this.turn(1, cx)));
        assert_eq!(cx.update(|_, cx| view.read(cx).page), 0);
    }
}
