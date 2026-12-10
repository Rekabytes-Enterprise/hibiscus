# Phase 2: small chat and app features

Each of these is one button, one banner or one handler.

| Feature | Svelte desktop | To do in GPUI |
|---|---|---|
| Rooxcode outage fallback | When the last notice is a Rooxcode 5xx or a discovery failure, the chat offers "Switch to X and send again" with the first model from another provider (`chat.ts` `outage()`, `ChatView.svelte`, `App.svelte` `switchModel`) | The same check on the last notice, plus a button in the notice that switches the model and resends the last prompt if it had no images |
| Rooxcode usage notice | `RooxcodeUsageNotice.svelte` | Show the same notice where GPUI shows account limits |
| Quit confirmation | "A session is still working. Quitting stops it." before quitting (`App.svelte`, `onConfirmQuit`) | Ask before quitting when any session is running. Today `main.rs` stops the jobs without asking |
| Open file in editor | `open_file` from the file list in Details (`Details.svelte:138`) and an open button on each file in the diff pane (`DiffPane.svelte:66`) | The same two places in GPUI: `workspace/details.rs` and `workspace/git_changes.rs`. Keep Reveal |
| Drag and drop | Dropping files on the composer attaches them (`ondrop`) | Accept dropped files on the composer and show a drop highlight. Use the same attach path as phase 1 |

## What it looks like

Each mockup shows only what that feature adds. Everything else on screen stays as GPUI draws it today.

### Rooxcode outage fallback

The last notice in the transcript gets a text link at its end. It shows only on the newest notice, and only when a model from another provider exists.

```
  <the notice text, as GPUI shows it today> Switch to openrouter/qwen3.7-max and send again
                                             └──────────── link, accent colour ────────────┘
```

When the last prompt had images, the link reads `Switch to openrouter/qwen3.7-max` and doesn't resend. Clicking it changes the composer's model chip to that model, then sends.

### Rooxcode usage notice

A strip above the composer box, in the same place GPUI shows account limits today (`composer.account_limit`):

```
 ┌───────────────────────────────────────────────────────────────────────┐
 │ (!) Weekly usage limit reached   Room again Thu 3:40 PM   Get more usage  x │
 └───────────────────────────────────────────────────────────────────────┘
```

- `(!)` is the 16 px `alert-circle` icon. The title is bold. "Room again …" is grey.
- The title is one of: `5-hour and weekly limits reached`, `Weekly usage limit reached`, `5-hour usage limit reached`, `Rooxcode usage limit reached` (`RooxcodeUsageNotice.svelte:21`).
- `Get more usage` opens https://rooxcode.reka-bytes.my. If that fails, a grey `Open https://rooxcode.reka-bytes.my in your browser.` appears after the time.
- `x` dismisses it.

### Quit confirmation

A native warning dialog (`window.prompt` with `PromptLevel::Warning`), only when a run is going:

```
 ┌─────────────────────────────────────────────┐
 │ (!) Quit Hibiscus?                          │
 │     A session is still working. Quitting     │
 │     stops it.                                │
 │                          [Cancel]  [Quit]    │
 └─────────────────────────────────────────────┘
```

With more than one run the text is `3 sessions are still working. Quitting stops them.` With no runs, Hibiscus quits with no dialog.

### Open file

Details panel, Files section. Each file row becomes a button: a 16 px `file-text` icon, then the file name, cut short with "…" when long. Tooltip `Open src/engine/agent.rs` with the full path.

```
 Files
  [file-text] agent.rs
  [file-text] session.rs
```

Git changes, each file header gets one 14 px `arrow-up-right` icon button at its right end, tooltip `Open file`:

```
 src/engine/agent.rs   +12 -3                     [↗]
```

If opening fails, the error shows in the composer's notice line.

### Drag and drop

While files are dragged over the composer, its box changes border to the grey text colour and its fill to the selected-row colour. Nothing else changes, no "Drop here" text. Dropping attaches the files and they show as in step 1A-2. Dragging out restores the normal box.

```
 ┌──────────────────────────────────────────┐   <- border lighter, fill lighter
 │ Message Hibi…                            │
 │ +                     qwen3.7-max  Off (↑)│
 └──────────────────────────────────────────┘
```

## Done when

- Each row works as in the Svelte app and has a test.
