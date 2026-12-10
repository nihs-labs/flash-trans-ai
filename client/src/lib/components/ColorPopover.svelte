<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Colour popover (SPEC-036 AC-036-74..80): picker, suggested + basic colours, code field, reset, warning.
  import { onMount } from "svelte";
  import ColorPicker from "$lib/components/ColorPicker.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import { COLOR_TEXT } from "$lib/design/color-strings";
  import { BASIC_COLORS, type NamedColor } from "$lib/design/palette";
  import { popoverPlacement } from "$lib/design/user-colors";

  let {
    label,
    anchor,
    value,
    shown,
    code,
    swatches,
    warning = null,
    error = "",
    onpicker,
    onpick,
    ontype,
    oncommit,
    onclose,
  }: {
    label: string;
    /** The swatch button the popover hangs from. */
    anchor: HTMLElement;
    /** Saved value (`""` = default). */
    value: string;
    /** Colour shown right now (dragging included). */
    shown: string;
    /** Text of the code field. */
    code: string;
    swatches: NamedColor[];
    warning?: string | null;
    error?: string;
    /** Dragging / keys in the picker. */
    onpicker: (hex: string) => void;
    /** A swatch, or reset (`""`): saved at once, popover closes. */
    onpick: (v: string) => void;
    ontype: (text: string) => void;
    /** Code field left (`false`) or Enter (`true`). */
    oncommit: (enter: boolean) => void;
    /** `refocus`: false when the user clicked elsewhere. */
    onclose: (refocus: boolean) => void;
  } = $props();

  let el = $state<HTMLDivElement | null>(null);

  function place() {
    if (!el) return;
    const a = anchor.getBoundingClientRect();
    const viewport = {
      width: document.documentElement.clientWidth || window.innerWidth,
      height: window.innerHeight,
    };
    // Width first, then measure the natural height and limit it to the room that is left.
    el.style.maxHeight = "";
    el.style.width = `${popoverPlacement(a, { width: 0, height: 0 }, viewport).width}px`;
    const p = popoverPlacement(a, { width: el.offsetWidth, height: el.offsetHeight }, viewport);
    el.style.left = `${p.left}px`;
    el.style.top = `${p.top}px`;
    el.style.width = `${p.width}px`;
    el.style.maxHeight = `${p.maxHeight}px`;
  }

  onMount(() => {
    place();
    el?.focus({ preventScroll: true });
    const outside = (e: PointerEvent) => {
      const t = e.target as Node | null;
      if (t && (el?.contains(t) || anchor.contains(t))) return;
      onclose(false);
    };
    document.addEventListener("pointerdown", outside, true);
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  });

  // The warning or error can change the height.
  $effect(() => {
    void warning;
    void error;
    place();
  });

  function key(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.stopPropagation();
      onclose(true);
    }
  }
</script>

<svelte:window onkeydown={key} />

<div bind:this={el} class="pop" role="dialog" tabindex="-1" aria-label={label} data-testid="color-popover">
  <ColorPicker value={shown} onchange={onpicker} />

  <div class="grp">
    <div class="cap">{COLOR_TEXT.suggested}</div>
    <div class="row" role="group" aria-label={COLOR_TEXT.suggested}>
      {#each swatches as c (c.value)}
        <button
          type="button"
          class="sw"
          style:background={c.value}
          aria-label={c.name}
          title={c.name}
          aria-pressed={value === c.value}
          data-testid="color-swatch"
          onclick={() => onpick(c.value)}
        ></button>
      {/each}
    </div>
  </div>

  <div class="grp">
    <div class="cap">{COLOR_TEXT.basic}</div>
    <div class="row" role="group" aria-label={COLOR_TEXT.basic}>
      {#each BASIC_COLORS as c (c.value)}
        <button
          type="button"
          class="sw"
          style:background={c.value}
          aria-label={c.name}
          title={c.name}
          aria-pressed={value === c.value}
          data-testid="color-basic"
          onclick={() => onpick(c.value)}
        ></button>
      {/each}
    </div>
  </div>

  <div class="code-row">
    <input
      class="code"
      type="text"
      value={code}
      maxlength="7"
      spellcheck="false"
      autocomplete="off"
      placeholder={t("color_popover.rrggbb")}
      aria-label={COLOR_TEXT.code}
      aria-invalid={error ? "true" : undefined}
      data-testid="color-code"
      oninput={(e) => ontype((e.currentTarget as HTMLInputElement).value)}
      onblur={() => oncommit(false)}
      onkeydown={(e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          oncommit(true);
        }
      }}
    />
    <button
      type="button"
      class="btn"
      data-testid="color-reset"
      disabled={value === ""}
      onclick={() => onpick("")}
    >
      {COLOR_TEXT.reset}
    </button>
  </div>
  {#if error}<p class="err" role="alert">{error}</p>{/if}
  {#if warning}
    <p class="warn" role="status" data-testid="contrast-warning">
      <Icon name="alert" size={14} />{warning}
    </p>
  {/if}
</div>

<style>
  .pop {
    position: fixed;
    z-index: 50;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px;
    overflow-y: auto;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 12px;
    box-shadow: var(--shadow);
    color: var(--ink);
  }
  .pop:focus {
    outline: none;
  }
  .cap {
    margin-bottom: 4px;
    font-size: 12px;
    color: var(--muted);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .sw {
    box-sizing: border-box;
    width: 24px;
    height: 24px;
    min-width: 24px;
    min-height: 24px;
    padding: 0;
    border: 2px solid var(--line-2);
    border-radius: 8px;
    cursor: pointer;
  }
  .sw[aria-pressed="true"] {
    outline: 2px solid var(--ink);
    outline-offset: 2px;
  }
  .sw:focus-visible {
    box-shadow: var(--focus);
  }
  .code-row {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .code {
    flex: 1 1 auto;
    min-width: 0;
    font: inherit;
    font-size: 13px;
    padding: 7px 10px;
    border-radius: 10px;
    border: 1px solid var(--line-2);
    background: var(--surface);
    color: var(--ink);
    font-variant-numeric: tabular-nums;
  }
  .err {
    margin: 0;
    font-size: 12.5px;
    color: var(--rose);
  }
  .warn {
    display: flex;
    gap: 6px;
    align-items: flex-start;
    margin: 0;
    padding: 8px 10px;
    border-radius: 8px;
    font-size: 12.5px;
    color: var(--amber-ink);
    background: var(--amber-soft);
  }
</style>
