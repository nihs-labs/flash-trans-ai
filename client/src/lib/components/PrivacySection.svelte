<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Settings > Riêng tư: what is kept on this machine and how to remove it.
  // Other privacy rows (SPEC-034) go into the same card.
  import type { Snippet } from "svelte";
  import Icon from "$lib/icons/Icon.svelte";

  let { children }: { children?: Snippet } = $props();
</script>

<section class="set" id="privacy" data-testid="privacy-settings">
  <h2><Icon name="eye-off" size={18} />{t("privacy_section.privacy")}</h2>
  {@render children?.()}
</section>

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
</style>
