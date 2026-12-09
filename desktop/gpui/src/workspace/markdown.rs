use gpui::{div, prelude::*, px, rgb, AnyElement, App, FontWeight, SharedString, Window};
use gpui_kit::component::text::TextView;
use markdown::{mdast::Node, ParseOptions};
use std::rc::Rc;

enum Block {
    Text(String),
    Table(Vec<Vec<String>>),
}

struct Content {
    source: String,
    blocks: Option<Vec<Block>>,
}

impl Content {
    fn new(source: &str) -> Self {
        Self {
            source: source.into(),
            blocks: parse(source),
        }
    }
}

fn parse(source: &str) -> Option<Vec<Block>> {
    let root = markdown::to_mdast(source, &ParseOptions::gfm()).ok()?;
    // The stock renderer can fetch images and open arbitrary URI schemes.
    // Keep those messages readable as text without processing embedded content.
    if !safe(&root) {
        return None;
    }
    let mut blocks = Vec::new();
    let mut cursor = 0;
    for node in root.children()? {
        let block = match node {
            Node::Table(table) => Block::Table(
                table
                    .children
                    .iter()
                    .filter_map(|row| {
                        Some(row.children()?.iter().map(ToString::to_string).collect())
                    })
                    .collect(),
            ),
            _ => continue,
        };
        let position = node.position()?;
        let before = source.get(cursor..position.start.offset)?.trim();
        if !before.is_empty() {
            blocks.push(Block::Text(before.into()));
        }
        blocks.push(block);
        cursor = position.end.offset;
    }
    let rest = source.get(cursor..)?.trim();
    if !rest.is_empty() {
        blocks.push(Block::Text(rest.into()));
    }
    Some(blocks)
}

fn safe(node: &Node) -> bool {
    match node {
        Node::Image(_) | Node::ImageReference(_) | Node::Html(_) => false,
        Node::Definition(definition) => web_url(&definition.url),
        Node::Link(link) if !web_url(&link.url) => false,
        _ => node
            .children()
            .is_none_or(|children| children.iter().all(safe)),
    }
}

fn web_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

pub(super) fn render(
    scope: &'static str,
    index: usize,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let id = format!("{scope}-{index}");
    let state = window.use_keyed_state(SharedString::from(format!("{id}-markdown")), cx, |_, _| {
        Rc::new(Content::new(text))
    });
    if state.read(cx).source != text {
        state.update(cx, |content, _| *content = Rc::new(Content::new(text)));
    }
    let content = state.read(cx).clone();
    let Some(blocks) = &content.blocks else {
        return super::reply_style::body()
            .child(text.to_owned())
            .into_any_element();
    };
    render_blocks(&id, blocks, window, cx).into_any_element()
}

fn render_blocks(prefix: &str, blocks: &[Block], window: &mut Window, cx: &mut App) -> gpui::Div {
    super::reply_style::body()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .children(blocks.iter().enumerate().map(|(index, block)| {
            let id = format!("{prefix}-{index}");
            match block {
                Block::Text(text) => TextView::markdown(SharedString::from(id), text.clone())
                    .style(super::reply_style::style(cx))
                    .selectable(true)
                    .into_any_element(),
                Block::Table(rows) => {
                    table(SharedString::from(id), rows, window, cx).into_any_element()
                }
            }
        }))
}

fn column_widths(rows: &[Vec<String>]) -> Vec<f32> {
    let mut widths = Vec::<f32>::new();
    for row in rows {
        widths.resize(widths.len().max(row.len()), 72.);
        for (index, cell) in row.iter().enumerate() {
            let longest_word = cell
                .split_whitespace()
                .map(|word| word.chars().count())
                .max()
                .unwrap_or(0);
            let preferred = (cell.chars().count() as f32 * 7. + 20.).clamp(72., 300.);
            widths[index] = widths[index]
                .max(preferred)
                .max(longest_word as f32 * 8. + 24.);
        }
    }
    widths
}

fn table(
    id: SharedString,
    rows: &[Vec<String>],
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + 'static {
    let widths = column_widths(rows);
    let total: f32 = widths.iter().sum();
    let head = rows.first().cloned().unwrap_or_default();
    let body: Vec<Vec<String>> = rows.get(1..).unwrap_or(&[]).to_vec();
    // The header sits outside the vertical scroll so it stays put while rows
    // move; both live in one horizontal scroll so columns stay aligned and the
    // horizontal scrollbar carries the whole table.
    let body_widths = widths.clone();
    let body_box = super::transcript::scroll_box(
        SharedString::from(format!("{id}-body")),
        super::transcript::Axes::Vertical,
        window,
        cx,
        move |area| {
            area.max_h(px(340.)).child(
                div().flex().flex_col().children(
                    body.iter()
                        .map(move |row| table_row(row, &body_widths, false)),
                ),
            )
        },
    );
    super::transcript::scroll_box(
        id,
        super::transcript::Axes::Horizontal,
        window,
        cx,
        move |area| {
            area.rounded_md()
                .border_1()
                .border_color(rgb(0x3b3b3b))
                .child(
                    div()
                        .w(px(total))
                        .min_w_full()
                        .flex()
                        .flex_col()
                        .child(table_row(&head, &widths, true))
                        .child(body_box),
                )
        },
    )
}

fn table_row(row: &[String], widths: &[f32], head: bool) -> gpui::Div {
    div()
        .flex()
        .border_b_1()
        .border_color(rgb(0x3b3b3b))
        .when(head, |row| {
            row.bg(rgb(0x2b2b2b)).font_weight(FontWeight::SEMIBOLD)
        })
        .children(widths.iter().enumerate().map(|(column, width)| {
            let last = column + 1 == widths.len();
            div()
                .flex_none()
                .w(px(*width))
                .when(last, |cell| cell.flex_1().min_w(px(*width)))
                .px_3()
                .py_2()
                .when(!last, |cell| cell.border_r_1())
                .border_color(rgb(0x3b3b3b))
                .child(row.get(column).cloned().unwrap_or_default())
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_columns_allow_long_words_and_keep_narrow_columns_readable() {
        let Some(blocks) =
            parse("Before\n\n| File | Stars |\n| --- | --- |\n| documentation | 123 |\n\nAfter")
        else {
            panic!("GFM table should render");
        };
        let [Block::Text(_), Block::Table(rows), Block::Text(_)] = blocks.as_slice() else {
            panic!("Expected a separate scrollable table");
        };
        let widths = column_widths(rows);
        assert!(widths[0] >= 13. * 8. + 24.);
        assert!(widths[1] >= 72.);
    }

    #[test]
    fn lists_reach_text_view_as_markdown() {
        let source = "- **Start** with `cargo new`.\n  - Nested item\n- [x] Done";
        let blocks = parse(source).unwrap();
        assert!(matches!(blocks.as_slice(), [Block::Text(text)] if text == source));
    }

    #[test]
    fn embedded_images_and_unsafe_links_stay_plain_text() {
        for source in [
            "![image](https://example.test/image.png)",
            "<img src='https://example.test/pixel'>",
            "[local](file:///tmp/example)",
            "[link][ref]\n\n[ref]: custom:place",
        ] {
            assert!(parse(source).is_none(), "{source}");
        }
        assert!(parse("[link](https://example.test)").is_some());
    }
}
