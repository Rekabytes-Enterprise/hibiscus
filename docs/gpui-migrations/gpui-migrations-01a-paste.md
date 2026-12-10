# Step 1A: attach pasted images and PDFs

Commit message: `feat(desktop): attach pasted images and PDFs in GPUI`

Needs: nothing. Follow the rules in [gpui-migrations-01.md](gpui-migrations-01.md).

## What the Svelte app does

`desktop/src/lib/Composer.svelte`, `onpaste`: when the clipboard holds at least one PDF or image file, the paste becomes attachments and no text goes into the draft. Any other paste stays plain text.

## What GPUI does today

The composer's textarea (`desktop/gpui/src/composer.rs`, `Textarea::new(&self.draft)` near line 768) pastes text only. Files can only be attached through the `+` button (`choose_files`).

## What to build

Files: `desktop/gpui/src/composer.rs`, `desktop/gpui/src/attachments.rs`.

1. On the composer's `Textarea`, add `.on_paste(handler)`. gpui-component already supports this: the handler gets the `gpui::ClipboardItem` and returns `true` when it handled the paste, which stops the normal text paste. Capture a weak handle to the composer (`cx.entity().downgrade()`) so the handler can update it.
2. In the handler, go through `clipboard.entries()`:
   - `ClipboardEntry::ExternalPaths(paths)`: each path is a copied file. Pass it to `Attachment::from_path`.
   - `ClipboardEntry::Image(image)`: a copied image with no file behind it. Only accept PNG, JPEG, WebP and GIF (`gpui::ImageFormat`). Write `image.bytes` to a new file in `std::env::temp_dir().join("hibiscus-paste")`, named `pasted-{image.id}.{ext}`, then call `Attachment::from_path` on it. Put this write in a new function in `attachments.rs`, for example `pub fn from_clipboard_image(image: &gpui::Image) -> Result<Attachment, String>`, so a test can call it.
   - `ClipboardEntry::String`: ignore it.
3. If the clipboard gave at least one PDF or image, add those attachments and return `true`. Otherwise return `false` so the text paste still runs.
4. Add attachments through the same checks `choose_files` uses: skip a path that's already attached, use `can_add`, and set the same notice ("Attach up to four PDFs and four images.") when the limit is hit, or the `from_path` error when the file isn't supported. Move that loop out of `choose_files` into one helper, for example `fn add_attachments(&mut self, paths: Vec<PathBuf>, cx)`, and call it from both places. Don't copy the loop.
5. Don't attach while a run is going (`self.running`). The `+` button is disabled then, so paste behaves the same way: return `false`.

Mark the temp file shortcut with a code comment: `// shortcut: pasted images stay in the temp folder until the OS clears it; delete them after sending if they pile up.`

## Tests

In `composer.rs` or `attachments.rs`, `#[cfg(test)]`:
- `pasted_png_becomes_an_attachment`: build a `gpui::Image` with PNG bytes (an 8-byte PNG signature plus a tiny valid image is enough, see `matches_image` in `attachments.rs`), call `from_clipboard_image`, check that the file exists, ends in `.png` and gives an image attachment.
- `pasted_svg_is_not_attached`: an `ImageFormat::Svg` image gives an error and writes no file.
- A `#[gpui::test]` that writes a `ClipboardItem` holding an image to the test clipboard (`cx.write_to_clipboard`), dispatches `gpui_component::input::Paste` to the focused composer, and checks there is one attachment and the draft is unchanged. A second case pastes a plain string and checks the draft got the text and there are no attachments. Reuse `draw_composer` and `set_draft` from the existing tests.

## Step 1A-2: what it looks like

Commit message: `feat(desktop): show image thumbnails and PDF chips in the GPUI composer`

This is a second commit on top of 1A. Today every attachment is the same grey text chip with the file name, so a pasted screenshot shows as `pasted-181504633049780239…`, a temp name that says nothing. The Svelte app shows images as thumbnails and PDFs as file chips.

File: `desktop/gpui/src/composer.rs`, the attachment row inside the composer box (`self.attachments.iter()`, near line 780). Add `pub fn is_pdf(&self) -> bool` on `Attachment` in `attachments.rs` if the row needs the kind.

### What the composer holds after pasting one screenshot and one PDF

```
┌────────────────────────────────────────────────────────────────┐
│ ┌──────┐(x)                                                     │
│ │      │                                                        │
│ │ img  │        images row: 56 × 56 thumbnails, 8 px apart     │
│ └──────┘                                                        │
│ ┌──────────────────────────────┐                                │
│ │ [file-text] report-q3.pdf  x │   PDFs row: one chip per PDF    │
│ └──────────────────────────────┘                                │
│ Message Hibi…                                                   │
│                                                                 │
│ +                                       qwen3.7-max  Off   (↑)  │
└────────────────────────────────────────────────────────────────┘
```

Images first, then PDFs, each in its own wrapping row, the same order as `Composer.svelte` lines 144 to 162. Nothing else changes in the composer.

### Image thumbnail

Copied from `.thumb` in `desktop/src/app.css` (lines 490 to 493):
- 56 × 56 px. The image fills it, cropped, not stretched: `gpui::img(item.path.clone())` with `.object_fit(gpui::ObjectFit::Cover)`.
- 8 px rounded corners and a 1 px border in the composer's border colour (`0x515151`).
- No file name under it. Hovering it shows the file name as a tooltip, so a user can still tell two images apart.
- Remove button: a 20 × 20 px circle sitting on the top-right corner, offset 6 px outward (`.absolute().top(px(-6.)).right(px(-6.))`), with the composer background (`0x292929`), a 1 px `0x515151` border and a 12 px `X` icon in the middle. Tooltip "Remove". It keeps the click and Enter/Space handlers the current chip's × has.
- While a run is going, hide the remove button, as the current chip does.

### PDF chip

Copied from `.document` in `Composer.svelte` (line 208):
- One row: a 15 px `FileText` icon, the file name, then a 13 px `X` remove button. 6 px gap.
- 2 px top and bottom padding, 6 px side padding, 6 px rounded corners, 1 px `0x515151` border, no fill, 12 px text.
- The name truncates with an ellipsis. Cap the chip at 220 px wide as today. The icon and the × never shrink (`flex_none`).
- Tooltip on the name with the full file name.

### Icons

Use the Lucide icons GPUI already uses (`gpui_component::Icon`, see `account_settings.rs`). Lucide matches the Feather set the Svelte app uses. Use `FileText` and `X`, and check the exact names exist in `gpui_kit_assets::IconName`. Don't use text characters like `×` or `📄`. No emoji.

### Tests

- A `#[gpui::test]` that draws the composer with one image and one PDF attachment and checks the image row has one thumbnail with no file-name text, and the PDF row has one chip with the name. Use element ids (`("attachment-image", index)`, `("attachment-pdf", index)`) so the test can find them.
- Removing the image through its button leaves the PDF in place, and the reverse.

### Done when

- A pasted screenshot shows as a 56 px thumbnail of the picture, not as `pasted-…`.
- A PDF shows as a bordered chip with the file icon and its name.
- Both remove buttons work by click and keyboard, and are hidden during a run.
- The file picker's attachments look the same, since they share the row.

## Done when (1A)

- Copying an image (a screenshot to the clipboard) and pasting into the composer adds it as an attachment.
- Copying a PDF or image file in Finder and pasting adds it.
- Pasting text still inserts text.
- The four-PDF and four-image limits and their notice apply to paste too.
- `choose_files` and paste share one helper.
