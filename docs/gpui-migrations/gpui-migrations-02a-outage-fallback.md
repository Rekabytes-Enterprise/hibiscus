# Step 2A: offer another model when Rooxcode is down

Commit message: `feat(desktop): offer another model when Rooxcode is down in GPUI`

Needs: nothing. Follow the rules in [gpui-migrations-01.md](gpui-migrations-01.md#rules-for-whoever-implements-a-step).

## What the Svelte app does

- `desktop/src/lib/chat.ts`, `DOWN` (line 454) and `outage()` (line 460): a chat is in an outage when it isn't running and its last item is an error notice whose text matches `/^Rooxcode (HTTP 5\d\d:|model discovery failed)/`. The prompt to resend is the user message before the notice, but only when nothing of the turn came back and the message had no images.
- `desktop/src/App.svelte`, `otherModel()` (line 435): the fallback is the first model in the catalog whose provider isn't `rooxcode`. With none, nothing is offered.
- `desktop/src/lib/ChatView.svelte` line 128: a link after the notice reads `Switch to {provider}/{id} and send again`, or `Switch to {provider}/{id}` when there's no prompt to resend.
- `App.svelte`, `switchModel()` (line 464) and `useModel()` (line 440): clicking sets the model, shows the notice `Rooxcode is unavailable, so this session switched to {provider}/{id}. Use the model button to change it.`, then resends the prompt if there is one.

## What GPUI does today

A failed run ends in `Workspace::finish_run` (`desktop/gpui/src/workspace.rs`), which hands the error to `finish`, and the error shows in the composer's notice banner (`composer.rs`, `notice_banner`, title "Chat status"). Nothing offers another model.

## What to build

Files: `desktop/gpui/src/composer.rs`, `desktop/gpui/src/workspace.rs`.

1. **Spot the outage.** Add a pure function in `composer.rs`, `fn is_outage(error: &str) -> bool`, with the same rule as `DOWN`: the text starts with `Rooxcode HTTP 5` followed by two digits and `:`, or with `Rooxcode model discovery failed`. Don't add a regex dependency.
2. **Pick what to resend.** In `finish_run`, when the shown run failed and `is_outage(&error)`: the prompt to resend is `run.prompt` when `run.attachments` is empty and the run produced nothing. Add `pub(super) fn is_empty(&self) -> bool` on `LiveTranscript` (`workspace/transcript.rs`) for "nothing came back": no reply text, no tool rows. Otherwise there's no prompt to resend. Pass this to the composer with a new `composer.outage(resend: Option<String>, cx)` call after `finish` has set the notice.
3. **Pick the fallback.** In the composer, the fallback is the first entry in its loaded catalog (`self.catalog`, `catalog.models`) whose `model.provider != "rooxcode"`. No fallback means no link.
4. **The link.** In `notice_banner`, when an outage is stored and a fallback exists, add a text button under the body with the label from the Svelte app. Clicking it:
   - calls `choose_model(fallback)`, the same path the model picker uses
   - sets the notice to the Svelte text above, with `provider/id`
   - when there is a prompt to resend, emits `Action::Send` with that text, no attachments and the current thinking level, the same way `send` does.
5. **Clearing.** The outage goes away with the notice: dismissing it, a new send, `finished`, and `reset_model` all clear it. Store it next to `notice` so the existing clear points cover it.

## What it looks like

Composer notice banner after a Rooxcode outage, with a fallback model and a prompt to resend. Only the last line is new:

```
 ┌──────────────────────────────────────────────────────────────────────┐
 │ Chat status                                                       ×  │
 │ Rooxcode HTTP 503: the upstream service is unavailable                │
 │ Switch to openrouter/qwen3.7-max and send again                       │
 └──────────────────────────────────────────────────────────────────────┘
 ┌──────────────────────────────────────────┐
 │ Message Hibi…                            │
 │ +                     qwen3.7-max  Off (↑)│
 └──────────────────────────────────────────┘
```

- The link is a ghost text button in the accent colour (`cx.theme().colors.primary`), 14 px text, left aligned. No icon, no `↗`.
- When the failed prompt had attachments, or part of the reply came back, it reads `Switch to openrouter/qwen3.7-max` and doesn't resend.
- After a click, the banner shows `Rooxcode is unavailable, so this session switched to openrouter/qwen3.7-max. Use the model button to change it.` and the model chip shows the new model. If the prompt was resent, the run starts as any send does.
- Any other error shows no link.

## Tests

In `composer.rs`, `#[cfg(test)]`:
- `outage_matches_only_rooxcode_server_errors`: `Rooxcode HTTP 503: x` and `Rooxcode model discovery failed: x` are outages. `Rooxcode HTTP 429: x`, `OpenRouter HTTP 503: x` and `Rooxcode HTTP 5: x` aren't.
- A `#[gpui::test]` that loads a catalog with one `rooxcode` and one `openrouter` model, calls `notice` and `outage(Some("hello"))`, clicks the link by its element id, and checks the model is the OpenRouter one and an `Action::Send` with `hello` was emitted. A second case with `outage(None)` checks no send was emitted.
- Reuse the existing composer test helpers (`draw_composer` and the catalog setup in `choosing_a_model_renders_the_row_without_a_hover_conflict`).

## Done when

- A Rooxcode 5xx or discovery failure offers the first non-Rooxcode model, with the Svelte wording.
- Clicking switches the model, shows the Svelte notice, and resends the prompt only when nothing came back and it had no attachments.
- Other errors show no link.
