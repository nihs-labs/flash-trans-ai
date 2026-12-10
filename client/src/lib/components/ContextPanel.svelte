<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // AC-004-07, 08, 09: user context for the translator, presets, recent list.
  // SPEC-038: stays in sync with the popup on the frame (`context://changed`) and
  // takes "does the model use a context" from the backend (AC-038-62..64, 67).
  import { onDestroy, onMount } from "svelte";
  import type { UnlistenFn } from "@tauri-apps/api/event";
  import Icon from "$lib/icons/Icon.svelte";
  import ContextEditor from "./ContextEditor.svelte";
  import GlossaryDialog from "./GlossaryDialog.svelte";
  import {
    CONTEXT_DEBOUNCE_MS,
    CONTEXT_MAX,
    contextApi,
    REASON_TEXT,
    type ContextReason,
    type Preset,
  } from "$lib/translation-context";

  let {
    /** Bumped by the page when the context box must take the focus (AC-038-93). */
    focusSignal = 0,
  }: { focusSignal?: number } = $props();

  let text = $state("");
  let recent = $state<string[]>([]);
  let presets = $state<Preset[]>([]);
  let supported = $state(true);
  let reason = $state<ContextReason | null>(null);
  let saved = $state(false);
  let error = $state<string | null>(null);
  let glossaryOpen = $state(false);
  let focused = $state(false);
  /** A `context://changed` arrived while typing: read it once focus leaves (AC-038-63). */
  let missed = false;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let editor: { focusEnd: () => Promise<void> } | undefined;
  const unlisten: UnlistenFn[] = [];
  let destroyed = false;

  async function reload() {
    try {
      const c = await contextApi.get();
      text = c.text;
      recent = c.recent;
    } catch {
      /* keep what is shown */
    }
  }

  onMount(async () => {
    const [c, p, s] = await Promise.allSettled([
      contextApi.get(),
      contextApi.presets(),
      contextApi.support(),
    ]);
    if (c.status === "fulfilled") {
      text = c.value.text;
      recent = c.value.recent;
    }
    if (p.status === "fulfilled") presets = p.value;
    if (s.status === "fulfilled") {
      supported = s.value.supported;
      reason = s.value.reason;
    }
    const subs = await Promise.allSettled([
      contextApi.onChanged((ev) => {
        supported = ev.supported;
        reason = ev.reason;
        // AC-038-63: never overwrite what the user is typing or is about to save.
        if (!focused && !timer)
          void reload(); // AC-038-62
        else missed = true;
      }),
    ]);
    for (const r of subs) if (r.status === "fulfilled") unlisten.push(r.value);
    if (destroyed) unlisten.splice(0).forEach((u) => u());
  });
  onDestroy(() => {
    destroyed = true;
    if (timer) clearTimeout(timer);
    unlisten.splice(0).forEach((u) => u());
  });

  $effect(() => {
    if (focusSignal > 0) void editor?.focusEnd(); // AC-038-93
  });

  function schedule() {
    saved = false;
    if (timer) clearTimeout(timer);
    timer = setTimeout(save, CONTEXT_DEBOUNCE_MS);
  }

  async function save() {
    timer = null;
    if ([...text].length > CONTEXT_MAX) return;
    try {
      const s = await contextApi.set(text);
      recent = s.recent;
      saved = true;
      error = null;
    } catch (e) {
      error = String(e);
    }
  }
</script>

<section
  class="card ctx"
  data-testid="context-panel"
  onfocusin={() => (focused = true)}
  onfocusout={() => {
    focused = false;
    // Typing is over and nothing is waiting to be saved: catch up with the other window.
    if (missed && !timer) {
      missed = false;
      void reload();
    }
  }}
>
  <ContextEditor
    bind:this={editor}
    bind:text
    {recent}
    {presets}
    mode="debounce"
    oninput={schedule}
    onpick={schedule}
  >
    {#snippet header(n)}
      <header>
        <label for="ctx-input"><Icon name="note" size={16} />{t("context_panel.translation_context")}</label>
        <span class="count" class:over={n > CONTEXT_MAX} id="ctx-count" data-testid="context-count">
          {n}/{CONTEXT_MAX}
        </span>
      </header>
    {/snippet}
    {#snippet notice()}
      {#if !supported}
        <p class="hint warn" data-testid="context-unsupported">
          {#if reason === "model" || reason === null}
            {t("context_panel.the_current_translation_model_translategemma")}
          {:else}
            {REASON_TEXT[reason]}
          {/if}
        </p>
      {/if}
    {/snippet}
  </ContextEditor>
  <footer>
    <span class="hint" aria-live="polite">
      {#if error}<span class="err">{error}</span>{:else if saved}{t(
          "context_panel.saved_stored_only_on_this",
        )}{/if}
    </span>
    <button class="btn" type="button" onclick={() => (glossaryOpen = true)}>
      <Icon name="book" size={15} />{t("context_panel.glossary")}
    </button>
  </footer>
</section>

{#if glossaryOpen}
  <GlossaryDialog {supported} onclose={() => (glossaryOpen = false)} />
{/if}

<style>
  .ctx {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 16px 18px;
  }
  header,
  footer {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  label {
    display: flex;
    gap: 7px;
    align-items: center;
    font-weight: 600;
  }
  .count {
    font-size: 12px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .over {
    color: var(--rose-ink);
    font-weight: 700;
  }
  .hint {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
  }
  .warn {
    color: var(--amber-ink);
  }
  .err {
    color: var(--rose-ink);
  }
</style>
