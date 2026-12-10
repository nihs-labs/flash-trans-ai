<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { onDestroy, onMount } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import {
    EVENT_CONTENT,
    contentApi,
    contentError,
    contentLine,
    contentProgress,
    isBusy,
    type ContentView,
  } from "$lib/content";

  let view = $state<ContentView | null>(null);
  let now = $state(Math.floor(Date.now() / 1000));
  let unlisten: UnlistenFn | undefined;

  onMount(async () => {
    unlisten = await listen<ContentView>(EVENT_CONTENT, ({ payload }) => (view = payload));
    try {
      view = await contentApi.status();
    } catch {
      view = null;
    }
  });
  onDestroy(() => unlisten?.());

  async function check() {
    now = Math.floor(Date.now() / 1000);
    try {
      view = await contentApi.checkNow();
    } catch {
      /* the event stream reports failures */
    }
  }

  const progress = $derived(view ? contentProgress(view) : null);
</script>

{#if view?.installed}
  <section class="data" data-testid="content-status" aria-label={t("content.dictionary_data")}>
    <div class="line">
      <span data-testid="content-line">{contentLine(view, now)}</span>
      {#if view.enabled}
        <button type="button" class="btn" disabled={isBusy(view)} onclick={check}>
          {t("content_status.check_for_updates")}
        </button>
      {/if}
    </div>
    {#if view.phase === "downloading" || view.phase === "applying"}
      <div
        class="bar"
        role="progressbar"
        aria-label={t("content_status.data_update_progress")}
        aria-valuemin="0"
        aria-valuemax="100"
        aria-valuenow={progress ?? undefined}
      >
        <span style:width="{progress ?? 0}%"></span>
      </div>
    {/if}
    {#if view.error}
      <p role="alert" class="err" data-testid="content-error">{contentError(view.error)}</p>
    {/if}
  </section>
{/if}

<style>
  .data {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 12px;
    padding: 12px 16px;
    display: grid;
    gap: 8px;
    font-size: 13px;
    color: var(--ink-2);
  }
  .line {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .btn {
    font: inherit;
    font-size: 13px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--ink);
    padding: 6px 12px;
    border-radius: 9px;
    cursor: pointer;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .bar {
    height: 6px;
    border-radius: 3px;
    background: var(--line);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--primary-bg);
  }
  .err {
    margin: 0;
    color: var(--rose);
  }
</style>
