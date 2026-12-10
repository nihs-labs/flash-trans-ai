<script lang="ts">
  import { t, formatDate } from "$lib/i18n/index.svelte";
  // Translation history kept on this machine (SPEC-009 AC-009-04..06).
  import { onDestroy, onMount } from "svelte";
  import ConfirmDialog from "$lib/components/ConfirmDialog.svelte";
  import StableLabel from "$lib/components/StableLabel.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import { LANG_LABELS, type LangCode } from "$lib/api";
  import { settings } from "$lib/settings.svelte";
  import { clipboardWrite, copyFailedMessage } from "$lib/clipboard";
  import { COPIED_MS } from "$lib/copy-feedback.svelte";
  import { toast } from "$lib/toast.svelte";
  import { bothText, historyApi, rangeStart, type DateRange, type HistoryEntry } from "$lib/history";

  const PAGE = 100;
  const LANGS: LangCode[] = ["vi", "en", "ja"];
  const PAIRS = LANGS.flatMap((a) => LANGS.filter((b) => b !== a).map((b) => `${a}-${b}`));

  let text = $state("");
  let range = $state<DateRange>("all");
  let pair = $state("all");
  let entries = $state<HistoryEntry[]>([]);
  let hasMore = $state(false);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let confirmClear = $state(false);
  /** `${id}:s` (source), `${id}:t` (translation) or `${id}:b` (both) just copied. */
  let copied = $state<string | null>(null);
  let copiedTimer: ReturnType<typeof setTimeout> | null = null;
  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  let seq = 0;

  const enabled = $derived(settings.value?.history.enabled ?? false);
  const filtered = $derived(!!text.trim() || range !== "all" || pair !== "all");

  function query(beforeId: number | null) {
    const [source_lang, target_lang] =
      pair === "all" ? [null, null] : (pair.split("-") as [LangCode, LangCode]);
    return {
      text: text.trim(),
      from_ms: rangeStart(range),
      source_lang,
      target_lang,
      limit: PAGE,
      before_id: beforeId,
    };
  }

  async function load(more = false) {
    const id = ++seq;
    loading = true;
    error = null;
    try {
      const before = more && entries.length ? entries[entries.length - 1].id : null;
      const page = await historyApi.search(query(before));
      if (id !== seq) return; // a newer search started meanwhile
      entries = more ? [...entries, ...page.entries] : page.entries;
      hasMore = page.has_more;
    } catch {
      if (id === seq) error = t("history.couldn_t_read_the_history");
    } finally {
      if (id === seq) loading = false;
    }
  }

  function onInput() {
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => load(), 150);
  }

  onMount(() => {
    settings.start().catch(() => {});
    load();
  });
  onDestroy(() => {
    if (searchTimer) clearTimeout(searchTimer);
    if (copiedTimer) clearTimeout(copiedTimer);
  });

  async function copy(e: HistoryEntry, kind: "s" | "t" | "b") {
    const text = kind === "s" ? e.source_text : kind === "b" ? bothText(e) : e.translation;
    try {
      await clipboardWrite(text);
    } catch {
      // AC-009-12 / AC-005-25: a fixed message, never the copied text.
      toast.error(copyFailedMessage(), { key: "copy-failed" });
      return;
    }
    copied = `${e.id}:${kind}`;
    if (copiedTimer) clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => (copied = null), COPIED_MS);
  }

  async function remove(e: HistoryEntry) {
    try {
      await historyApi.remove(e.id);
      entries = entries.filter((x) => x.id !== e.id);
    } catch {
      error = t("history.couldn_t_delete_this_entry");
    }
  }

  async function clearAll() {
    confirmClear = false;
    try {
      await historyApi.clear();
      entries = [];
      hasMore = false;
    } catch {
      error = t("history.couldn_t_delete_the_history");
    }
  }

  const when = (ms: number) => formatDate(ms);
  const lang = (l: string) => LANG_LABELS[l as LangCode] ?? l;
</script>

