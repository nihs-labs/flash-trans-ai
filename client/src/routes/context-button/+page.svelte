<!-- Context button next to the frame (SPEC-038 AC-038-12..22). Window: `region-context-button`.
     Nothing here runs while idle: no interval, no pointer reading, no animation. -->
<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { onDestroy, onMount } from "svelte";
  import type { UnlistenFn } from "@tauri-apps/api/event";
  import Icon from "$lib/icons/Icon.svelte";
  import { getAppInfo, type OsName } from "$lib/api";
  import { bindUserColors } from "$lib/design/user-colors";
  import { settings } from "$lib/settings.svelte";
  import { formatAccelerator } from "$lib/shortcut-format";
  import { bindTooltipOwner } from "$lib/tooltip/owner";
  import { contextApi, REASON_TEXT, type ContextReason } from "$lib/translation-context";

  /** How long "could not save / open" stays on the button (AC-038-53, 85). */
  const ERROR_MS = 5000;
  /** A click this soon after the popup closed does not reopen it (AC-038-35). */
  const REOPEN_GUARD_MS = 300;

  let os = $state<OsName>("macos");
  let supported = $state(true);
  let reason = $state<ContextReason | null>(null);
  let hasText = $state(false);
  let open = $state(false);
  let error = $state<"save" | "open" | null>(null);
  let closedAt = -Infinity;
  let errorTimer: ReturnType<typeof setTimeout> | null = null;
  const unlisten: UnlistenFn[] = [];
  let destroyed = false;

  const keys = $derived.by(() => {
    const accel = settings.value?.shortcuts?.edit_context;
    if (!accel) return "";
    return formatAccelerator(accel, os).join(os === "macos" ? "" : "+");
  });
  const label = $derived(
    hasText ? t("context-button.translation_context_in_use") : t("context_panel.translation_context"),
  );
  // The title never carries the context itself (AC-038-16).
  const title = $derived(
    error === "save"
      ? t("context-button.couldn_t_save_the_context")
      : error === "open"
        ? t("context-button.couldn_t_open_the_context")
        : !supported
          ? REASON_TEXT[reason ?? "model"]
          : keys
            ? t("context-button.translation_context", { keys })
            : t("context_panel.translation_context"),
  );

  function fail(kind: "save" | "open") {
    error = kind;
    if (errorTimer) clearTimeout(errorTimer);
    errorTimer = setTimeout(() => {
      error = null;
      errorTimer = null;
    }, ERROR_MS);
  }

  async function click() {
    if (!supported) return; // AC-038-18: no popup for a model without context
    if (Date.now() - closedAt < REOPEN_GUARD_MS) return;
    if (errorTimer) {
      clearTimeout(errorTimer);
      errorTimer = null;
    }
    error = null;
    try {
      if (await contextApi.openPopup()) open = true;
    } catch {
      fail("open");
    }
  }

  $effect(() => bindUserColors(document.documentElement, settings.value));

  // Never the key window: tooltip and hover are drawn by us (SPEC-001 AC-001-95, Q22).
  onMount(() => bindTooltipOwner());
  onMount(async () => {
    document.body.classList.add("transparent");
    void Promise.resolve(settings.start()).catch(() => {});
    void Promise.resolve(getAppInfo())
      .then((i) => (os = i.os))
      .catch(() => {});
    const [c, s] = await Promise.allSettled([contextApi.get(), contextApi.support()]);
    if (c.status === "fulfilled") hasText = c.value.text !== "";
    if (s.status === "fulfilled") {
      supported = s.value.supported;
      reason = s.value.reason;
    }
    const subs = await Promise.allSettled([
      // Flags only: no `context_get` here (AC-038-17).
      contextApi.onChanged((ev) => {
        hasText = ev.has_text;
        supported = ev.supported;
        reason = ev.reason;
      }),
      contextApi.onFailed((f) => fail(f.kind)),
      contextApi.onPopupState((p) => {
        open = p.open;
        if (!p.open) closedAt = Date.now();
      }),
    ]);
    for (const r of subs) if (r.status === "fulfilled") unlisten.push(r.value);
    if (destroyed) unlisten.splice(0).forEach((u) => u());
  });
  onDestroy(() => {
    destroyed = true;
    if (errorTimer) clearTimeout(errorTimer);
    unlisten.splice(0).forEach((u) => u());
  });
</script>

<button
  type="button"
  class="ctx"
  data-testid="context-button"
  data-has-context={hasText ? "true" : undefined}
  data-error={error ?? undefined}
  aria-label={label}
  aria-haspopup="dialog"
  aria-expanded={open ? "true" : "false"}
  aria-disabled={supported ? undefined : "true"}
  {title}
  onclick={click}
>
  <Icon name="note" size={14} stroke={2} />
  {#if hasText}<i class="dot" aria-hidden="true"></i>{/if}
</button>

<style>
  .ctx {
    position: relative;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 100vw;
    height: 100vh;
    min-width: 24px;
    min-height: 24px;
    padding: 0;
    background: var(--paper);
    color: var(--ink);
    border: 1px solid var(--frame-color);
    border-radius: 6px;
    cursor: pointer;
    user-select: none;
  }
  .ctx:hover:not([aria-disabled="true"]),
  .ctx:global([data-hover]):not([aria-disabled="true"]) {
    background: color-mix(in srgb, var(--ink) 10%, var(--paper));
  }
  .ctx:focus-visible {
    outline: 0;
    box-shadow: var(--focus);
  }
  .ctx[aria-disabled="true"] {
    opacity: 0.4;
    cursor: default;
  }
  .ctx[data-error] {
    border-style: dashed;
  }
  .dot {
    position: absolute;
    top: 1px;
    right: 1px;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--frame-color);
    box-shadow: 0 0 0 1px var(--frame-halo);
  }
</style>
