# Hibiscus Android companion proposal

**Status:** Android development MVP, with the companion proposal below.

## Run the MVP locally

The Android app uses Expo SDK 58. Install Android Studio's SDK and JDK,
and connect one emulator or a trusted USB-debugging Android device. Check
that `adb devices` shows it as `device`.

From the Hibiscus checkout, start Desktop from source in one terminal:

```sh
cd desktop
npm ci
npm run tauri dev
```

In a second terminal, from the Hibiscus checkout, build and install the
bundled Android app. This local test APK includes its JavaScript bundle.

```sh
cd mobile
npm ci
npx expo prebuild --platform android --no-install
cd android
./gradlew :app:assembleRelease
adb install -r app/build/outputs/apk/release/app-release.apk
adb reverse tcp:18473 tcp:18473
```

Use Android Studio's JDK for `JAVA_HOME` and its SDK for `ANDROID_HOME`.
On an Apple Silicon Mac with the default Android Studio installation,
these are typically:

```sh
export JAVA_HOME="/Applications/Android Studio.app/Contents/jbr/Contents/Home"
export ANDROID_HOME="$HOME/Library/Android/sdk"
export PATH="$ANDROID_HOME/platform-tools:$PATH"
```

1. On desktop, open an existing Chat session. To test Codex, sign in to
   Codex in Desktop settings and select a Codex model in the chat.
2. Click the phone icon in the chat title bar and choose **Start sharing**.
3. Open **Hibiscus** on Android and enter the one-time code. Check that
   the chat, selected model, and **Codex · Connected on desktop** appear.
4. Send a message from Android. Check that it appears once on both devices,
   and that the reply appears on both. Open **Changes** to review the diff.
5. Click **Stop sharing** on desktop. Android should show that it disconnected.

| Works in this MVP | Planned after the MVP |
| --- | --- |
| Pair with the desktop's open chat using one expiring code. | Select from a list of shared workspaces and sessions, and scan a QR code. |
| See the current model and whether Hibiscus Desktop has a Codex sign-in. | Pair wirelessly with a verified encrypted connection. |
| Send a prompt, queue or steer a follow-up, stop a run, and view replies, tool statuses, and the workspace diff. | Answer structured questions and use Canvas on mobile. |

The desktop listener binds to loopback. The Android app connects to loopback
through ADB. Sharing ends when you stop it or switch chats on desktop. Pairing
grants access to the selected chat and its workspace diff. The phone stores
a companion token in Android secure storage. Codex and other provider
credentials stay on the desktop.

To verify reconnect, close and reopen Android while Hibi is working. The
app reloads the chat and looks up the last action's receipt. If delivery is
unconfirmed, use **Retry delivery** to retry the same action ID while the share
is still active.

The first mobile app lets you continue a Hibiscus coding session from Android. You can open a chat, send a follow-up, watch Hibi work, and review the resulting diff. Hibiscus on your computer still owns the workspace, tools, model connections, and session history.

## Next companion milestone

| Screen | What it does |
| --- | --- |
| **Connect** | Pair with a computer using a short-lived code or QR. Show the host name and connection state. |
| **Sessions** | List the shared Chat sessions by workspace. Show which are working or waiting for an answer. |
| **Chat** | Stream replies and tool activity. Send a message, answer an inline question, or stop a run. While a run is active, default to **Queue** and offer **Steer** from the composer menu. |
| **Changes** | Review the files and diff reported by the host. Show the workspace and the shell used for command results so Windows and WSL activity are easy to tell apart. |

Start with existing Chat sessions on one paired computer. Attachments, notifications, Canvas, and access away from the local network can follow after the core session flow is verified.

## App and host

Build the Android app with React Native, TypeScript, and Expo under `mobile/` in the Hibiscus repo. Use an Android emulator for development and a real Android phone for the pairing and reconnect tests. [React Native setup guide](https://reactnative.dev/docs/environment-setup?platform=android)

Desktop currently communicates with the native engine through an [in-process connection](../native-runtime.md#implementation-and-verification). The companion needs an opt-in host service that manages access to that engine. For the first version, the computer and its companion service must stay on. The phone can disconnect while the engine continues working.

```mermaid
flowchart LR
    A["Android companion"] <-->|"Pair, send, subscribe"| B["Companion service on the computer"]
    B <--> C["Existing Hibiscus engine"]
    C --> D["Workspace, shell, and Git"]
    C <--> E["Model provider"]
```

## Connection and recovery

- Use a private connection with a trusted encrypted endpoint. Verify how the phone trusts the host's identity in the pairing prototype. [Android network security configuration](https://developer.android.com/privacy-and-security/security-config)
- The host owner starts pairing and chooses which workspaces the device can access. Pairing codes are single-use and short-lived. Store the resulting credential in Android's secure storage and let the host revoke devices.
- Expose session reads, prompt submission, queue or steer, question answers, cancellation, and diff reads for shared workspaces. Keep provider credentials on the host and route tool execution through the existing engine.
- Treat the host as the source of truth. When the phone opens a session, load its recent messages and run state, then subscribe to ordered events. On reconnect, resume from the last event or refresh the session if those events are unavailable.
- Give each send a client-generated ID so the host can recognize a retry after a lost acknowledgement. Keep an unconfirmed draft available on the phone and never create a second run because the connection dropped.

## Build order

1. Draft the four screens and wire them to fixture data on Android.
2. Prove a paired, encrypted connection from a real phone to one desktop host. Verify that revoking the device cuts off access.
3. Connect one shared Chat session to the live engine. Add streaming, Queue, Steer, inline questions, Stop, and the diff.
4. Test disconnects during a run, a lost send acknowledgement, access from an unpaired device, and reopening the app after a run finishes.

The first milestone is to open an existing session on Android, queue a follow-up, lock the phone, and see the completed reply and diff after reopening the app. The host should record that follow-up once.
