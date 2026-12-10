<script lang="ts">
  // "Report a problem" (SPEC-056 AC-056-62, 65): shows the whole cleaned report in editable boxes;
  // the only ways out are Copy and Open issue on GitHub. There is no automatic sending.
  import { onMount } from "svelte";
  import { t } from "$lib/i18n/index.svelte";
  import { toast } from "$lib/toast.svelte";
  import { copyFailedMessage } from "$lib/clipboard";
  import type { IssueDraft } from "$lib/report/issue-url";
  import { copyReport, openIssue, sanitizeDraft } from "$lib/report/report";

  let { appVersion, os, onclose }: { appVersion: string; os: string; onclose: () => void } = $props();

  let draft = $state<IssueDraft>({
    title: "",
    app_version: "",
    os: "",
    description: "",
    steps: "",
    logs: "",
  });
  let busy = $state(false);

  onMount(() => {
    draft.app_version = appVersion;
    draft.os = os;
  });

  async function fresh(): Promise<IssueDraft> {
    const d = await sanitizeDraft($state.snapshot(draft));
    return { ...d, title: d.description.split("\n")[0].slice(0, 80) };
  }

  async function copy() {
    busy = true;
    try {
      await copyReport(await fresh());
      toast.success(t("report.copied"));
    } catch {
      toast.error(copyFailedMessage());
    } finally {
      busy = false;
    }
  }

  async function open() {
    busy = true;
    try {
      const { truncated } = await openIssue(await fresh());
      if (truncated) toast.success(t("report.truncated"));
    } catch {
      toast.error(t("float.couldn_t_translate"));
    } finally {
      busy = false;
    }
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") onclose();
  }
</script>

<svelte:window {onkeydown} />

<div class="scrim">
  <div
    role="dialog"
    aria-modal="true"
    aria-labelledby="report-title"
    class="dialog"
    data-testid="report-dialog"
  >
    <h2 id="report-title">{t("report.title")}</h2>
    <p class="intro">{t("report.intro")}</p>
    <div class="fields">
      <label>
        {t("report.app_version")}
        <input data-testid="report-app_version" bind:value={draft.app_version} />
      </label>
      <label>
        {t("report.os")}
        <input data-testid="report-os" bind:value={draft.os} />
      </label>
      <label>
        {t("report.description")}
        <textarea data-testid="report-description" rows="3" bind:value={draft.description}></textarea>
      </label>
      <label>
        {t("report.steps")}
        <textarea data-testid="report-steps" rows="3" bind:value={draft.steps}></textarea>
      </label>
      <label>
        {t("report.logs")}
        <textarea data-testid="report-logs" rows="3" bind:value={draft.logs}></textarea>
      </label>
    </div>
    <div class="actions">
      <button type="button" class="btn" onclick={onclose}>{t("report.close")}</button>
      <button type="button" class="btn" data-testid="report-copy" disabled={busy} onclick={copy}>
        {t("report.copy")}
      </button>
      <button type="button" class="btn primary" data-testid="report-open" disabled={busy} onclick={open}>
        {t("report.open_issue")}
      </button>
    </div>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: grid;
    place-items: center;
    padding: 16px;
    background: var(--scrim);
  }
  .dialog {
    width: min(520px, 100%);
    max-height: calc(100vh - 32px);
    display: flex;
    flex-direction: column;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 16px;
    padding: 20px;
    box-shadow: var(--shadow-lg);
  }
  h2 {
    margin: 0;
    font-size: 16px;
  }
  .intro {
    margin: 8px 0 0;
    font-size: 13px;
    color: var(--ink-2);
  }
  .fields {
    margin-top: 12px;
    display: grid;
    gap: 10px;
    overflow-y: auto;
    min-height: 0;
  }
  label {
    display: grid;
    gap: 4px;
    font-size: 12.5px;
    color: var(--ink-2);
  }
  input,
  textarea {
    font: inherit;
    color: var(--ink);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 6px 8px;
    resize: vertical;
  }
  .actions {
    margin-top: 16px;
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
