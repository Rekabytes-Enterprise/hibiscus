# Step 2C: ask before quitting while a run is going

Commit message: `feat(desktop): ask before quitting GPUI while a run is going`

Needs: nothing. Follow the rules in [gpui-migrations-01.md](gpui-migrations-01.md#rules-for-whoever-implements-a-step).

## What the Svelte app does

- `desktop/src-tauri/src/main.rs` line 1096 and line 1182: when the window is closed or the app is asked to exit, and any session is working, it prevents the close and emits `confirm-quit` with the count.
- `desktop/src/App.svelte` line 317: it asks with a warning dialog, title `Quit Hibiscus?`, text `A session is still working. Quitting stops it.` for one, or `{count} sessions are still working. Quitting stops them.` for more, and an OK button labelled `Quit`. Quit stops the runs and quits.

## What GPUI does today

`desktop/gpui/src/main.rs`: closing the last window quits (`on_window_closed`), and `on_app_quit` stops dev servers and jobs. Nothing asks.

## What to build

Files: `desktop/gpui/src/main.rs`, `desktop/gpui/src/workspace.rs`, `desktop/gpui/src/workspace/runs.rs`.

1. **Count runs.** Add `pub fn len(&self) -> usize` on `Runs` (shown plus background), and `pub(super) fn working_count(&self) -> usize` on `Workspace` that returns it.
2. **Ask on close.** In `HibiWindow::new`, register `window.on_window_should_close(cx, …)`. When `working_count()` is 0, return `true` and close as today. Otherwise return `false`, then show `window.prompt(PromptLevel::Warning, "Quit Hibiscus?", Some(text), &["Quit", "Cancel"], cx)` with the Svelte text for the count. When the answer is Quit, stop every run (set each run's `stop` flag, shown and background), then `cx.quit()`.
3. **Ask once.** Keep a `quitting: bool` on `HibiWindow` so a second close while the prompt is open doesn't open a second prompt, and so the close after Quit goes through.
4. **Other ways to quit.** GPUI has no app menu here, so Cmd+Q isn't bound. Check whether the Dock's Quit reaches `on_app_quit` without a way to cancel it. If it does, leave it as it is and say so in the commit body. Don't add an app menu in this step.

## What it looks like

A native warning dialog, only when a run is going:

```
 ┌─────────────────────────────────────────────┐
 │ (!) Quit Hibiscus?                          │
 │     A session is still working. Quitting     │
 │     stops it.                                │
 │                          [Cancel]  [Quit]    │
 └─────────────────────────────────────────────┘
```

- With 3 runs the text is `3 sessions are still working. Quitting stops them.`
- Cancel leaves everything as it was, runs included.
- With no runs, closing the window quits with no dialog, as today.

## Tests

- `quit_text_counts_sessions` in `workspace.rs` or `main.rs`: move the text into a pure `fn quit_text(count: usize) -> String` and check 1 and 3.
- `len_counts_shown_and_background_runs` in `workspace/runs.rs`.

## Done when

- Closing the window with any run going asks first, with the Svelte title, text and buttons.
- Quit stops every run, then quits. Cancel keeps the window open and the runs going.
- With no runs, closing quits as before.
