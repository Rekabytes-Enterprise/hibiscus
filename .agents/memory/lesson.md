# Lessons

Mistakes made in this project and the rule that prevents each one. Read this at
session start alongside `memories.md`. Before repeating a pattern listed here,
stop and follow the rule instead. When a new mistake happens, add it here in the
same shape: what went wrong, then the rule.

## 1. Scripted edits hit more than the block you mean

A global string replace during a scripted multi-edit rewrote the composer's
Enter and Shift-Enter key bindings along with the intended key-context string,
so sending a message only worked while a suggestion was showing. The test suite
passed because every test covered the new feature and none covered the old path.

Rule: scope replacements to the intended block, never a bare shared string.
After any scripted edit, re-read the changed regions. Add a test for the path
you did NOT intend to change.

## 2. Verify the mechanism before claiming it

Said the desktop never reloads the chat after compaction. It does: `finish()`
replaces the preview. The real problem was presentation, the summary rendered as
a You bubble with the retained tail below it. The claim was only corrected after
tracing the code.

Rule: before prescribing a fix, read the code path that actually runs and
confirm which part is broken. One traced fact beats a plausible story. This is
the same miss as "diagnose before prescribing" in `memories.md`; it recurred.

## 3. Draw the state at the moment of the action

Asked for a compaction mockup, drew a collapsible card with a triangle and a
label for the retained tail, then still drew future turns below the summary.
Both read as leftover conversation and confused the owner twice. What was
wanted: the summary block and nothing else below until a new turn is sent.

Rule: a mockup shows exactly what the screen holds right after the action. Add
no chrome the owner did not ask for: no cards, collapse arrows, or labels. When
the owner says "only X", draw only X.

## 4. Read the reference's visible behavior, not just its data flow

Argued for keeping the compacted tail visible because the model might reference
it. The deciding fact was Claude Code's documented behavior: scrolling up stops
at the "Conversation compacted" row. Neither Claude Code nor OpenCode clears the
chat or opens a new one on compaction.

Rule: for parity work, find what the reference SHOWS, not only what it stores.
That settles design arguments faster than reasoning from first principles.

## 5. Probe empirically before reading more source

Spent many turns reading GPUI source to guess why Tab misbehaved. One test that
dispatched a real keystroke answered it at once, and a second probe proved the
textarea consumes Tab itself.

Rule: when behavior is unclear, write the smallest test or probe that observes
it. Prefer one measurement over several source reads.

## 6. Compaction, engine facts

`agent.rs compact()` archives the original to
`~/.hibiscus/archives/<id>-<unique>.jsonl`, replaces the session with one USER
message `Previous conversation summary:\n{summary}` plus a verbatim tail of
about an eighth of the chunk budget, and returns `{summary, tokensBefore}`.
Auto-compaction at 80% of the window emits `compaction_start` and
`compaction_end`, which the desktop ignores. The desktop reloads the preview in
`finish()`; the gap is presentation, not a missing reload.

Agreed UI: the visible chat is replaced by the compaction block, a divider, one
line saying what happened, and the summary as plain text. Nothing below until a
new turn is sent. The retained tail stays in model context but is never drawn.
This needs an engine boundary marker so the UI can tell retained tail from new
turns after a reload.

## 7. gpui test harness

Needs `gpui-pre` feature `test-support` as a dev-dependency, `gpui_kit::init(cx)`
for the theme, and a real view entity drawn with
`cx.draw(..., |_, _| entity.into_any_element())`. A bare element panics in
`current_view()`. `Keystroke::parse` takes `&'static str`. A bound key is
consumed even when no view handles its action, so never bind a key globally just
to handle it sometimes.

## 8. gpui keys and elements

An ancestor binding cannot take up/down from the input's cursor bindings; narrow
a suggestion list by typing a longer prefix instead of adding arrow navigation.
A Popover trigger must implement `Selectable`, so a plain div cannot be one.
`overflow_y_scroll` lives on `StatefulInteractiveElement`: set `.id()` first, and
the result is `Stateful<Div>`, not `Div`. Action bindings resolve before any
`on_key_down` listener. To override a widget's key only sometimes, use a more
specific binding with a context predicate (`HibiComposer && command_suggested`)
and set that flag in the view's `key_context` while it applies; the forms
`Input && flag` and `Parent > Input && flag` did not match.

## 9. Find every renderer of a concept before calling it fixed

Told that clicking "thinking" stopped the response, fixed the composer's
model/effort trigger, and reported it done. The activity row ("Hibi ✿ Thinking…")
was a second, separate stop control with its own "Stop response" tooltip, so the
complaint survived. The owner had to report it again.

Rule: when a behavior is wrong, grep for every place it is implemented (here:
every `Action::Stop` emitter and every "Stop response" tooltip) and fix or
deliberately keep each one. This is the "change EVERY renderer" rule in
`memories.md`, repeated.

