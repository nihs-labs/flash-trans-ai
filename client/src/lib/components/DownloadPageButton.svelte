<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Opens the https download page (SPEC-016) when the update server is down
  // (AC-013-21/22). Hidden when the build has no valid download URL.
  import Icon from "$lib/icons/Icon.svelte";
  import { update } from "$lib/update.svelte";

  let { label }: { label?: string } = $props();
</script>

{#if update.view?.download_url}
  <button class="btn" onclick={() => update.openDownloadPage()}>
    <Icon name="download" size={16} />{label ?? t("download_page_button.download_the_new_version_from")}
  </button>
{/if}
