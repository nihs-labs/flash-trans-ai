<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import DataSources from "$lib/components/dict/DataSources.svelte";
</script>

<div class="page">
  <div>
    <a class="back" href="/dictionary"><Icon name="arrowLeft" size={15} />{t("models.dictionary")}</a>
    <h1>{t("settings.data_sources_licenses")}</h1>
  </div>
  <DataSources />
</div>

<style>
  .back {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    font-size: 13px;
    color: var(--ink-2);
    text-decoration: none;
  }
</style>
