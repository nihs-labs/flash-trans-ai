<script lang="ts" generics="T extends string">
  import Icon from "$lib/icons/Icon.svelte";
  import type { IconName } from "$lib/icons/paths";

  let {
    options,
    value,
    label,
    onchange,
    radio = false,
  }: {
    options: {
      value: T;
      label: string;
      icon?: IconName;
      lang?: string;
      badge?: string;
      ariaLabel?: string;
    }[];
    value: T;
    label: string;
    onchange: (v: T) => void;
    /** One choice out of a few that exclude each other: `radiogroup` instead of toggle buttons (SPEC-040 AC-040-02). */
    radio?: boolean;
  } = $props();

  /** ARIA radiogroup: arrows move and select, Home / End jump; only the checked one is a tab stop. */
  function onkey(e: KeyboardEvent, i: number) {
    if (!radio) return;
    const n = options.length;
    const next =
      e.key === "ArrowRight" || e.key === "ArrowDown"
        ? (i + 1) % n
        : e.key === "ArrowLeft" || e.key === "ArrowUp"
          ? (i - 1 + n) % n
          : e.key === "Home"
            ? 0
            : e.key === "End"
              ? n - 1
              : -1;
    if (next < 0) return;
    e.preventDefault();
    const buttons = (e.currentTarget as HTMLElement).parentElement?.querySelectorAll("button");
    buttons?.[next]?.focus();
    if (options[next].value !== value) onchange(options[next].value);
  }
</script>

<!-- Options share the full width evenly (SPEC-011 §3). -->
<div class="seg" role={radio ? "radiogroup" : "group"} aria-label={label}>
  {#each options as o, i (o.value)}
    <button
      type="button"
      role={radio ? "radio" : undefined}
      aria-pressed={radio ? undefined : value === o.value}
      aria-checked={radio ? value === o.value : undefined}
      tabindex={radio && value !== o.value ? -1 : undefined}
      onkeydown={(e) => onkey(e, i)}
      aria-label={o.ariaLabel}
      lang={o.lang}
      onclick={() => value !== o.value && onchange(o.value)}
    >
      {#if o.icon}<Icon name={o.icon} size={15} />{/if}
      {o.label}{#if o.badge}<small class="badge">{o.badge}</small>{/if}
    </button>
  {/each}
</div>

<style>
  .seg {
    display: flex;
    background: var(--surface-2);
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 3px;
    gap: 2px;
    /* SPEC-028 AC-028-28: when the longest word of every label no longer fits one row (e.g. 4 language
       names at 320px in English), the options wrap to a second row instead of being cut. */
    flex-wrap: wrap;
  }
  button {
    flex: 1 1 0;
    justify-content: center;
    font: inherit;
    font-size: 12.5px;
    font-weight: 500;
    border: 0;
    background: transparent;
    color: var(--ink-2);
    padding: 5px 8px;
    min-width: min-content;
    text-align: center;
    border-radius: 7px;
    display: inline-flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
    cursor: pointer;
  }
  .badge {
    font-size: 10px;
    font-weight: 500;
    color: var(--text-muted, var(--ink-3));
  }
  button[aria-pressed="true"],
  button[aria-checked="true"] {
    background: var(--primary-bg);
    color: var(--primary-fg);
  }
</style>
