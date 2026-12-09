# Phase 4: connectors (ElevenLabs)

Canvas (phase 6) uses ElevenLabs for text to speech, so this comes first.

| Feature | Svelte desktop | To do in GPUI |
|---|---|---|
| Connectors page | `Connectors.svelte` in Settings | A Connectors section in Settings |
| ElevenLabs sign-in | Browser sign-in with paste fallback and cancel, or an API key (`elevenlabs_sign_in`, `elevenlabs_sign_in_paste`, `elevenlabs_sign_in_cancel`, `elevenlabs_connect`, `elevenlabs_disconnect`, `elevenlabs_status`) | The same flows, as the ChatGPT sign-in works in `providers.rs` |
| Voices and models | `elevenlabs_voices`, `elevenlabs_models` | Lists to pick from, used by phase 6 |
| Speak | `elevenlabs_speak` makes the audio | Wire it up so phase 6 can call it |

## Done when

- You can connect and disconnect ElevenLabs from GPUI Settings.
- Voices load once connected.