## 10. Do not add hover styles to gpui-component controls

Added `.hover(...)` to a gpui-component `Button` for the model picker rows. The
Button sets its own hover style internally, and gpui debug-asserts "hover style
already set". The panic happens during render, so the whole app process exited
when the picker re-rendered after a click; it looked like "clicking a model
closes the app".

Rule: gpui-component controls own their hover/focus styles. To customise hover,
use a plain div row with your own hover/selected/focus, or the control's own
API. A debug assert in a render path kills the process, so treat render-path
panics as crashes, not glitches. Reproduce with a test that renders after the
state change, not by clicking around.

## 11. A carried-over summary states the destination, not the diff

Project memory said the app uses GPUI Kit 0.13.0 / gpui-pre 0.3.16. It did not
say HEAD was still on gpui 0.2.2, or that the backend swap is entirely
uncommitted, so a settled version number stood in for the riskiest change in
the branch.

Rule: when a summary or memory names a version, check `git diff HEAD` on the
manifest before characterising the work. Record what a change came FROM, not
only where it landed.

## 12. Work the open items in a summary, not the closed ones

Given a continuation summary with a long unresolved list, worked through it
start to finish. The owner interrupted twice for doing more checks. Two items
were already retracted inside the summary itself (rfd path dependency, dev.sh
submodule check) and another was settled by its own caveat, yet each cost calls.

Rule: re-verify a summary claim only when the answer changes a decision. When
the owner repeats the same objection, stop investigating and report what is
verified, what is open, and what is left to edit.

## 13. Never cite commit, PR or issue numbers from recall

Asked which Kit changes affect the app, I produced a table of plausible
`component: Title (#NNNN)` rows. Several numbers did not exist in the range and
others carried the wrong title: #4324 is `text: Draw sup and sub smaller and off
the baseline`, not a tooltip fix, and the "html5ever inline HTML sanitization"
commit I warned about is not in the 99-commit range at all. The real list was
already saved on disk as JSON.

Rule: read the saved compare/log output before naming any commit. An identifier
invented here looks more authoritative than a hedge and sends the owner hunting
for a change that does not exist.

## 11. gpui scrollbars: three traps that look like one bug

Tables all scrolled together, the thumb appeared frozen, and hover showed no
track. Three separate causes: (1) gpui-component `Scrollable` keys its handle by
the call site's code location, so every box built from one helper line shares one
scroll position — give each box its own id/handle; (2) a scrollbar added as a
child of the scrolling content scrolls away with it — put the overlay on a
wrapper that does not scroll; (3) the default `ScrollbarMode` is `Scrolling`
(show mid-scroll, fade after idle), not hover — set `ScrollbarMode::Hover`
explicitly if hover should reveal it. Also `lock_scroll_axis()` stops a
single-axis container remapping the other axis' wheel delta.

## 12. Never present an invented cause as a diagnosis

The owner reported "thinking shows without clicking". I could not reproduce it,
so I invented a mechanism (queued/steered runs inheriting an open panel) because
it fit a reset I had already written, shipped that reset, and explained it as
"the leak path". The owner had never mentioned queued or steered prompts. The
explanation was fiction presented as fact, and the change was outside the
reported topic.

Rule: restate the owner's exact symptom in one line before touching code. A
cause must be reproduced or traced; otherwise label it a hypothesis or stay
silent about cause. Every change must address the stated symptom; lifecycle
paths the owner did not name are out of scope. When the owner challenges an
explanation, re-read their words first — the answer is usually already there.

## 13. A UI bug needs an observed render path, not a code reading

Session data was correct (thinking stored as separate blocks) and the visibility
gate existed in code, yet reasoning prose still painted ungated. I declared two
fixes done without ever observing which element paints the symptom. Correct
data plus a present gate plus a visible symptom means my model of the render
path is wrong.

Rule: for UI bugs, identify the painting path (temporary marker, log, or the
owner's screenshot detail) before and after a fix. Require an observation that
fails before the fix and passes after. Two consecutive fixes with no reproducing
observation is a stop signal, not a reason to try a third guess.

## 14. Finished payloads replace streamed text and bypass its gates

The thinking leak was not the visibility gate at all: `message_text` joined the
`text` field of every block, thinking blocks included, and `finish_assistant`
pushed that joined string as ordinary reply text when the message ended. The
symptom appeared exactly at the phase change from Thinking to Running command,
which is what two screenshots at different phases revealed.

Rule: when a finished payload replaces streamed content, filter by block type;
reasoning blocks carry a `text` field too. And when a UI symptom is intermittent,
capture it at two different lifecycle moments — the transition that flips it
names the code path faster than reading the gate ever will.
