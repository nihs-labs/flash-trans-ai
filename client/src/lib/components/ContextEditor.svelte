<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Input box + counter + quick presets + recent list of the translation context,
  // shared by the Translate page panel (`debounce`: the page saves while typing,
  // SPEC-004 AC-004-07..09) and the popup on the frame (`commit`: saves only on
  // Enter / Save / focus loss, SPEC-038 AC-038-40..50).
  import { tick, type Snippet } from "svelte";
  import { clampContext, codePoints, type Preset } from "$lib/translation-context";

  let {
    text = $bindable(""),
    recent = [],
    presets = [],
    mode = "debounce",
    id = "ctx-input",
    counterId = "ctx-count",
    labelledby,
    header,
    notice,
    oninput,
    onpick,
    oncommit,
    oncancel,
    ontruncate,
  }: {
    text?: string;
    recent?: string[];
    presets?: Preset[];
    mode?: "debounce" | "commit";
    id?: string;
    /** `id` of the counter the consumer renders in `header` (for `aria-describedby`). */
    counterId?: string;
    labelledby?: string;
    /** Receives the current number of code points. */
    header?: Snippet<[number]>;
    /** Shown between the box and the presets. */
    notice?: Snippet;
    oninput?: () => void;
    /** A preset or a recent entry replaced the text. */
    onpick?: (text: string) => void;
    /** `commit` mode: Enter (not Shift+Enter, not while composing). */
    oncommit?: () => void;
    /** `commit` mode: Esc (not while composing). */
    oncancel?: () => void;
    /** `commit` mode: the text was cut to the limit. */
    ontruncate?: () => void;
  } = $props();

  let box = $state<HTMLTextAreaElement | null>(null);
  let composing = $state(false);
  /** WebKit sends `compositionend` before the `keydown` of the Enter / Esc that ended it. */
  let justEnded = false;
  let recentOpen = $state(false);
  const count = $derived(codePoints(text));
  const commit = $derived(mode === "commit");

  /** Focus the box with the caret after the last character (AC-038-31, 50). */
  export async function focusEnd() {
    await tick();
    if (!box) return;
    box.focus();
    const n = box.value.length;
    box.setSelectionRange(n, n);
  }

  function handleInput() {
    if (commit) {
      const c = clampContext(text);
      if (c.cut) {
        text = c.text;
        ontruncate?.();
      }
    }
    oninput?.();
  }

  function handleKey(e: KeyboardEvent) {
    if (!commit) return;
    // The IME uses Enter / Esc to finish or drop its own composition (AC-038-43, 46).
    if (composing || justEnded || e.isComposing || e.keyCode === 229) return;
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      oncommit?.();
    } else if (e.key === "Escape") {
      e.preventDefault();
      oncancel?.();
    }
  }

  function use(t: string) {
    text = t;
    recentOpen = false;
    onpick?.(t);
    void focusEnd();
  }
</script>

<div class="editor" data-mode={mode}>
  {@render header?.(count)}
  <textarea
    {id}
    bind:this={box}
    rows="3"
    bind:value={text}
    oninput={handleInput}
    onkeydown={handleKey}
    oncompositionstart={() => (composing = true)}
    oncompositionend={() => {
      composing = false;
      justEnded = true;
      setTimeout(() => (justEnded = false), 0); // only the very next keydown
    }}
    aria-describedby={counterId}
    aria-labelledby={labelledby}
    placeholder={t("context_editor.example_this_is_the_design")}></textarea>
  {@render notice?.()}
  <div class="chips">
    {#each presets as p (p.id)}
      <button class="chip" type="button" onclick={() => use(p.text)}>{p.label}</button>
    {/each}
  </div>
  {#if recent.length}
    {#if commit}
      <button
        class="recent-toggle"
        type="button"
        aria-expanded={recentOpen}
        aria-controls="{id}-recent"
        onclick={() => (recentOpen = !recentOpen)}
      >
        {t("context_editor.recent", { count: recent.length })}
      </button>
      {#if recentOpen}
        <ul id="{id}-recent" class="recent">
          {#each recent as r (r)}
            <li><button type="button" onclick={() => use(r)}>{r}</button></li>
          {/each}
        </ul>
      {/if}
    {:else}
      <details>
        <summary>{t("context_editor.recent_contexts", { count: recent.length })}</summary>
        <ul class="recent">
          {#each recent as r (r)}
            <li><button type="button" onclick={() => use(r)}>{r}</button></li>
          {/each}
        </ul>
      </details>
    {/if}
  {/if}
</div>

<style>
  .editor {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-height: 0;
  }
  textarea {
    font: inherit;
    font-size: 14px;
    resize: vertical;
    min-height: 64px;
    padding: 9px 11px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--line-2);
    background: var(--surface);
    color: var(--ink);
  }
  [data-mode="commit"] textarea {
    resize: none;
    min-height: 0;
    flex: 1;
  }
  textarea:focus {
    outline: 2px solid var(--focus);
    outline-offset: 1px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .chip {
    font: inherit;
    font-size: 12.5px;
    padding: 4px 10px;
    border-radius: 999px;
    border: 1px solid var(--line-2);
    background: var(--surface-2);
    color: var(--ink-2);
    cursor: pointer;
  }
  .chip:hover {
    border-color: var(--amber);
  }
  .chip:focus-visible,
  .recent-toggle:focus-visible,
  .recent button:focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 1px;
  }
  details summary,
  .recent-toggle {
    font-size: 12.5px;
    color: var(--muted);
    cursor: pointer;
  }
  .recent-toggle {
    font: inherit;
    font-size: 12.5px;
    align-self: flex-start;
    background: none;
    border: 0;
    padding: 0;
  }
  .recent {
    list-style: none;
    margin: 6px 0 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 90px;
    overflow-y: auto;
  }
  .recent button {
    font: inherit;
    font-size: 13px;
    text-align: left;
    width: 100%;
    background: none;
    border: 0;
    padding: 4px 6px;
    border-radius: var(--radius-sm);
    color: var(--ink-2);
    cursor: pointer;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .recent button:hover {
    background: var(--surface-2);
  }
</style>
