# Phase 4: connectors (ElevenLabs)

Canvas (phase 6) uses ElevenLabs for text to speech, so this comes first.

| Feature | Svelte desktop | To do in GPUI |
|---|---|---|
| Connectors page | `Connectors.svelte` in Settings | A Connectors section in Settings |
| ElevenLabs sign-in | Browser sign-in with paste fallback and cancel, or an API key (`elevenlabs_sign_in`, `elevenlabs_sign_in_paste`, `elevenlabs_sign_in_cancel`, `elevenlabs_connect`, `elevenlabs_disconnect`, `elevenlabs_status`) | The same flows, as the ChatGPT sign-in works in `providers.rs` |
| Voices and models | `elevenlabs_voices`, `elevenlabs_models` | Lists to pick from, used by phase 6 |
| Speak | `elevenlabs_speak` makes the audio | Wire it up so phase 6 can call it |

## What it looks like

A Connectors section in Settings, laid out like the Providers list GPUI already has.

Not connected:
```
 Connectors
 Services the canvas uses to make audio, images and video. Sign-ins and keys
 are stored in Hibiscus's private files and sent only to that service.
 ┌──────────────────────────────────────────────────────────────────────┐
 │ [mic] ElevenLabs · Text to speech     Not connected  [Sign in with ElevenLabs] │
 │ Have an API key? Use an API key instead                               │
 └──────────────────────────────────────────────────────────────────────┘
```

Waiting for the browser sign-in:
```
 │ [mic] ElevenLabs · Text to speech     Not connected                   │
 │ Waiting for the browser. Approve Hibiscus on the ElevenLabs page there. │
 │ [ If the browser can't reach Hibiscus, paste the URL it ended on     ] │
 │ Open the sign-in page again                     [Cancel] [Use URL]    │
```
After `Use URL` the line reads `Finishing sign-in…` and the field is disabled.

Using an API key:
```
 │ [ Paste the ElevenLabs API key                         ] (password)   │
 │ Create one at elevenlabs.io/app/settings/api-keys. It needs text to    │
 │ speech and voices access.                     [Cancel] [Connect]       │
```
`Connect` reads `Checking…` while it checks.

Connected:
```
 │ [mic] ElevenLabs · Text to speech   Signed in             [Disconnect] │
```
With a key it says `Connected with an API key`. The status is green when connected, grey when not. Errors show in red under the box.

Voices, models and Speak have no screen of their own in this phase. Phase 6 shows them on the Text to speech card.

## Done when

- You can connect and disconnect ElevenLabs from GPUI Settings.
- Voices load once connected.
