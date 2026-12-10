# Step 2F: attach dropped files in the composer

Commit message: `feat(desktop): attach dropped files in the GPUI composer`

Needs: nothing. Build it after 2A and 2B, since all three change `composer.rs`. Follow the rules in [gpui-migrations-01.md](gpui-migrations-01.md#rules-for-whoever-implements-a-step).

## What the Svelte app does

`desktop/src/lib/Composer.svelte` line 140: dragging files over the composer sets `dragging`, which changes the box's border to `--muted` and its fill to `--selected` (`app.css` line 486). Dropping attaches the files through the same `attach` as the picker and paste, and does nothing while the composer is blocked.

## What GPUI does today

The composer has no drop handler. The `+` picker and paste both call `add_attachments` (`composer.rs`), which checks for duplicates, the limits and the file type.

## What to build

File: `desktop/gpui/src/composer.rs`.

1. On the composer box, the same element that draws its border, add `.on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, window, cx| …))`. Pass `paths.paths()` to `add_attachments`. While `self.running`, ignore the drop, as the `+` button does.
2. Add `.drag_over::<gpui::ExternalPaths>(|style, _, _, _| …)` on the same element: border `0x9b9893` (the dark theme `--muted`), fill `rgba(0xffffff1f)` (the dark theme `--selected`). GPUI drops the style on its own when the drag leaves.
3. Dropped files that can't be attached show the same notice as the `+` button. No text is inserted for a drop, unlike paste.

## What it looks like

While files are dragged over the composer, only the box changes:

```
 ┌──────────────────────────────────────────┐   <- border lighter, fill lighter
 │ Message Hibi…                            │
 │ +                     qwen3.7-max  Off (↑)│
 └──────────────────────────────────────────┘
```

- No "Drop here" text and no icon.
- After the drop, the files show as thumbnails and PDF chips, as in step 1A-2.
- Dragging out restores the normal box.

## Tests

In `composer.rs`, `#[cfg(test)]`, reusing `draw_composer` and the test PNG:
- A `#[gpui::test]` that simulates dropping `ExternalPaths` with one PNG and one `.txt` on the composer, and checks one attachment and the unsupported-file notice. If the test context can't simulate a drop, move the drop body into a method (`fn drop_files(&mut self, paths: &[PathBuf], cx)`), test that, and say why in the commit body.
- A second case with `running` set checks nothing is attached.

## Done when

- Dropping PDFs and images on the composer attaches them, with the same limits and notices as the `+` button.
- The box shows the drag-over style while files are over it.
- Drops do nothing while a run is going.
