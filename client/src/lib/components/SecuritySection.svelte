<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Settings > Bảo mật: is the model process isolated? (SPEC-027 AC-027-14..18).
  // The status never leaves this machine.
  import { onMount } from "svelte";
  import ConfirmDialog from "$lib/components/ConfirmDialog.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import {
    consentText,
    sandboxApi,
    sandboxLine,
    shouldPromptConsent,
    sandboxDetail,
    unavailableMessage,
    type SandboxStatus,
  } from "$lib/sandbox";

  let status = $state<SandboxStatus | null>(null);
  let consentOpen = $state(false);
  let consentFailed = $state(false);
  let busy = $state(false);

  async function load() {
    try {
      status = await sandboxApi.status();
    } catch {
      status = null;
    }
  }

  onMount(async () => {
    await load();
    // Windows: explain before UAC, once per session (AC-027-16).
    if (shouldPromptConsent(status)) consentOpen = true;
  });

  async function agree() {
    busy = true;
    consentFailed = false;
    try {
      await sandboxApi.grantLoopback();
      consentOpen = false;
    } catch {
      consentFailed = true;
    } finally {
      busy = false;
      await load();
    }
  }
</script>

<section class="set" id="security" data-testid="security-settings">
  <h2><Icon name="eye" size={18} />{t("security_section.security")}</h2>
  {#if status}
    <div class="row">
      <div>
        <div class="t">{t("security_section.translation_model_isolation")}</div>
        <p class="d" data-testid="sandbox-line">{sandboxLine(status)}</p>
        {#if status.state === "partial"}
          <p class="warn" role="status" data-testid="sandbox-warning">{sandboxDetail(status)}</p>
        {/if}
        {#if status.state === "unavailable"}
          <p class="warn" role="alert" data-testid="sandbox-unavailable">
            {unavailableMessage(status)}
          </p>
        {/if}
        {#if consentFailed}
          <p class="warn" role="alert" data-testid="sandbox-consent-failed">
            {t("security_section.permission_wasn_t_granted_the")}
          </p>
        {/if}
      </div>
      {#if status.needs_consent}
        <button
          class="btn"
          type="button"
          data-testid="sandbox-retry"
          disabled={busy}
          onclick={() => (consentOpen = true)}
        >
          {t("common.try_again")}
        </button>
      {/if}
    </div>
  {/if}
</section>

{#if consentOpen}
  <ConfirmDialog
    title={t("security_section.allow_isolated_running")}
    confirmLabel={t("security_section.agree")}
    cancelLabel={t("release_notes_dialog.later")}
    onconfirm={agree}
    oncancel={() => (consentOpen = false)}
  >
    <p data-testid="sandbox-consent-text">{consentText()}</p>
  </ConfirmDialog>
{/if}

<style>
  .set {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  h2 {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
    display: flex;
    gap: 4px 10px;
    flex-wrap: wrap;
    align-items: center;
    padding: 14px 18px;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 18px;
    padding: 12px 18px;
    border-top: 1px solid var(--line);
    align-items: center;
  }
  .row > * {
    min-width: 0;
  }
  .t {
    font-size: 13.5px;
    font-weight: 500;
  }
  .d {
    font-size: 12px;
    color: var(--muted);
    margin: 2px 0 0;
    line-height: 1.45;
  }
  .t,
  .d,
  .warn {
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .warn {
    margin: 8px 0 0;
    padding: 8px 10px;
    border-radius: 8px;
    font-size: 12.5px;
    color: var(--amber-ink);
    background: var(--amber-soft);
  }
  @media (max-width: 639.98px) {
    .row {
      grid-template-columns: minmax(0, 1fr);
      gap: 8px;
    }
  }
</style>
