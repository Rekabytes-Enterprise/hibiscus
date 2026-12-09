# Phase 2: small chat and app features

Each of these is one button, one banner or one handler.

| Feature | Svelte desktop | To do in GPUI |
|---|---|---|
| Rooxcode outage fallback | When the last notice is a Rooxcode 5xx or a discovery failure, the chat offers "Switch to X and send again" with the first model from another provider (`chat.ts` `outage()`, `ChatView.svelte`, `App.svelte` `switchModel`) | The same check on the last notice, plus a button in the notice that switches the model and resends the last prompt if it had no images |
| Rooxcode usage notice | `RooxcodeUsageNotice.svelte` | Show the same notice where GPUI shows account limits |
| Quit confirmation | "A session is still working. Quitting stops it." before quitting (`App.svelte`, `onConfirmQuit`) | Ask before quitting when any session is running. Today `main.rs` stops the jobs without asking |
| Open file in editor | `open_file` from file links in the chat and from the diff | A click on a file path in the transcript or the git changes opens it in the default app. Keep Reveal |
| Drag and drop | Dropping files on the composer attaches them (`ondrop`) | Accept dropped files on the composer and show a drop highlight. Use the same attach path as phase 1 |

## Done when

- Each row works as in the Svelte app and has a test.
