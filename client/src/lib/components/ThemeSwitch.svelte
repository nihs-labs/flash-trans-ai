<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import type { IconName } from "$lib/icons/paths";
  import { settings, type ThemeMode } from "$lib/settings.svelte";

  let { vertical = false }: { vertical?: boolean } = $props();

  const MODES: { mode: ThemeMode; label: string; icon: IconName }[] = [
    {
      mode: "system",
      get label() {
        return t("theme_switch.follow_system");
      },
      icon: "auto",
    },
    {
      mode: "light",
      get label() {
        return t("theme_switch.light");
      },
      icon: "sun",
    },
    {
      mode: "dark",
      get label() {
        return t("theme_switch.dark");
      },
      icon: "moon",
    },
  ];

  const current = $derived(settings.value?.appearance.theme ?? "system");

  async function pick(mode: ThemeMode) {
    try {
      await settings.update({ appearance: { theme: mode } });
    } catch {
      /* the settings page shows errors; the switch just keeps the old mode */
    }
  }
</script>

<div class="theme" class:vertical role="group" aria-label={t("theme_switch.appearance")}>
  {#each MODES as m (m.mode)}
    <button
      type="button"
      aria-label={m.label}
      title={m.label}
      aria-pressed={current === m.mode}
      onclick={() => pick(m.mode)}
    >
      <Icon name={m.icon} size={17} />
    </button>
  {/each}
</div>

<style>
  .theme {
    display: flex;
    gap: 2px;
    padding: 3px;
    border-radius: 10px;
    background: var(--side-hover);
    width: max-content;
  }
  .theme.vertical {
    flex-direction: column;
  }
  button {
    width: 34px;
    height: 28px;
    border: 0;
    background: transparent;
    color: var(--side-ink);
    border-radius: 7px;
    display: grid;
    place-items: center;
    cursor: pointer;
  }
  button:hover {
    color: var(--side-ink-strong);
  }
  button[aria-pressed="true"] {
    background: var(--side);
    color: var(--amber);
    box-shadow: inset 0 0 0 1px var(--side-line);
  }
</style>
