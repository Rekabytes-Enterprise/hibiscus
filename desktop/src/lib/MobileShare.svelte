<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onDestroy } from "svelte";
  import Icon from "./Icon.svelte";
  import { listProviders, post, type Changes } from "./engine";
  import type { Chat } from "./chat";

  type Action = { kind: "prompt"; text: string; mode: "queue" | "steer" } | { kind: "stop" };
  type Pairing = { id: string; code: string };
  let { workspace, title, chat, model, changes, disabled }: {
    workspace: string;
    title: string;
    chat: Chat;
    model: { provider: string; id: string } | null;
    changes: Changes | null;
    disabled: boolean;
  } = $props();

  let pairing = $state<Pairing | null>(null);
  let open = $state(false);
  let starting = $state(false);
  let error = $state("");
  let disposed = false;
  let ticking = false;
  let timer: ReturnType<typeof setInterval> | undefined;
  let codex: boolean | null = null;
  let checked = 0;
  let checking = false;

  // Avoid splitting a surrogate pair at the snapshot size limit.
  const clip = (text: string, size: number) => text.slice(0, size).replace(/[\uD800-\uDBFF]$/, "");

  function snapshot() {
    const diff = changes?.diff;
    return {
      workspace,
      title,
      model: model && { provider: model.provider, id: model.id },
      codex,
      running: chat.running,
      queued: chat.followUp.length + chat.steering.length,
      items: chat.items.slice(-60).map((item) => item.kind === "tool"
        ? { kind: item.kind, name: item.name, running: item.running, error: item.error }
        : item.kind === "notice"
          ? { kind: item.kind, text: item.error ? "The desktop reported an error. Check the shared chat." : clip(item.text, 2000), error: item.error }
          : { kind: item.kind, text: clip(item.text, 8000) }),
      diff: diff ? { text: clip(diff, 64000), truncated: !!changes?.truncated || diff.length > 64000 } : null,
    };
  }

  async function refreshCodex() {
    if (checking || Date.now() - checked < 2000) return;
    checking = true;
    checked = Date.now();
    try {
      const providers = await listProviders();
      codex = providers.find((provider) => provider.id === "openai-codex")?.signedIn ?? false;
    } catch {
      codex = null;
    } finally {
      checking = false;
    }
  }

  async function sync(id: string) {
    if (ticking || pairing?.id !== id) return;
    ticking = true;
    let command: { id: string; action: Action } | null;
    try {
      void refreshCodex();
      command = await invoke("mobile_tick", { id, snapshot: snapshot() });
    } catch {
      await stop();
      return;
    } finally {
      ticking = false;
    }
    if (!command || pairing?.id !== id) return;
    let accepted = false;
    try {
      if (disabled || disposed) return;
      const { action } = command;
      await post(action.kind === "stop" ? { type: "abort" } : {
        type: "prompt",
        message: action.text,
        streamingBehavior: action.mode === "steer" ? "steer" : "followUp",
      }, id);
      accepted = true;
    } finally {
      await invoke("mobile_resolve", { id, command: command.id, accepted });
    }
  }

  async function start() {
    starting = true;
    error = "";
    try {
      await refreshCodex();
      if (disposed || disabled) return;
      const next = await invoke<Pairing>("mobile_start", { snapshot: snapshot() });
      if (disposed || disabled) {
        await invoke("mobile_stop", { id: next.id });
        return;
      }
      pairing = next;
      timer = setInterval(() => void sync(next.id).catch(() => {}), 350);
    } catch (e) {
      error = String(e);
    } finally {
      starting = false;
    }
  }

  async function stop() {
    clearInterval(timer);
    const id = pairing?.id;
    pairing = null;
    if (id) await invoke("mobile_stop", { id });
  }

  onDestroy(() => {
    disposed = true;
    void stop().catch(() => {});
  });
</script>

<div class="mobile-share">
  <button class="iconbtn" class:on={!!pairing} title="Share chat with Hibiscus Android" aria-label="Share chat with Hibiscus Android" aria-expanded={open} onclick={() => (open = !open)}>
    <Icon name="smartphone" />
  </button>
  {#if open}
    <section aria-label="Mobile sharing">
      <strong>Hibiscus Android</strong>
      {#if pairing}
        <p>Enter this one-time code on your Android device. It expires in 10 minutes.</p>
        <code>{pairing.code}</code>
        <button class="link" onclick={() => void stop().catch((e) => (error = String(e)))}>Stop sharing</button>
      {:else}
        <p>Share this chat, its tool activity and workspace diff with one Android device over USB.</p>
        <button class="link" disabled={starting || disabled} onclick={start}>Start sharing</button>
      {/if}
      {#if error}<p role="alert">{error}</p>{/if}
    </section>
  {/if}
</div>

<style>
  .mobile-share { position: relative; }
  section {
    position: absolute;
    z-index: 20;
    top: calc(100% + 8px);
    right: 0;
    display: grid;
    gap: 10px;
    width: 254px;
    padding: 14px;
    background: var(--surface, #252321);
    color: var(--text, #f4eeef);
    border: 1px solid var(--line, #4b4145);
    border-radius: 10px;
    box-shadow: 0 8px 30px #0005;
  }
  p { margin: 0; font-size: 13px; line-height: 1.45; }
  code { font-size: 16px; font-weight: 700; user-select: all; }
  button.link { justify-self: start; }
</style>
