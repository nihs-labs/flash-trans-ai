<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Pinned regions on the Translate page (SPEC-009 AC-009-07..09): pin the
  // current region under a name, switch with a click or ⌘⌥1…9 / Ctrl+Alt+1…9.
  import { onDestroy, onMount } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import Icon from "$lib/icons/Icon.svelte";
  import { formatAccelerator } from "$lib/shortcut-format";
  import type { OsName } from "$lib/api";
  import type { PhysicalRegion } from "$lib/region-api";
  import {
    MAX_PINNED,
    PINNED_ERROR_EVENT,
    PINNED_EVENT,
    pinnedApi,
    pinnedErrorMessage,
    type PinnedRegion,
  } from "$lib/history";

  let {
    current,
    canPin,
    os = "macos",
    shortcuts = true,
  }: {
    /** The region in use, to highlight its pin. */
    current: PhysicalRegion | null;
    /** The current region is valid and can be pinned. */
    canPin: boolean;
    os?: OsName;
    /** `shortcuts.pinned_regions` (AC-009-10): hide key hints when off. */
    shortcuts?: boolean;
  } = $props();

  let pins = $state<PinnedRegion[]>([]);
  let naming = $state(false);
  let name = $state("");
  let error = $state<string | null>(null);
  const unlisten: UnlistenFn[] = [];
  let destroyed = false;
  const keep = (u: UnlistenFn) => (destroyed ? u() : unlisten.push(u));

  const same = (a: PhysicalRegion, b: PhysicalRegion | null) =>
    !!b &&
    a.x === b.x &&
    a.y === b.y &&
    a.width === b.width &&
    a.height === b.height &&
    a.monitor_id === b.monitor_id;

  onMount(async () => {
    try {
      keep(await listen<PinnedRegion[]>(PINNED_EVENT, ({ payload }) => (pins = payload)));
      keep(await listen<string>(PINNED_ERROR_EVENT, ({ payload }) => (error = payload)));
      pins = (await pinnedApi.list()) ?? [];
    } catch {
      /* not available (tests / older core) */
    }
  });
  onDestroy(() => {
    destroyed = true;
    unlisten.forEach((u) => u());
  });

  async function run<T>(f: () => Promise<T>): Promise<T | null> {
    error = null;
    try {
      return await f();
    } catch (e) {
      error = pinnedErrorMessage(e);
      return null;
    }
  }

  function startNaming() {
    if (pins.length >= MAX_PINNED) {
      error = pinnedErrorMessage({ code: "full", max: MAX_PINNED });
      return;
    }
    error = null;
    name = t("pinned_regions.region", { v: pins.length + 1 });
    naming = true;
  }

  async function pin(e: SubmitEvent) {
    e.preventDefault();
    const out = await run(() => pinnedApi.add(name));
    if (out) {
      pins = out;
      naming = false;
    }
  }

  async function remove(id: number) {
    const out = await run(() => pinnedApi.remove(id));
    if (out) pins = out;
  }

  const keys = (slot: number) => formatAccelerator(`CmdOrCtrl+Alt+${slot}`, os);
</script>

{#if pins.length || canPin}
  <section class="card pinned" data-testid="pinned">
    <div class="head">
      <h2><Icon name="pin" size={16} />{t("pinned_regions.pinned_regions")}</h2>
      {#if canPin && !naming}
        <button class="btn" onclick={startNaming} data-testid="pin-start">
          <Icon name="pin" size={15} />{t("pinned_regions.pin_this_region")}
        </button>
      {/if}
    </div>

    {#if naming}
      <form class="name" onsubmit={pin}>
        <input
          class="box"
          aria-label={t("pinned_regions.pinned_region_name")}
          maxlength="40"
          bind:value={name}
          data-testid="pin-name"
        />
        <button class="btn primary" type="submit" data-testid="pin-save">{t("pinned_regions.pin")}</button>
        <button class="btn" type="button" onclick={() => (naming = false)}>
          {t("confirm_dialog.cancel")}
        </button>
      </form>
    {/if}

    {#if error}<p class="err" role="alert" data-testid="pinned-error">{error}</p>{/if}

    {#if pins.length}
      <ul>
        {#each pins as p, i (p.id)}
          <li class:active={same(p.region, current)}>
            <button
              class="pick"
              onclick={() => run(() => pinnedApi.select(p.id))}
              title={t("pinned_regions.use_this_region")}
              data-testid="pin-select"
            >
              <span class="slot">{i + 1}</span>
              <span class="nm" title={p.name}>{p.name}</span>
              <span class="meta">{p.region.monitor_name} · {p.region.width} × {p.region.height}</span>
              {#if shortcuts}
                <span class="kbd" aria-label={t("pinned_regions.shortcut")}>
                  {#each keys(i + 1) as k (k)}<kbd>{k}</kbd>{/each}
                </span>
              {/if}
            </button>
            <button
              class="icon-btn"
              aria-label={t("pinned_regions.unpin", { name: p.name })}
              onclick={() => remove(p.id)}
              data-testid="pin-remove"
            >
              <Icon name="trash" size={15} />
            </button>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="hint">{t("pinned_regions.pin_up_to_regions_you", { MAX_PINNED })}</p>
    {/if}
  </section>
{/if}

<style>
  .pinned {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 12px;
  }
  h2 {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .name {
    display: flex;
    gap: 8px;
  }
  .box {
    flex: 1;
    min-width: 0;
    font: inherit;
    font-size: 13px;
    padding: 7px 10px;
    border-radius: 10px;
    border: 1px solid var(--line-2);
    background: var(--surface);
    color: var(--ink);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  li {
    display: flex;
    align-items: center;
    gap: 6px;
    border: 1px solid var(--line);
    border-radius: 10px;
  }
  li.active {
    border-color: var(--teal);
  }
  .pick {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    padding: 8px 10px;
    background: none;
    border: 0;
    color: var(--ink);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .slot {
    width: 20px;
    height: 20px;
    border-radius: 6px;
    display: grid;
    place-items: center;
    font-size: 11.5px;
    font-weight: 600;
    background: var(--surface-2);
    color: var(--muted);
  }
  .nm {
    font-size: 13.5px;
    font-weight: 500;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
    max-width: 100%;
    flex: 0 1 auto;
  }
  .meta {
    font-size: 12px;
    color: var(--muted);
    min-width: 0;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .kbd {
    margin-left: auto;
    display: inline-flex;
    gap: 3px;
  }
  kbd {
    font: inherit;
    font-size: 11px;
    padding: 1px 5px;
    border-radius: 5px;
    border: 1px solid var(--line-2);
    color: var(--muted);
  }
  .icon-btn {
    background: none;
    border: 0;
    color: var(--muted);
    padding: 6px 10px;
    cursor: pointer;
  }
  .icon-btn:hover {
    color: var(--rose);
  }
  .err {
    margin: 0;
    font-size: 12.5px;
    color: var(--rose);
  }
  .hint {
    margin: 0;
    font-size: 12.5px;
    color: var(--muted);
  }
</style>
