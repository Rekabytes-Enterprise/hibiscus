# Hibiscus agent instructions

These instructions apply when working in this repository.

## Project memory

Read `.agents/memory/memories.md` and `.agents/memory/lesson.md` at session
start. `lesson.md` holds mistakes already made here and the rule that prevents
each one; follow those rules instead of repeating the mistake. When work
produces a durable lesson, decision or fact, rewrite the relevant entry in
`memories.md` — don't append "update:" bullets. Add a newly repeated mistake to
`lesson.md` in the same shape: what went wrong, then the rule.

## Project rules

- Hibiscus is a standalone Rust coding agent. The owner approved replacing the Pi SDK and runtime on 2026-10-29. Hibiscus owns providers, tools, authentication, sessions and the agent loop. Never restore a Pi/Node dependency or silently read Pi credentials.
- The local UI adapter uses bounded JSONL over an in-process Unix socket. Keep typed provider/session/tool data behind that adapter. Correlate responses by ID; prompt acceptance is not completion. Wait for run settlement after all tool calls and queued messages finish. Never execute tool calls from an incomplete provider stream.
- Make targeted changes and add regression tests for bugs when feasible. Never claim tests passed without running them; record missing tooling and other verification blockers explicitly.
- Do not put credentials, private session transcripts, or user-specific paths in committed records.
- Write release notes as a new file in `changes/` (see `changes/README.md`), never in `CHANGELOG.md`. The version bump moves them there.

## Working rules — lessons from past mistakes

Distilled from the Traps in `.agents/memory/memories.md`; follow these so the
same misses don't repeat.

- Diagnose before prescribing. Before a fix, confirm WHICH view/list the owner
  is looking at and WHICH property/axis the complaint is about. One clarifying
  question is cheaper than a wrong round of fixes.
- If the owner says the running app still looks wrong, believe them. Re-verify
  my own assumptions against code and build state; never argue the observation
  is stale.
- Scope stays in the owner's words. Don't import tools, conventions or file
  locations the owner didn't name in this conversation; ambiguity gets a
  question, not an assumption.
- When changing UI for a concept, change EVERY renderer of that concept (the
  same data often appears in several lists).
- Don't create entities inside render-run callbacks (e.g. Popover `.content()`);
  drive open/state from the view. Prefer explicit px sizes in fixed centred
  boxes over padding + percentages in gpui.
- When a term is ambiguous mid-frustration ("the dot"), confirm the referent
  in one line before coding.
- Never present an unverified cause as diagnosed. Reproduce or trace it, or
  label it a hypothesis. Fix the exact symptom reported; do not extend into
  lifecycle paths the owner did not name.
- For UI bugs, observe the painting path before and after a fix; a test or
  observation must fail before and pass after. Two fixes without a reproducing
  observation means stop and re-diagnose.
- A finished-message payload that replaces streamed text must filter by block
  type; reasoning blocks carry a `text` field too and leak into the reply
  otherwise. For intermittent UI symptoms, capture two lifecycle moments: the
  transition that flips the symptom names the path.
