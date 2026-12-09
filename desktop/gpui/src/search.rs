//! The one search field used across the app. A quiet surface with a search
//! glyph and no focus ring: focus is shown by the caret, not a border, so the
//! field looks the same whether or not it is being typed in.
use gpui::{div, prelude::*, px, rgb, Entity, IntoElement};
use gpui_component::input::{Input, InputState};

pub(crate) fn field(state: &Entity<InputState>) -> impl IntoElement {
    div().w_full().rounded_md().bg(rgb(0x1f1f1f)).child(
        Input::new(state).appearance(false).w_full().prefix(
            gpui::svg()
                .path("sidebar/search.svg")
                .size(px(16.))
                .text_color(rgb(0xadadad)),
        ),
    )
}
