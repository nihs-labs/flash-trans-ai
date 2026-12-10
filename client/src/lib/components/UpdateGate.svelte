<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Blocking screen when the installed version is below min_supported (AC-013-05..08).
  import { invoke } from "@tauri-apps/api/core";
  import Icon from "$lib/icons/Icon.svelte";
  import DownloadPageButton from "./DownloadPageButton.svelte";
  import { formatBytes } from "$lib/models";
  import { formatCheckedAt, pick, update } from "$lib/update.svelte";

  const v = $derived(update.view);
  const p = $derived(update.progress);
  const pct = $derived(p?.total ? Math.min(100, (p.downloaded / p.total) * 100) : null);
  // Server down (check or install failed): still blocked, but never a dead end (AC-013-21).
  const offline = $derived(!!v?.server_unreachable || !!update.installError);
  const lastOk = $derived(formatCheckedAt(v?.last_checked_ok_at));

  /** Quits the whole app (also the region frame window). */
  function quit() {
    invoke("app_quit").catch(() => {});
  }
</script>

{#if v?.status === "required"}
  <div
    class="gate"
    role="alertdialog"
    aria-modal="true"
    aria-labelledby="gate-title"
    data-testid="update-gate"
  >
    <div class="card">
      <svg width="132" height="96" viewBox="0 0 132 96" aria-hidden="true">
        <rect x="22" y="12" width="88" height="64" rx="10" class="win" />
        <circle cx="34" cy="23" r="2.6" class="dotc" />
        <circle cx="43" cy="23" r="2.6" class="dotc" />
        <circle cx="52" cy="23" r="2.6" class="dotc" />
        <path
          d="M14 30V18a6 6 0 0 1 6-6h10M102 12h10a6 6 0 0 1 6 6v12M118 66v12a6 6 0 0 1-6 6h-10M30 84H20a6 6 0 0 1-6-6V66"
          fill="none"
          class="amber"
          stroke-width="3.2"
          stroke-linecap="round"
        />
        <circle cx="66" cy="50" r="17" class="ink" />
        <path
          d="M66 59V42M59.5 48.5L66 42l6.5 6.5"
          fill="none"
          class="amber"
          stroke-width="3"
          stroke-linecap="round"
          stroke-linejoin="round"
        />
      </svg>
      <h1 id="gate-title">{t("update_gate.update_needed_to_continue")}</h1>
      <p class="sub">
        {t("update_gate.the_version_you_re_using")}<br />{t("update_gate.the_update_takes_about_a")}
      </p>
      <div class="vers">
        <div class="vpill old">{t("model_card.in_use")}<b>{v.current}</b></div>
        <Icon name="arrow-right" size={18} stroke={1.9} />
        <div class="vpill">{t("update_gate.latest")}<b>{v.latest ?? "—"}</b></div>
      </div>
      <div class="min">{t("update_gate.lowest_supported_version", { min_supported: v.min_supported })}</div>
      {#if pick(v.message)}
        <div class="msg" data-testid="gate-message"><b>{t("update_gate.notice")}</b> {pick(v.message)}</div>
      {/if}
      <button class="link" onclick={() => (update.dialog = "before")}>
        {t("update_banner.see_what_s_new")}
      </button>

      {#if update.installing || p}
        <div
          class="bar"
          role="progressbar"
          aria-valuemin="0"
          aria-valuemax="100"
          aria-valuenow={pct ?? undefined}
        >
          <div style="width:{pct ?? 5}%"></div>
        </div>
        <div class="row">
          <span>
            {#if !p}{t("update_gate.downloading_the_update")}
            {:else if p.total}{t("update_gate.downloading_the_update_total", {
                done: formatBytes(p.downloaded),
                total: formatBytes(p.total),
              })}
            {:else}{t("update_gate.downloading_the_update_progress", {
                done: formatBytes(p.downloaded),
              })}{/if}
          </span>
          {#if pct !== null}<span>{Math.round(pct)}%</span>{/if}
        </div>
      {/if}
      {#if update.installError}<p class="err" role="alert">{update.installError}</p>{/if}
      {#if offline}
        <div class="offline" data-testid="gate-offline">
          {#if !update.installError}<b role="status">{t("update_gate.can_t_reach_the_update")}</b>{/if}
          <span>
            {lastOk
              ? t("update_gate.last_successful_check", { lastOk })
              : t("update_gate.no_successful_check_yet")}
          </span>
        </div>
        {#if update.openError}<p class="err">{update.openError}</p>{/if}
      {/if}

      <div class="acts">
        <button class="btn" onclick={quit}><Icon name="exit" size={16} />{t("update_gate.quit")}</button>
        {#if offline}<DownloadPageButton />{/if}
        <button
          class="btn primary"
          disabled={update.installing || update.checking}
          onclick={() => (offline ? update.retry() : update.install())}
        >
          <Icon name="update" size={16} />{update.installing
            ? t("update_banner.updating")
            : update.checking
              ? t("model_card.checking")
              : offline
                ? t("common.try_again")
                : t("release_notes_dialog.update_now")}
        </button>
      </div>
    </div>
  </div>
{/if}

<style>
  .gate {
    position: fixed;
    inset: 0;
    z-index: 55;
    display: grid;
    place-items: center;
    padding: 24px;
    background: var(--paper);
    overflow: auto;
  }
  .card {
    width: min(480px, 100%);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 18px;
    padding: 28px;
    box-shadow: var(--shadow);
    text-align: center;
  }
  h1 {
    font-size: 22px;
    margin: 16px 0 6px;
  }
  .sub {
    color: var(--ink-2);
    font-size: 14px;
    margin: 0;
  }
  .vers {
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 10px;
    margin: 16px 0 6px;
    color: var(--muted);
  }
  .vpill {
    border: 1px solid var(--amber);
    border-radius: 10px;
    padding: 6px 12px;
    font-size: 12px;
    color: var(--muted);
    text-align: left;
  }
  .vpill b {
    display: block;
    font-size: 15px;
    color: var(--ink);
    font-variant-numeric: tabular-nums;
  }
  .vpill.old {
    border-color: var(--line-2);
  }
  .vpill.old b {
    color: var(--rose);
    text-decoration: line-through;
  }
  .min {
    font-size: 12px;
    color: var(--muted);
  }
  .msg {
    text-align: left;
    font-size: 12.5px;
    color: var(--ink-2);
    background: var(--surface-2);
    border: 1px solid var(--line);
    border-radius: 10px;
    padding: 10px 12px;
    margin: 14px 0 6px;
    line-height: 1.5;
  }
  .link {
    font: inherit;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--amber-ink);
    background: none;
    border: 0;
    cursor: pointer;
    margin-bottom: 12px;
  }
  .bar {
    height: 6px;
    border-radius: 99px;
    background: var(--line);
    overflow: hidden;
  }
  .bar > div {
    height: 100%;
    background: var(--amber);
  }
  .row {
    display: flex;
    justify-content: space-between;
    font-size: 12px;
    color: var(--ink-2);
    margin: 6px 0 12px;
  }
  .err {
    color: var(--rose);
    font-size: 13px;
  }
  .offline {
    display: flex;
    flex-direction: column;
    gap: 2px;
    font-size: 12.5px;
    color: var(--ink-2);
    margin: 8px 0;
  }
  .offline b {
    color: var(--rose);
  }
  .acts {
    flex-wrap: wrap;
    display: flex;
    gap: 10px;
    justify-content: center;
    margin-top: 8px;
  }
  .win {
    fill: var(--surface-2);
    stroke: var(--line-2);
  }
  .dotc {
    fill: var(--line-2);
  }
  .amber {
    stroke: var(--amber);
  }
  .ink {
    fill: var(--ink);
  }
</style>
