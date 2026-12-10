<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // "Nguồn dữ liệu & giấy phép" (AC-014-25, docs/legal §2): every source with
  // its owner, license and link, and the full license text from the pack.
  import { onMount, tick } from "svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import { attribution, dictApi, errorText, type DataSource } from "$lib/dictionary";
  import ExtLink from "./ExtLink.svelte";

  let sources = $state<DataSource[]>([]);
  let error = $state<string | null>(null);
  let open = $state<{ name: string; text: string } | null>(null);

  onMount(async () => {
    try {
      sources = await dictApi.sources();
    } catch (e) {
      error = errorText(e);
    }
    await scrollToHash();
  });

  // Rows appear after the async load, so the browser cannot jump to the
  // `#src-…` anchor by itself (AC-042-60).
  async function scrollToHash() {
    let id = window.location.hash.slice(1);
    try {
      id = decodeURIComponent(id);
    } catch {
      // A malformed escape: use the raw text.
    }
    if (!id) return;
    await tick();
    document.getElementById(id)?.scrollIntoView?.({ block: "start" });
  }

  async function show(s: DataSource) {
    try {
      open = { name: `${s.name} — ${s.license}`, text: await dictApi.license(s.license_file) };
    } catch (e) {
      error = errorText(e);
    }
  }
</script>

<p class="sub" data-testid="attribution">
  {t("dict.the_dictionary_is_built_from", { ATTRIBUTION: attribution() })}
</p>
{#if error}<p class="alert error" role="alert">{error}</p>{/if}
<div class="lic card" data-testid="sources">
  {#each sources as s (s.id)}
    <div class="row" id="src-{s.id}" data-testid="source-row">
      <div class="who">
        <b>{s.name}</b>
        <span class="use">{s.usage} · {s.author}</span>
        {#if s.id === "jmdict_vi_mt"}<span class="use" data-testid="mt-disclaimer">
            {t("dict.meaning.mt_disclaimer")}
          </span>{/if}
        <ExtLink href={s.url}>{s.url}</ExtLink>
      </div>
      <span class="tag lang">{s.license}</span>
      <button class="btn ghost" type="button" onclick={() => show(s)}>{t("dict.view_license")}</button>
    </div>
  {/each}
</div>
<p class="note">
  <Icon name="info" size={14} />{t("dict.the_part_labeled")} <b>{t("app_shell.ai")}</b>
  {t("dict.explanations_are_generated_on_your")}
</p>

{#if open}
  <div class="scrim" role="presentation" onclick={() => (open = null)}></div>
  <div class="dialog card" role="dialog" aria-modal="true" aria-label={open.name}>
    <header>
      <b>{open.name}</b>
      <button class="btn ghost" type="button" aria-label={t("common.close")} onclick={() => (open = null)}>
        <Icon name="close" size={16} />
      </button>
    </header>
    <pre data-testid="license-text">{open.text}</pre>
  </div>
{/if}

<style>
  .lic {
    display: flex;
    flex-direction: column;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    gap: 12px;
    align-items: center;
    padding: 12px 16px;
    border-bottom: 1px solid var(--line);
  }
  @media (max-width: 639.98px) {
    .row {
      grid-template-columns: minmax(0, 1fr);
      justify-items: start;
    }
  }
  .row:last-child {
    border-bottom: none;
  }
  .who {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    font-size: 12.5px;
  }
  .who b {
    font-size: 14px;
  }
  .use {
    color: var(--ink-2);
  }
  .note {
    display: flex;
    gap: 8px;
    align-items: center;
    font-size: 13px;
    color: var(--ink-2);
    margin: 0;
  }
  .scrim {
    position: fixed;
    inset: 0;
    background: var(--scrim);
    z-index: 40;
  }
  .dialog {
    position: fixed;
    inset: 6% 10%;
    z-index: 41;
    display: flex;
    flex-direction: column;
    box-shadow: var(--shadow-lg);
  }
  .dialog header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 10px 14px;
    border-bottom: 1px solid var(--line);
  }
  pre {
    margin: 0;
    padding: 14px 16px;
    overflow: auto;
    white-space: pre-wrap;
    font-size: 12px;
    color: var(--ink-2);
  }
</style>
