<!-- Popup to edit the translation context from the frame (SPEC-038 AC-038-30..54).
     Window: `region-context-popup`, created when opened and destroyed after it closes.
     Saves only on Enter / "Lưu" / focus loss; Esc / "Huỷ" drop the change. -->
<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { onDestroy, onMount } from "svelte";
  import type { UnlistenFn } from "@tauri-apps/api/event";
  import ContextEditor from "$lib/components/ContextEditor.svelte";
  import { bindUserColors } from "$lib/design/user-colors";
  import { settings } from "$lib/settings.svelte";
  import { CONTEXT_MAX, contextApi, type Preset } from "$lib/translation-context";

  /** "Đã cắt còn 500 ký tự" stays this long (AC-038-49). */
  const TRUNCATED_MS = 3000;

  let text = $state("");
  /** The saved context the box started from (what "unchanged" is compared with). */
  let saved = $state("");
  let recent = $state<string[]>([]);
  let presets = $state<Preset[]>([]);
  let error = $state(false);
  let truncated = $state(false);
  let busy = false;
  /** A save-and-close request that arrived while a save was running (AC-038-44). */
  let pendingFlush = false;
  let editor: { focusEnd: () => Promise<void> } | undefined;
  let root: HTMLDivElement | undefined;
  let truncTimer: ReturnType<typeof setTimeout> | null = null;
  const unlisten: UnlistenFn[] = [];
  let destroyed = false;

  function onTruncate() {
    truncated = true;
    if (truncTimer) clearTimeout(truncTimer);
    truncTimer = setTimeout(() => {
      truncated = false;
      truncTimer = null;
    }, TRUNCATED_MS);
  }

  /** Enter / "Lưu": save when changed, then close; on failure stay open (AC-038-42, 47, 52).
   * If a save-and-close request came in meanwhile and this save failed, the text goes
   * to Rust as a draft instead of being lost (AC-038-44, 53). */
  async function commit() {
    if (busy) return;
    busy = true;
    const t = text.trim();
    try {
      if (t !== saved) await contextApi.set(t);
      error = false;
      pendingFlush = false; // closing already: a late save-and-close request has nothing left to do
      await contextApi.closePopup();
    } catch {
      error = true; // fixed text: no path, no raw error (AC-038-52)
      if (pendingFlush) {
        pendingFlush = false;
        await contextApi.closePopup(t).catch(() => {});
      }
    } finally {
      busy = false;
    }
    if (pendingFlush) {
      pendingFlush = false;
      void flush();
    }
  }

  /** Esc / "Huỷ": nothing is saved (AC-038-45). */
  async function cancel() {
    if (busy) return;
    busy = true;
    try {
      await contextApi.closePopup();
    } catch {
      /* the window is closing anyway */
    } finally {
      busy = false;
    }
  }

  /** Focus lost / region changed / shortcut: save like Enter, but close even on failure —
   * Rust then keeps the text as a draft and flags the button (AC-038-44, 53, 54).
   * Asked while a save runs: done right after it, never dropped. */
  async function flush() {
    if (busy) {
      pendingFlush = true;
      return;
    }
    busy = true;
    try {
      const t = text.trim();
      if (t === saved) {
        await contextApi.closePopup();
        return;
      }
      try {
        await contextApi.set(t);
        await contextApi.closePopup();
      } catch {
        await contextApi.closePopup(t);
      }
    } catch {
      /* the window is closing anyway */
    } finally {
      busy = false;
    }
  }

  /** Esc anywhere in the dialog cancels (the box handles its own, IME-aware); Tab / Shift+Tab
   * stay inside the popup (AC-038-36). */
  function trapTab(e: KeyboardEvent) {
    // The box handles its own Esc (it knows about the IME); this is for the rest of the dialog.
    if (e.key === "Escape" && !(e.target instanceof HTMLTextAreaElement) && !e.isComposing) {
      e.preventDefault();
      void cancel();
      return;
    }
    if (e.key !== "Tab" || !root) return;
    const items = [...root.querySelectorAll<HTMLElement>("textarea, button:not([disabled])")];
    const first = items[0];
    const last = items[items.length - 1];
    if (!first || !last) return;
    if (e.shiftKey && document.activeElement === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  }

  $effect(() => bindUserColors(document.documentElement, settings.value));

  onMount(async () => {
    void Promise.resolve(settings.start()).catch(() => {});
    const [c, p, d] = await Promise.allSettled([contextApi.get(), contextApi.presets(), contextApi.draft()]);
    if (c.status === "fulfilled") {
      saved = c.value.text;
      text = c.value.text;
      recent = c.value.recent;
    }
    if (p.status === "fulfilled") presets = p.value;
    // A text that could not be saved last time comes back (AC-038-53).
    if (d.status === "fulfilled" && d.value) text = d.value;
    const sub = await Promise.allSettled([contextApi.onFlush(() => void flush())]);
    for (const r of sub) if (r.status === "fulfilled") unlisten.push(r.value);
    if (destroyed) unlisten.splice(0).forEach((u) => u());
    await editor?.focusEnd();
    console.debug("ctx_popup_ready"); // time mark only (NFR-038-02)
  });
  onDestroy(() => {
    destroyed = true;
    if (truncTimer) clearTimeout(truncTimer);
    unlisten.splice(0).forEach((u) => u());
  });
</script>

<div
  bind:this={root}
  class="pop"
  role="dialog"
  aria-labelledby="ctx-title"
  data-testid="context-popup"
  tabindex="-1"
  onkeydown={trapTab}
>
  <ContextEditor
    bind:this={editor}
    bind:text
    {recent}
    {presets}
    mode="commit"
    id="ctx-popup-input"
    counterId="ctx-popup-count"
    oncommit={commit}
    oncancel={cancel}
    ontruncate={onTruncate}
    oninput={() => (error = false)}
  >
    {#snippet header(n)}
      <header>
        <h2 id="ctx-title">{t("context_panel.translation_context")}</h2>
        <span class="count" id="ctx-popup-count" data-testid="context-count">{n}/{CONTEXT_MAX}</span>
      </header>
    {/snippet}
    {#snippet notice()}
      {#if truncated}<p class="hint" data-testid="context-truncated">
          {t("context-popup.trimmed_to_characters", { CONTEXT_MAX })}
        </p>{/if}
      {#if error}<p class="err" role="alert">{t("context-popup.couldn_t_save_the_context")}</p>{/if}
    {/snippet}
  </ContextEditor>
  <footer>
    <span class="hint">{t("context-popup.stored_only_on_this_computer")}</span>
    <span class="actions">
      <button type="button" class="btn" onclick={cancel}>{t("confirm_dialog.cancel")}</button>
      <button type="button" class="btn primary" onclick={commit}>{t("glossary_dialog.save")}</button>
    </span>
  </footer>
</div>

<style>
  :global(html),
  :global(body) {
    margin: 0;
    height: 100%;
    overflow: hidden;
  }
  .pop {
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 6px;
    width: 100vw;
    height: 100vh;
    padding: 10px 12px;
    background: var(--paper);
    color: var(--ink);
    border: 1px solid var(--frame-color);
    overflow: hidden;
  }
  .pop :global(.editor) {
    flex: 1;
    gap: 6px;
  }
  header,
  footer {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  h2 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
  }
  .count,
  .hint {
    font-size: 11.5px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
    margin: 0;
  }
  .err {
    margin: 0;
    font-size: 12px;
    color: var(--rose-ink);
  }
  .actions {
    display: flex;
    gap: 6px;
  }
  .btn {
    font: inherit;
    font-size: 12.5px;
    min-width: 24px;
    min-height: 24px;
    padding: 2px 12px;
    border-radius: 7px;
    border: 1px solid var(--frame-color);
    background: transparent;
    color: inherit;
    cursor: pointer;
  }
  .btn:focus-visible {
    outline: 0;
    box-shadow: var(--focus);
  }
  .primary {
    background: var(--frame-color);
    color: var(--frame-halo);
  }
</style>
