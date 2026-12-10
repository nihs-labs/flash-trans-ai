<script lang="ts">
  import { onDestroy } from "svelte";

  let {
    value,
    min,
    max,
    step = 1,
    label,
    format,
    onsave,
    delay = 300,
  }: {
    value: number;
    min: number;
    max: number;
    step?: number;
    label: string;
    format: (v: number) => string;
    onsave: (v: number) => void;
    /** Debounce while dragging; release saves immediately (AC-008-06, NFR-008-02). */
    delay?: number;
  } = $props();

  let local = $state<number | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;
  const shown = $derived(local ?? value);

  function schedule(v: number) {
    local = v;
    if (timer) clearTimeout(timer);
    timer = setTimeout(flush, delay);
  }

  function flush() {
    if (timer) clearTimeout(timer);
    timer = null;
    if (local !== null && local !== value) onsave(local);
    local = null;
  }

  onDestroy(() => timer && clearTimeout(timer));
</script>

<div class="rv">
  <input
    type="range"
    {min}
    {max}
    {step}
    value={shown}
    aria-label={label}
    oninput={(e) => schedule(Number((e.currentTarget as HTMLInputElement).value))}
    onchange={flush}
  />
  <output>{format(shown)}</output>
</div>

<style>
  .rv {
    display: flex;
    gap: 12px;
    align-items: center;
  }
  input {
    flex: 1;
    accent-color: var(--amber);
    min-width: 0;
  }
  output {
    min-width: 84px;
    text-align: right;
    font-size: 13px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
</style>
