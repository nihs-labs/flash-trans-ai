<script lang="ts">
  // "View the guide" link to the landing help page in the UI language (SPEC-030 AC-030-37).
  import { t } from "$lib/i18n/index.svelte";
  import { helpUrl, openHelp, type HelpSlug } from "$lib/help";

  let { slug }: { slug: HelpSlug } = $props();

  function open(e: MouseEvent) {
    e.preventDefault();
    void openHelp(slug).catch(() => {});
  }
</script>

<a
  class="help"
  href={helpUrl(slug)}
  target="_blank"
  rel="noreferrer"
  onclick={open}
  data-testid="help-link-{slug}"
>
  {t("help.view_guide")}
</a>

<style>
  .help {
    color: var(--amber-ink);
    font-weight: 600;
    text-decoration: none;
  }
  .help:hover {
    text-decoration: underline;
  }
</style>
