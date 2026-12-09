# Phase 6: Canvas

This is the largest phase. `Canvas.svelte` is 760 lines and `board.svelte.ts` holds the board state. It needs phase 4 (ElevenLabs) and the model picker from phase 1.

| Feature | Svelte desktop | To do in GPUI |
|---|---|---|
| Canvas sessions | Sessions are `chat` or `canvas`. Canvas sessions open on the Canvas page (`App.svelte`, `sessionKind`) | Create and open canvas sessions, and switch between their canvas and conversation |
| Board | Cards you can move, joined to a parent card; saved per session (`canvas_store`, `canvas_load`) | A board view with the same cards, saved through the same calls |
| Card kinds | Video, image, speech, frames, storyboard, preview, questions | Each kind as its own view |
| Engine events | `storyboard`, `video_preview`, `analyze_video` and `text_to_speech` open or fill cards (`canvasEvent`) | Handle the same events in canvas sessions only |
| References and styles | `canvas_read_reference`, `canvas_save_reference`, `canvas_styles` | The same, with pickers for reference files |
| Preview | `canvas_preview`, the HyperFrames preview server | Show the preview card. Use the phase 5 pane if it can show a page |
| Video engine | Download engine button, `video_engine_status`, `video_engine_install` | The same button and progress |

## Done when

- A video can be made from start to finish in GPUI: script, voice, storyboard, preview and render.
- After phase 6, the Svelte desktop app has nothing GPUI lacks, and the plan to retire it can start.
