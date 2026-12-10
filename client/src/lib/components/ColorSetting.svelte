<script lang="ts">
  // One colour setting (SPEC-036 AC-036-52..56, 73..77): only a swatch outside; the picker lives in a popover.
  import { onDestroy, untrack } from "svelte";
  import ColorPopover from "$lib/components/ColorPopover.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import { openColorPopover } from "$lib/color-popover.svelte";
  import { COLOR_TEXT } from "$lib/design/color-strings";
  import type { NamedColor } from "$lib/design/palette";
  import { colorError, normalizeHex } from "$lib/design/user-colors";

  let {
    settingKey,
    label,
    description = "",
    value,
    defaultColor,
    swatches,
    warning = null,
    error = "",
    delay = 300,
    onsave,
    onpreview,
  }: {
    /** Settings key, e.g. `appearance.frame_color`; also tells which popover is open. */
    settingKey: string;
    label: string;
    description?: string;
    /** Saved value: `""` = theme default, else a lower case code. */
    value: string;
    /** The theme default as a code, shown while `value` is empty. */
    defaultColor: string;
    swatches: NamedColor[];
    /** Contrast warning for this colour (background / text rows). */
    warning?: string | null;
    /** Error from the core for this key. */
    error?: string;
    /** Debounce while dragging in the picker (AC-036-53). */
    delay?: number;
    onsave: (v: string) => void;
    /** The colour being chosen right now, before it is saved; `null` = back to the saved value. */
    onpreview?: (v: string | null) => void;
  } = $props();

  let local = $state<string | null>(null);
  let text = $state<string | null>(null);
  let localError = $state("");
  let button = $state<HTMLButtonElement | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let wasOpen = false;

  const open = $derived(openColorPopover.key === settingKey);
  const shown = $derived(local ?? (value || defaultColor));
  const isDefault = $derived(value === "" && local === null);
  const field = $derived(text ?? local ?? value);

  onDestroy(() => timer && clearTimeout(timer));

  function stopTimer() {
    if (timer) clearTimeout(timer);
    timer = null;
  }

  function flush() {
    stopTimer();
    const v = local;
    local = null;
    onpreview?.(null);
    if (v !== null && v !== value) onsave(v);
  }

  function drag(v: string) {
    local = v;
    text = null;
    localError = "";
    onpreview?.(v);
    stopTimer();
    timer = setTimeout(flush, delay);
  }

  /** Saves at once and closes the popover. */
  function pick(v: string) {
    stopTimer();
    local = null;
    text = null;
    localError = "";
    onpreview?.(null);
    if (v !== value) onsave(v);
    close(true);
  }

  function close(refocus: boolean) {
    if (openColorPopover.key === settingKey) openColorPopover.key = null;
    flush();
    text = null;
    localError = "";
    if (refocus) button?.focus();
  }

  // Another popover took over: save what is pending (AC-036-77).
  $effect(() => {
    if (open) {
      wasOpen = true;
    } else if (wasOpen) {
      wasOpen = false;
      untrack(() => {
        flush();
        text = null;
        localError = "";
      });
    }
  });

  function toggle() {
    if (open) close(true);
    else openColorPopover.key = settingKey;
  }

  /** Code field: a valid code (or empty) is saved; otherwise an error and nothing is saved. */
  function commitText(enter: boolean) {
    if (text === null) return;
    const raw = text.trim();
    if (raw === "") {
      text = null;
      localError = "";
      if (value !== "") {
        if (enter) pick("");
        else {
          onpreview?.(null);
          onsave("");
        }
      }
      return;
    }
    const hex = normalizeHex(raw.startsWith("#") ? raw : `#${raw}`);
    if (!hex || raw.length > 7) {
      localError = colorError();
      onpreview?.(null);
      return;
    }
    localError = "";
    text = null;
    if (enter) pick(hex);
    else {
      onpreview?.(null);
      if (hex !== value) onsave(hex);
    }
  }

  function typing(v: string) {
    text = v;
    localError = "";
    onpreview?.(normalizeHex(v));
  }
</script>

<div class="cs" data-testid="color-setting">
  <div class="meta">
    <div class="t">{label}</div>
    {#if description}<div class="d">{description}</div>{/if}
    {#if error}<p class="err" role="alert">{error}</p>{/if}
  </div>
  <div class="ctl">
    {#if warning}
      <span class="wi" role="img" title={warning} aria-label={warning} data-testid="contrast-icon">
        <Icon name="alert" size={14} />
      </span>
    {/if}
    <button
      bind:this={button}
      type="button"
      class="swatch"
      style:background={shown}
      data-default={isDefault ? "true" : undefined}
      aria-haspopup="dialog"
      aria-expanded={open}
      aria-label={COLOR_TEXT.swatchName(label, shown, isDefault)}
      data-testid={`color-swatch-${settingKey}`}
      onclick={toggle}
    ></button>
  </div>
  {#if open && button}
    <ColorPopover
      {label}
      anchor={button}
      {value}
      {shown}
      code={field}
      {swatches}
      {warning}
      error={localError}
      onpicker={drag}
      onpick={pick}
      ontype={typing}
      oncommit={commitText}
      onclose={close}
    />
  {/if}
</div>

<style>
  .cs {
    display: flex;
    gap: 12px 24px;
    justify-content: space-between;
    align-items: center;
    padding: 12px 18px;
    border-top: 1px solid var(--line);
  }
  .meta {
    flex: 1 1 220px;
    min-width: 0;
  }
  .t {
    font-size: 13.5px;
    font-weight: 500;
  }
  .d {
    font-size: 12.5px;
    color: var(--muted);
  }
  .err {
    margin: 4px 0 0;
    font-size: 12.5px;
    color: var(--rose);
  }
  .ctl {
    display: flex;
    gap: 8px;
    align-items: center;
    flex: none;
  }
  .wi {
    display: inline-flex;
    color: var(--amber-ink);
  }
  .swatch {
    box-sizing: border-box;
    width: 32px;
    height: 32px;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: 8px;
    cursor: pointer;
  }
  .swatch[data-default="true"] {
    border: 2px dashed var(--muted);
  }
  .swatch:focus-visible {
    outline: none;
    box-shadow: var(--focus);
  }
</style>
