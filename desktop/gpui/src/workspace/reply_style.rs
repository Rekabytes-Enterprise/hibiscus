//! The single hook for reply typography. Every renderer of model text — replies,
//! compaction summaries, reasoning — builds its text style here, so a change is
//! one edit in one place and applies everywhere at once.
//!
//! The intent: calm emphasis, more air, lighter code chips. The model bolds a
//! lot; rendering strong at semibold in the body colour instead of bright white
//! keeps that emphasis from reading as a wall of highlights.
use gpui::{px, rgb, Rems, StyleRefinement, Styled};
use gpui_component::{text::TextViewStyle, ActiveTheme};
use std::sync::Arc;

/// Body text sits a touch below pure white so bold, which shares the foreground,
/// reads as a lift rather than a highlight.
pub(crate) const BODY: u32 = 0xd6d6d6;
const CODE_CHIP: u32 = 0x2a2a2a;
const CODE_TEXT: u32 = 0xcfcfcf;

pub(crate) fn style(cx: &gpui::App) -> TextViewStyle {
    let theme = cx.theme();
    let mut highlight = (*theme.highlight_theme).clone();
    highlight.style.editor_foreground = Some(rgb(BODY).into());
    // Strong is the model's favourite emphasis; keep it a lift, not a highlight.
    let mut strong = highlight
        .style
        .syntax
        .emphasis_strong
        .or(highlight.style.syntax.emphasis);
    if let Some(strong) = &mut strong {
        strong.color = Some(rgb(BODY).into());
        strong.font_weight = Some(gpui_component::highlighter::FontWeightContent::Semibold);
        highlight.style.syntax.emphasis_strong = Some(*strong);
    }
    TextViewStyle {
        paragraph_gap: Rems(0.85),
        heading_base_font_size: px(14.),
        heading_font_size: Some(Arc::new(|level, _base| match level {
            1 => px(19.),
            2 => px(16.5),
            _ => px(14.5),
        })),
        highlight_theme: Arc::new(highlight),
        code_block: StyleRefinement::default()
            .bg(rgb(0x242424))
            .p(px(10.))
            .clone(),
        inline_code: gpui::HighlightStyle {
            color: Some(rgb(CODE_TEXT).into()),
            background_color: Some(rgb(CODE_CHIP).into()),
            ..Default::default()
        },
        is_dark: true,
        ..Default::default()
    }
}

/// The wrapper every reply body sits in: size and leading live here because
/// TextViewStyle carries colour and spacing but not the base line height.
pub(crate) fn body() -> gpui::Div {
    gpui::div()
        .text_size(px(14.))
        .line_height(px(23.))
        .text_color(rgb(BODY))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn the_hook_calm_emphasis_and_adds_air(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let style = cx.update(|cx| style(cx));
        assert_eq!(style.paragraph_gap, Rems(0.85));
        let heading = style.heading_font_size.expect("heading sizes set");
        assert_eq!(heading(1, px(14.)), px(19.));
        assert_eq!(heading(3, px(14.)), px(14.5));
        let strong = style
            .highlight_theme
            .style
            .syntax
            .emphasis_strong
            .expect("strong styled");
        assert_eq!(
            strong.font_weight,
            Some(gpui_component::highlighter::FontWeightContent::Semibold)
        );
        assert_eq!(
            style.inline_code.background_color,
            Some(rgb(CODE_CHIP).into())
        );
    }
}
