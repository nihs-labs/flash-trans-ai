<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // AC-004-11: glossary editor with CSV import / export.
  import { onMount } from "svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import StableLabel from "./StableLabel.svelte";
  import { glossaryApi, type GlossaryEntry, type ImportReport } from "$lib/translation-context";

  let { onclose, supported = true }: { onclose: () => void; supported?: boolean } = $props();

  let entries = $state<GlossaryEntry[]>([]);
  let source = $state("");
  let target = $state("");
  let note = $state("");
  /** Entry being edited (0 = adding a new one). */
  let editingId = $state(0);
  let editingEnabled = true;
  let error = $state<string | null>(null);
  let report = $state<ImportReport | null>(null);
  let fileInput: HTMLInputElement | undefined = $state();

  async function reload() {
    try {
      entries = await glossaryApi.list();
    } catch (e) {
      error = String(e);
    }
  }
  onMount(reload);

  async function run(fn: () => Promise<unknown>) {
    error = null;
    try {
      await fn();
      await reload();
    } catch (e) {
      error = String(e);
    }
  }

  function add(ev: SubmitEvent) {
    ev.preventDefault();
    if (!source.trim() || !target.trim()) {
      error = t("glossary_dialog.enter_both_the_term_and");
      return;
    }
    run(async () => {
      await glossaryApi.upsert({ id: editingId, source, target, note, enabled: editingEnabled });
      cancelEdit();
    });
  }

  function startEdit(e: GlossaryEntry) {
    editingId = e.id;
    editingEnabled = e.enabled;
    source = e.source;
    target = e.target;
    note = e.note;
  }

  function cancelEdit() {
    editingId = 0;
    editingEnabled = true;
    source = target = note = "";
  }

  async function importFile(ev: Event) {
    const file = (ev.currentTarget as HTMLInputElement).files?.[0];
    if (!file) return;
    const csv = await file.text();
    await run(async () => {
      report = await glossaryApi.importCsv(csv);
    });
    if (fileInput) fileInput.value = "";
  }

  async function exportCsv() {
    const csv = await glossaryApi.exportCsv();
    const url = URL.createObjectURL(new Blob([csv], { type: "text/csv;charset=utf-8" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = "flashtrans-thuat-ngu.csv";
    a.click();
    URL.revokeObjectURL(url);
  }
</script>

<div class="scrim" role="presentation" onclick={onclose}></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="gl-title" data-testid="glossary-dialog">
  <header>
    <h2 id="gl-title">{t("context_panel.glossary")}</h2>
    <button class="icon-btn" aria-label={t("common.close")} onclick={onclose}>
      <Icon name="close" />
    </button>
  </header>
  <p class="sub">{t("glossary_dialog.terms_that_appear_in_a")}</p>
  {#if !supported}
    <p class="warn" data-testid="glossary-unsupported">
      {t("glossary_dialog.the_current_translation_model_translategemma")}
    </p>
  {/if}

  <form onsubmit={add}>
    <input
      placeholder={t("glossary_dialog.source_term_e_g")}
      bind:value={source}
      aria-label={t("glossary_dialog.source_term")}
    />
    <input
      placeholder={t("glossary_dialog.translation_e_g_inventory")}
      bind:value={target}
      aria-label={t("glossary_dialog.translation")}
    />
    <input placeholder={t("glossary_dialog.note")} bind:value={note} aria-label={t("glossary_dialog.note")} />
    <button class="btn primary" type="submit">
      <StableLabel
        text={editingId ? t("glossary_dialog.save") : t("app_shell.more")}
        options={[t("app_shell.more"), t("glossary_dialog.save")]}
      />
    </button>
    {#if editingId}
      <button class="btn" type="button" onclick={cancelEdit}>{t("confirm_dialog.cancel")}</button>
    {/if}
  </form>

  {#if error}<p role="alert" class="err">{error}</p>{/if}
  {#if report}
    <p class="sub" data-testid="import-report">
      {t("glossary_dialog.added_updated", { added: report.added, updated: report.updated })}
      {#if report.errors.length}
        {t("glossary_dialog.skipped_lines", { count: report.errors.length })}
        {report.errors.map(([n, m]) => t("glossary_dialog.line", { n, m })).join(", ")}.
      {/if}
    </p>
  {/if}

  <ul class="list">
    {#each entries as e (e.id)}
      <li class:off={!e.enabled} data-testid="glossary-row">
        <input
          type="checkbox"
          checked={e.enabled}
          aria-label={t("glossary_dialog.turn_on", { source: e.source })}
          onchange={() => run(() => glossaryApi.upsert({ ...e, enabled: !e.enabled }))}
        />
        <span class="src">{e.source}</span>
        <Icon name="arrow-right" size={13} />
        <span class="tgt">{e.target}</span>
        <span class="note">{e.note}</span>
        <button
          class="icon-btn"
          aria-label={t("glossary_dialog.edit", { source: e.source })}
          onclick={() => startEdit(e)}
        >
          <Icon name="note" size={15} />
        </button>
        <button
          class="icon-btn"
          aria-label={t("glossary_dialog.delete", { source: e.source })}
          onclick={() => run(() => glossaryApi.remove(e.id))}
        >
          <Icon name="trash" size={15} />
        </button>
      </li>
    {:else}
      <li class="empty">{t("glossary_dialog.no_glossary_terms_yet")}</li>
    {/each}
  </ul>

  <footer>
    <span class="sub">{entries.length}/200</span>
    <label class="btn">
      <Icon name="download" size={15} />{t("glossary_dialog.import_csv")}
      <input
        bind:this={fileInput}
        type="file"
        accept=".csv,text/csv"
        hidden
        onchange={importFile}
        data-testid="csv-input"
      />
    </label>
    <button class="btn" onclick={exportCsv}>{t("glossary_dialog.export_csv")}</button>
  </footer>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    background: var(--scrim);
    z-index: 40;
  }
  .dialog {
    position: fixed;
    z-index: 41;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%);
    width: min(640px, calc(100vw - 32px));
    max-height: calc(100vh - 32px);
    overflow: hidden;
    background: var(--surface);
    border-radius: var(--radius);
    box-shadow: var(--shadow-lg);
    padding: 20px 22px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  header,
  footer {
    flex: none;
    flex-wrap: wrap;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  footer {
    justify-content: flex-end;
  }
  footer .sub {
    margin-right: auto;
  }
  h2 {
    margin: 0;
    font-size: 18px;
  }
  .sub {
    margin: 0;
    color: var(--muted);
    font-size: 13px;
  }
  form {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr)) auto auto;
    gap: 6px;
  }
  @media (max-width: 639.98px) {
    form {
      grid-template-columns: auto auto minmax(0, 1fr);
    }
    form input {
      grid-column: 1 / -1;
      width: 100%;
    }
  }
  form input {
    font: inherit;
    font-size: 13.5px;
    padding: 7px 9px;
    border-radius: var(--radius-sm);
    border: 1px solid var(--line-2);
    background: var(--surface);
    color: var(--ink);
    min-width: 0;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    flex: 1 1 auto;
    min-height: 0;
    max-height: none;
    overflow: auto;
  }
  .dialog > :not(.list) {
    flex-shrink: 0;
  }
  /* Short windows (SPEC-028): compact so title row, form and action row all fit; the list scrolls. */
  @media (max-height: 599.98px) {
    .dialog {
      padding: 12px 14px;
      gap: 8px;
    }
    .dialog > .sub {
      display: none;
    }
    h2 {
      font-size: 16px;
    }
  }
  .list li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
    font-size: 13.5px;
  }
  .list li:last-child {
    border-bottom: 0;
  }
  .off {
    opacity: 0.5;
  }
  .src {
    font-family: var(--font-jp);
    font-weight: 600;
  }
  .note {
    color: var(--muted);
    font-size: 12px;
    margin-left: auto;
  }
  .empty {
    color: var(--muted);
    justify-content: center;
  }
  .icon-btn {
    background: none;
    border: 0;
    color: var(--muted);
    cursor: pointer;
    padding: 4px;
    border-radius: var(--radius-sm);
  }
  .icon-btn:hover {
    color: var(--ink);
    background: var(--surface-2);
  }
  .warn {
    margin: 0;
    font-size: 13px;
    color: var(--amber-ink);
  }
  .err {
    color: var(--rose-ink);
    margin: 0;
    font-size: 13px;
  }
  label.btn {
    cursor: pointer;
  }
</style>