<div class="page">
  <header class="head">
    <div>
      <h1>{t("history.translation_history")}</h1>
      <p class="sub">{t("history.stored_only_on_this_computer")}</p>
    </div>
    <button
      class="btn danger"
      onclick={() => (confirmClear = true)}
      disabled={!entries.length && !filtered}
      data-testid="history-clear"
    >
      <Icon name="trash" size={16} />{t("history.delete_all")}
    </button>
  </header>

  {#if settings.value && !enabled}
    <div class="alert warn" data-testid="history-off">
      {t("history.saving_history_is_off")} <a href="/settings">{t("history.turn_it_on_in_settings")}</a>
      {t("history.to_save_translated_sentences")}
    </div>
  {/if}

  <div class="filters card">
    <label class="search">
      <Icon name="search" size={16} />
      <input
        type="search"
        placeholder={t("history.search_the_original_text_or")}
        aria-label={t("history.search_history")}
        bind:value={text}
        oninput={onInput}
      />
    </label>
    <select
      class="box"
      aria-label={t("history.time")}
      value={range}
      onchange={(e) => {
        range = (e.currentTarget as HTMLSelectElement).value as DateRange;
        load();
      }}
    >
      <option value="all">{t("history.any_time")}</option>
      <option value="today">{t("history.today")}</option>
      <option value="7d">{t("history.last_7_days")}</option>
      <option value="30d">{t("history.last_30_days")}</option>
    </select>
    <select
      class="box"
      aria-label={t("history.language_pair")}
      value={pair}
      onchange={(e) => {
        pair = (e.currentTarget as HTMLSelectElement).value;
        load();
      }}
    >
      <option value="all">{t("history.all_language_pairs")}</option>
      {#each PAIRS as p (p)}
        <option value={p}>{lang(p.split("-")[0])} → {lang(p.split("-")[1])}</option>
      {/each}
    </select>
  </div>

  {#if error}<div class="alert error" role="alert">{error}</div>{/if}

  {#if entries.length}
    <ul class="list" data-testid="history-list">
      {#each entries as e (e.id)}
        <li class="card item">
          <div class="meta">
            <span>{when(e.at_ms)}</span>
            <span class="chip">{lang(e.source_lang)} → {lang(e.target_lang)}</span>
            {#if e.region}<span class="chip id">
                <Icon name="pin" size={12} /><span class="truncate-id" title={e.region}>{e.region}</span>
              </span>{/if}
            {#if e.model}<span class="model truncate-id" title={e.model}>{e.model}</span>{/if}
          </div>
          <p class="o" lang={e.source_lang}>{e.source_text}</p>
          <p class="t" lang={e.target_lang}>{e.translation}</p>
          <div class="acts">
            <button
              class="btn"
              onclick={() => copy(e, "s")}
              aria-label={copied === `${e.id}:s`
                ? t("result_card.copied")
                : t("result_card.copy_original_text")}
              data-testid="copy-source"
            >
              <Icon name={copied === `${e.id}:s` ? "check" : "copy"} size={15} />
              <StableLabel
                text={copied === `${e.id}:s` ? t("result_card.copied") : t("result_card.copy_original")}
                options={[t("result_card.copy_original"), t("result_card.copied")]}
              />
            </button>
            <button class="btn" onclick={() => copy(e, "t")} data-testid="copy-translation">
              <Icon name={copied === `${e.id}:t` ? "check" : "copy"} size={15} />
              <StableLabel
                text={copied === `${e.id}:t` ? t("result_card.copied") : t("history.copy")}
                options={[t("history.copy"), t("result_card.copied")]}
              />
            </button>
            <button class="btn" onclick={() => copy(e, "b")} data-testid="copy-both">
              <Icon name={copied === `${e.id}:b` ? "check" : "copy"} size={15} />
              <StableLabel
                text={copied === `${e.id}:b` ? t("result_card.copied") : t("history.copy_both")}
                options={[t("history.copy_both"), t("result_card.copied")]}
              />
            </button>
            <button class="btn ghost" aria-label={t("history.delete_this_entry")} onclick={() => remove(e)}>
              <Icon name="trash" size={15} />
            </button>
          </div>
        </li>
      {/each}
    </ul>
    {#if hasMore}
      <button class="btn more" onclick={() => load(true)} disabled={loading}>
        {t("release_notes_dialog.show_more")}
      </button>
    {/if}
  {:else if !loading}
    <p class="empty" data-testid="history-empty">
      {filtered ? t("history.no_entries_match_the_filters") : t("history.no_translations_saved_yet")}
    </p>
  {/if}
</div>

{#if confirmClear}
  <ConfirmDialog
    title={t("history.delete_all_history")}
    confirmLabel={t("history.delete_all")}
    danger
    onconfirm={clearAll}
    oncancel={() => (confirmClear = false)}
  >
    {t("history.all_saved_translations_will_be")}
  </ConfirmDialog>
{/if}

<style>
  .head {
    display: flex;
    justify-content: space-between;
    align-items: flex-end;
    flex-wrap: wrap;
    gap: 12px 16px;
  }
  .head > div {
    min-width: 0;
    flex: 1 1 240px;
  }
  .filters {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    gap: 10px;
    padding: 10px;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 10px;
    border: 1px solid var(--line-2);
    border-radius: 10px;
    color: var(--muted);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: none;
    background: none;
    font: inherit;
    font-size: 13.5px;
    color: var(--ink);
    padding: 8px 0;
  }
  .box {
    font: inherit;
    font-size: 13px;
    padding: 7px 10px;
    border-radius: 10px;
    border: 1px solid var(--line-2);
    background: var(--surface);
    color: var(--ink);
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .item {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
    font-size: 12px;
    color: var(--muted);
  }
  .chip {
    display: inline-flex;
    gap: 4px;
    align-items: center;
    padding: 1px 8px;
    border-radius: 999px;
    background: var(--surface-2);
    border: 1px solid var(--line);
  }
  .model {
    margin-left: auto;
    max-width: 100%;
    flex: 0 1 auto;
  }
  .chip.id {
    max-width: 100%;
    min-width: 0;
  }
  .meta {
    min-width: 0;
  }
  .item {
    min-width: 0;
  }
  .o {
    margin: 0;
    font-size: 13px;
    color: var(--ink-2);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .t {
    margin: 0;
    font-size: 15px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .box {
    min-width: 0;
  }
  @media (max-width: 639.98px) {
    .filters {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .search {
      grid-column: 1 / -1;
    }
  }
  .more {
    align-self: center;
  }
  .empty {
    text-align: center;
    color: var(--muted);
    font-size: 13px;
    padding: 24px 0;
  }
</style>
