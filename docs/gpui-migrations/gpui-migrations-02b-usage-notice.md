# Step 2B: show which Rooxcode limit was reached

Commit message: `feat(desktop): show which Rooxcode limit was reached in GPUI`

Needs: nothing. Build it after 2A, since both change the notice banner. Follow the rules in [gpui-migrations-01.md](gpui-migrations-01.md#rules-for-whoever-implements-a-step).

## What the Svelte app does

`desktop/src/lib/RooxcodeUsageNotice.svelte`:
- On mount it loads `rekaUsage()` (Tauri `reka_usage`, which calls `desktop::reka_usage`).
- The title depends on which windows are at 100 %: `5-hour and weekly limits reached`, `Weekly usage limit reached`, `5-hour usage limit reached`, or `Rooxcode usage limit reached` when usage hasn't loaded or neither is full.
- The refresh time is `now + Retry-After` when the engine gave one. Otherwise it's the latest `dropsAt` of the full windows, kept only when it's in the future and within 7 days. The notice shows `Room again {time}` when there is one.
- `Get more usage` opens https://rooxcode.reka-bytes.my. `x` dismisses.

## What GPUI does today

`desktop/gpui/src/composer.rs`, `notice_text` and `notice_banner`: an account limit always shows the title `Rooxcode account limit reached`, a body from `retry_message(retry)` ("Try again in 12m."), a `×` button, and `Get more usage ↗`. It never loads usage.

## What to build

Files: `desktop/gpui/src/composer.rs`, `desktop/gpui/src/workspace.rs`.

1. **Load usage when the limit arrives.** In the receive loop in `workspace.rs`, on `Update::AccountLimit` for the shown run, also load usage. Reuse the loader in `workspace/account_settings.rs` (`load_account_usage` runs `desktop::reka_usage` on a background thread). Don't write a second loader; if it needs a callback for the composer, split the fetch part out and call it from both places. When the usage arrives, pass the two windows to the composer with a new `composer.limit_usage(five_hours: Option<RekaWindow>, week: Option<RekaWindow>, cx)`. A failed load leaves the defaults.
2. **Title.** A pure function `fn limit_title(five_hours_full: bool, week_full: bool) -> &'static str` returning the four Svelte titles. A window is full when its `percent == 100`.
3. **Refresh time.** A pure function `fn refresh_in(retry: Option<u64>, five_hours: Option<&RekaWindow>, week: Option<&RekaWindow>, now: i64) -> Option<u64>` returning seconds from now, with the Svelte rules: `retry` when it's above 0, else the latest `drops_at` (Unix seconds, `Option<i64>`) of the full windows that is after `now` and no more than 604 800 s ahead. Store `now` when the limit arrives, as Svelte stores `observedAt`.
4. **Body.** Show `Room again in {time}` using the existing `retry_message` formatting for the duration (`3h 20m`, `12m`). This differs from Svelte, which prints a local clock time (`Thu 3:40 PM`): GPUI has no local-time library, and adding one for this line isn't worth it. Say so in the commit body. With no time, show no body line.
5. **Buttons.** Keep `Get more usage`, but drop the `↗` from its label to match Svelte. Keep the dismiss button and its tooltip, but change the tooltip to `Dismiss`.

Leave the "Rooxcode is limiting requests" banner for HTTP 429 notices as it is. It's a different notice.

## What it looks like

The same banner as today, above the composer box. Only the title, the body line and the button label change:

```
 ┌───────────────────────────────────────────────────────────────────────┐
 │ Weekly usage limit reached                                         ×  │
 │ Room again in 2d 4h                                                    │
 │ [Get more usage]                                                       │
 └───────────────────────────────────────────────────────────────────────┘
```

- Title: one of the four Svelte titles. While usage loads, `Rooxcode usage limit reached`.
- Body: `Room again in …` only when a time is known.
- The dismiss `×` and the banner colours stay as they are.

## Tests

In `composer.rs`, `#[cfg(test)]`:
- `limit_title_names_the_full_windows`: all four combinations.
- `refresh_in_prefers_retry_after_then_the_latest_full_window`: retry wins when above 0; otherwise the later `drops_at` of two full windows; a window that isn't full is ignored; a past time and one more than 7 days ahead give `None`.

## Done when

- The account-limit banner names which window is full, once usage loads.
- It shows when there's room again, as a duration.
- With no usage loaded, it shows `Rooxcode usage limit reached` and no time.
