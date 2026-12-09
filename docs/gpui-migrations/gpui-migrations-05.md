# Phase 5: browser pane

| Feature | Svelte desktop | To do in GPUI |
|---|---|---|
| Agent browser | `BrowserPane.svelte` (543 lines) shows the headless Chrome the agent drives with the `browser` tool. It opens on `tool_execution_start` for `browser` (`App.svelte`, `browsing`) | A side pane that shows the page and updates after each `browser` call |
| Dev server preview | Starting `dev_server` opens the pane with the server's URL and output | Open the pane on `dev_server` start, and show its URL and output |
| Open and close | A title bar button, and it closes on a new turn (`browserShown`) | The same behaviour |

Before building, check whether GPUI can embed a web view on each platform. If it can't, show screenshots from the agent browser instead of a live page.

## Done when

- A chat that uses `browser` or `dev_server` shows the pane in GPUI as it does in the Svelte app.
