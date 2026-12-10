# Phase 5: browser pane

| Feature | Svelte desktop | To do in GPUI |
|---|---|---|
| Agent browser | `BrowserPane.svelte` (543 lines) shows the headless Chrome the agent drives with the `browser` tool. It opens on `tool_execution_start` for `browser` (`App.svelte`, `browsing`) | A side pane that shows the page and updates after each `browser` call |
| Dev server preview | Starting `dev_server` opens the pane with the server's URL and output | Open the pane on `dev_server` start, and show its URL and output |
| Open and close | A title bar button, and it closes on a new turn (`browserShown`) | The same behaviour |

No web view is needed. The Svelte pane doesn't embed one either: it draws the frames the headless Chrome streams (`canvas` in `BrowserPane.svelte`) and sends mouse and key events back. GPUI does the same: draw each frame as an image and forward input.

## What it looks like

A pane on the right of the chat, the same place as the Details and Tasks panels.

```
 ┌ chat ───────────────────────┐┌ browser ─────────────────────────────────────┐
 │                              ││ ←  →  ⟳  [msg]  [ http://localhost:5173/    ] (!)2 [>_] ⤢ x │
 │                              ││ ┌──────────────────────────────────────────┐ │
 │                              ││ │                                          │ │
 │                              ││ │        the page, as streamed frames      │ │
 │                              ││ │                 ▲ agent cursor           │ │
 │                              ││ │                                          │ │
 │                              ││ └──────────────────────────────────────────┘ │
 │                              ││ 2 comments                                  │
 └──────────────────────────────┘└──────────────────────────────────────────────┘
```

Header, left to right, all 14 px icon buttons:
- `arrow-left` Back, `arrow-right` Forward and `rotate-cw` Reload. Disabled until the page is live.
- `message-square` Comment on an element, which stays highlighted while on. (`[msg]` above only marks its place.)
- The address field, placeholder `Type a URL`.
- `alert-circle` with a count, only when the page has errors. It toggles the error list.
- `terminal`, only for a dev server. It toggles the server output.
- `maximize` / `minimize` to widen or narrow the pane. `x` closes it.

Page area:
- Keep the page's aspect ratio. Before the first frame: grey `Waiting for the page…` in the middle.
- The agent's cursor is an 18 px arrow at its last position, with a ripple on each click.
- Commenting: hovering outlines the element under the pointer. Clicking pins it with a numbered badge and opens a small field `What should change?` with an `Add` button under it. Esc leaves.
- Below the page: `2 comments`, or `2 comments in the message box` once they've been handed to the composer.
- Errors (loading failed and so on) show as a red line under the header.

## Done when

- A chat that uses `browser` or `dev_server` shows the pane in GPUI as it does in the Svelte app.
