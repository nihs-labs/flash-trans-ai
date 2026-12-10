<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { onMount, untrack } from "svelte";
  import Toast from "./Toast.svelte";
  import { toast } from "$lib/toast.svelte";
  import { SvelteMap } from "svelte/reactivity";

  let root: HTMLElement | undefined;
  let reduced = $state(false);
  /** Last focused element outside the toaster: Esc returns focus there (AC-025-09). */
  let lastOutside: Element | null = null;

  /** AC-025-11: text of the always-present polite live region (written directly, no timer). */
  let liveText = $state("");
  /** Id of the toast whose text the region holds; only its close clears the region. */
  let liveOwner: number | null = null;
  /** Non-error toasts already seen (id -> count); touched only inside untrack. */
  const seen = new SvelteMap<number, number>();

  $effect(() => {
    const items = toast.items;
    const counts = items.map((i) => [i.id, i.kind, i.count, i.message] as const);
    untrack(() => {
      const ids = new Set(counts.map((c) => c[0]));
      for (const id of [...seen.keys()]) if (!ids.has(id)) seen.delete(id);
      if (liveOwner !== null && !ids.has(liveOwner)) {
        liveOwner = null;
        liveText = "";
      }
      const live = counts.filter((c) => c[1] !== "error");
      const newest = live[live.length - 1];
      if (newest) {
        const [id, , count, message] = newest;
        const prev = seen.get(id);
        if (prev === undefined || prev < count) {
          liveOwner = id;
          liveText = count > 1 ? `${message} ×${count}` : message;
        }
      }
      // Older toasts present now were never announced and never will be (no late reads).
      for (const [id, , count] of live) seen.set(id, Math.max(seen.get(id) ?? 0, count));
    });
  });

  function onFocusIn(e: FocusEvent) {
    const t = e.target;
    if (t instanceof Element && !root?.contains(t)) lastOutside = t;
  }

  function close(id: number, byKeyboard = false) {
    const back = lastOutside;
    toast.dismiss(id);
    if (!byKeyboard) return;
    if (back instanceof HTMLElement && back.isConnected) back.focus();
    else (document.activeElement as HTMLElement | null)?.blur?.();
  }

  onMount(() => {
    const mq =
      typeof window.matchMedia === "function" ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
    reduced = mq?.matches ?? false;
    const onMq = (e: MediaQueryListEvent) => (reduced = e.matches);
    mq?.addEventListener?.("change", onMq);
    const active = document.activeElement;
    if (active && !root?.contains(active)) lastOutside = active;
    document.addEventListener("focusin", onFocusIn);
    void toast.connect().catch(() => {});
    return () => {
      document.removeEventListener("focusin", onFocusIn);
      mq?.removeEventListener?.("change", onMq);
      toast.disconnect();
    };
  });
</script>

<div class="live" data-testid="toaster-live" role="status" aria-live="polite" aria-atomic="true">
  {liveText}
</div>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section
  bind:this={root}
  class="toaster"
  data-testid="toaster"
  data-position="bottom-right"
  aria-label={t("toaster.notifications")}
  onkeydown={(e) => {
    if (e.key !== "Escape") return;
    const el = (e.target as Element).closest<HTMLElement>("[data-testid='toast']");
    const item = toast.items.find((i) => i.key === el?.dataset.key);
    if (item) close(item.id, true);
  }}
>
  {#each toast.items as item (item.id)}
    <Toast
      {item}
      animationMs={reduced ? 0 : 160}
      onclose={() => close(item.id)}
      onhold={() => toast.pause(item.id)}
      onrelease={() => toast.resume(item.id)}
    />
  {/each}
</section>

<style>
  /* Visually hidden, still in the accessibility tree (no display:none / visibility:hidden / hidden). */
  .live {
    position: fixed;
    width: 1px;
    height: 1px;
    margin: -1px;
    padding: 0;
    overflow: hidden;
    clip: rect(0, 0, 0, 0);
    clip-path: inset(50%);
    white-space: nowrap;
    border: 0;
  }
  .toaster {
    position: fixed;
    right: 16px;
    bottom: 16px;
    z-index: 1000;
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: flex-end;
    max-width: calc(100vw - 32px);
    pointer-events: none;
  }
  /* Narrow layout: keep clear of the 56px bottom bar (SPEC-028 AC-028-33). */
  @media (max-width: 639.98px) {
    .toaster {
      bottom: 72px;
    }
  }
</style>
