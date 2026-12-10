<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import StableLabel from "./StableLabel.svelte";
  // Optional update banner (AC-013-09).
  import Icon from "$lib/icons/Icon.svelte";
  import DownloadPageButton from "./DownloadPageButton.svelte";
  import { pick, update } from "$lib/update.svelte";
  import { toast } from "$lib/toast.svelte";

  const v = $derived(update.view);

  // AC-025-27: the install error is a toast (the mandatory-update screen keeps its own line).
  $effect(() => {
    const message = update.installError;
    if (message) {
      toast.error(message, {
        key: "update-install",
        action: { label: t("common.try_again"), run: () => update.install() },
      });
    }
  });
</script>

<!-- Server down while checking: no error here, the cached state stays (AC-013-22). -->
{#if v?.status === "available" && v.latest && (!v.dismissed || update.installError)}
  <div class="banner" data-testid="update-banner">
    <div class="bi"><Icon name="update" stroke={1.9} /></div>
    <div class="txt">
      <div class="bt">{t("update_banner.new_version_available", { latest: v.latest })}</div>
      <div class="bs">
        {#if pick(v.release_notes)}{pick(v.release_notes)}{/if}
        <button class="link" onclick={() => (update.dialog = "before")}>
          {t("update_banner.see_what_s_new")}
        </button>
      </div>
      {#if update.openError}<div class="err">{update.openError}</div>{/if}
    </div>
    <div class="bb">
      <button class="btn" onclick={() => update.dismiss()}>{t("release_notes_dialog.later")}</button>
      {#if update.installError}<DownloadPageButton
          label={t("update_banner.download_from_the_website")}
        />{/if}
      <button class="btn primary" disabled={update.installing} onclick={() => update.install()}>
        <StableLabel
          text={update.installing
            ? t("update_banner.updating")
            : update.installError
              ? t("common.try_again")
              : t("release_notes_dialog.update")}
          options={[t("release_notes_dialog.update"), t("update_banner.updating"), t("common.try_again")]}
        />
      </button>
    </div>
  </div>
{/if}

<style>
  .banner {
    display: flex;
    gap: 14px;
    align-items: center;
    background: var(--amber-soft);
    border: 1px solid color-mix(in srgb, var(--amber) 45%, transparent);
    border-radius: var(--radius);
    padding: 12px 14px;
    margin: 20px 32px 0;
    max-width: 916px;
    flex-wrap: wrap;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  @media (max-width: 899.98px) {
    .banner {
      margin: 16px 24px 0;
    }
  }
  @media (max-width: 639.98px) {
    .banner {
      margin: 12px 16px 0;
    }
  }
  .bi {
    width: 36px;
    height: 36px;
    border-radius: 10px;
    background: var(--amber);
    color: var(--on-amber);
    display: grid;
    place-items: center;
    flex: none;
  }
  .txt {
    min-width: 0;
    flex: 1 1 160px;
  }
  .bt {
    font-weight: 600;
    font-size: 14px;
  }
  .bs {
    font-size: 12.5px;
    color: var(--ink-2);
  }
  .link {
    font: inherit;
    font-weight: 600;
    color: var(--amber-ink);
    background: none;
    border: 0;
    padding: 0;
    cursor: pointer;
  }
  .err {
    font-size: 12px;
    color: var(--rose);
    margin-top: 4px;
  }
  .bb {
    margin-left: auto;
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>
