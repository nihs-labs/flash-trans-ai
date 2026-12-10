<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import type { Snippet } from "svelte";
  import { onMount, tick } from "svelte";
  import { page } from "$app/state";
  import Icon from "$lib/icons/Icon.svelte";
  import type { IconName } from "$lib/icons/paths";
  import { compute } from "$lib/compute.svelte";
  import { layout } from "$lib/layout.svelte";
  import { update } from "$lib/update.svelte";
  import Logo from "./Logo.svelte";
  import ThemeSwitch from "./ThemeSwitch.svelte";
  import Tooltip from "./Tooltip.svelte";

  let {
    version = null,
    footer,
    banner,
    onversionclick,
    inert = false,
    children,
  }: {
    version?: string | null;
    footer?: Snippet;
    banner?: Snippet;
    onversionclick?: () => void;
    /** Disables the whole shell behind the forced-update screen (AC-013-05). */
    inert?: boolean;
    children: Snippet;
  } = $props();

  // `short` = label of the bottom bar (SPEC-028 AC-028-08; the page is now called "Thư viện").
  const NAV: { href: string; label: string; short: string; icon: IconName }[] = [
    {
      href: "/",
      get label() {
        return t("models.translate");
      },
      get short() {
        return t("models.translate");
      },
      icon: "translate",
    },
    {
      href: "/dictionary",
      get label() {
        return t("models.dictionary");
      },
      get short() {
        return t("models.dictionary");
      },
      icon: "book",
    },
    {
      href: "/history",
      get label() {
        return t("app_shell.history");
      },
      get short() {
        return t("app_shell.history");
      },
      icon: "history",
    },
    {
      href: "/models",
      get label() {
        return t("app_shell.library");
      },
      get short() {
        return t("app_shell.library");
      },
      icon: "layers",
    },
    {
      href: "/settings",
      get label() {
        return t("app_shell.settings");
      },
      get short() {
        return t("app_shell.settings");
      },
      icon: "sliders",
    },
  ];
  const PRIVACY = $derived(t("app_shell.processed_on_this_computer_screen"));

  const path = $derived(page.url?.pathname ?? "/");
  const isActive = (href: string) => (href === "/" ? path === "/" : path.startsWith(href));

  onMount(() => {
    const stop = layout.start();
    // A GPU that could not be used: one toast per reason (SPEC-044 AC-044-37).
    void compute.connect().catch(() => {});
    // Tab leaving the "Thêm" panel closes it (AC-028-09); `focusin` bubbles, so one listener is enough.
    window.addEventListener("focusin", onWindowFocusIn);
    return () => {
      stop();
      window.removeEventListener("focusin", onWindowFocusIn);
    };
  });

  // Update available (also after "Để sau"): the icon rail shows a dot on the version button (AC-028-07).
  const newVersion = $derived(
    update.view && (update.view.status === "available" || update.view.status === "required")
      ? update.view.latest
      : null,
  );
  const versionLabel = $derived(
    newVersion
      ? t("app_shell.version_is_available", { v: version ?? "", newVersion }).replace("  ", " ")
      : t("app_shell.version", { v: version ?? "" }).trim(),
  );

  // Narrow layout: "Thêm" popover (AC-028-09).
  let menuOpen = $state(false);
  let moreBtn = $state<HTMLButtonElement | null>(null);
  let menuEl = $state<HTMLElement | null>(null);
  const FOCUSABLE =
    'a[href], button:not([disabled]), input, select, textarea, [tabindex]:not([tabindex="-1"])';
  function closeMenu(refocus = true) {
    menuOpen = false;
    if (refocus) void tick().then(() => moreBtn?.focus());
  }
  async function toggleMenu() {
    menuOpen = !menuOpen;
    if (menuOpen) {
      await tick();
      menuEl?.querySelector<HTMLElement>(FOCUSABLE)?.focus();
    }
  }
  function onWindowKey(e: KeyboardEvent) {
    if (menuOpen && e.key === "Escape") closeMenu();
  }
  function onWindowPointer(e: Event) {
    if (!menuOpen) return;
    const t = e.target as Element;
    if (menuEl?.contains(t) || moreBtn?.contains(t)) return;
    // Another focusable element takes the focus itself; a dead area returns it to "Thêm".
    closeMenu(!t.closest?.(FOCUSABLE));
  }
  function onWindowFocusIn(e: FocusEvent) {
    if (!menuOpen) return;
    const t = e.target as Node;
    if (menuEl?.contains(t) || moreBtn?.contains(t)) return;
    closeMenu(false); // Tab left the panel: focus stays on the new element
  }
  $effect(() => {
    if (layout.mode !== "narrow") menuOpen = false;
  });
</script>

<svelte:window onkeydown={onWindowKey} onpointerdown={onWindowPointer} />

<div
  class="shell"
  {inert}
  data-testid="app-shell"
  data-layout={layout.mode}
  data-short={layout.short ? "true" : "false"}
>
  {#if layout.mode === "narrow"}
    <header class="topbar">
      <div class="brand-row">
        <Logo size={28} />
        <span class="wordmark" aria-label="FlashTransAI">
          {t("app_shell.flashtrans")}<span class="ai" aria-hidden="true">{t("app_shell.ai")}</span>
        </span>
      </div>
      <button
        type="button"
        class="more"
        bind:this={moreBtn}
        aria-haspopup="dialog"
        aria-expanded={menuOpen}
        onclick={toggleMenu}
      >
        <Icon name="sliders" size={16} />
        {t("app_shell.more")}
      </button>
      {#if menuOpen}
        <div
          class="menu"
          role="dialog"
          aria-label={t("app_shell.more")}
          bind:this={menuEl}
          data-testid="more-menu"
        >
          <ThemeSwitch />
          <div class="menu-priv">
            <span class="dot"></span><b>{t("app_shell.processed_on_this_computer")}</b>
          </div>
          <div class="foot-sub">{t("app_shell.screen_content_never_leaves_this")}</div>
          <div class="foot-ver">
            <button
              class="ver"
              data-testid="app-version"
              title={t("app_shell.version_history")}
              onclick={() => {
                closeMenu(false);
                onversionclick?.();
              }}
            >
              {version ? t("app_shell.version_2", { version }) : ""}
            </button>
            {@render footer?.()}
          </div>
        </div>
      {/if}
    </header>
  {:else if layout.mode === "medium"}
    <aside class="side rail">
      <div class="brand">
        <Logo />
      </div>
      <nav aria-label={t("app_shell.main_navigation")}>
        {#each NAV as item (item.href)}
          <Tooltip text={item.label}>
            {#snippet children(describedby)}
              <a
                class="nav"
                href={item.href}
                aria-label={item.label}
                aria-describedby={describedby}
                aria-current={isActive(item.href) ? "page" : undefined}
              >
                <Icon name={item.icon} />
              </a>
            {/snippet}
          </Tooltip>
        {/each}
      </nav>
      <div class="bottom">
        <ThemeSwitch vertical />
        <Tooltip text={PRIVACY}>
          {#snippet children(describedby)}
            <button type="button" class="privacy-dot" aria-label={PRIVACY} aria-describedby={describedby}>
              <span class="dot"></span>
            </button>
          {/snippet}
        </Tooltip>
        <Tooltip text={versionLabel}>
          {#snippet children(describedby)}
            <button
              class="ver icon"
              data-testid="app-version"
              aria-label={versionLabel}
              aria-describedby={describedby}
              onclick={() => onversionclick?.()}
            >
              <Icon name="info" size={17} />
              {#if newVersion}<span class="upd-dot" data-testid="update-dot"></span>{/if}
            </button>
          {/snippet}
        </Tooltip>
      </div>
    </aside>
  {:else}
    <aside class="side">
      <div class="brand">
        <Logo />
        <div>
          <span class="wordmark" aria-label="FlashTransAI">
            {t("app_shell.flashtrans")}<span class="ai" aria-hidden="true">{t("app_shell.ai")}</span>
          </span>
          <small class="brand-sub">{t("app_shell.offline_screen_translator")}</small>
        </div>
      </div>
      <nav aria-label={t("app_shell.main_navigation")}>
        {#each NAV as item (item.href)}
          <a class="nav" href={item.href} aria-current={isActive(item.href) ? "page" : undefined}>
            <Icon name={item.icon} />
            {item.label}
          </a>
        {/each}
      </nav>
      <div class="bottom">
        <ThemeSwitch />
        <div class="foot">
          <div><span class="dot"></span><b>{t("app_shell.processed_on_this_computer")}</b></div>
          <div class="foot-sub">{t("app_shell.screen_content_never_leaves_this")}</div>
          <div class="foot-ver">
            <button
              class="ver"
              data-testid="app-version"
              title={t("app_shell.version_history")}
              onclick={() => onversionclick?.()}
            >
              {version ? t("app_shell.version_2", { version }) : ""}
            </button>
            {@render footer?.()}
          </div>
        </div>
      </div>
    </aside>
  {/if}
  <!-- The page content lives in exactly one place, outside any layout-dependent block (AC-028-12). -->
  <main class="content">
    {@render banner?.()}
    {@render children()}
  </main>
  {#if layout.mode === "narrow"}
    <nav class="bottombar" aria-label={t("app_shell.main_navigation")}>
      {#each NAV as item (item.href)}
        <a
          class="bnav"
          href={item.href}
          aria-label={item.label}
          aria-current={isActive(item.href) ? "page" : undefined}
        >
          <Icon name={item.icon} size={20} />
          <span>{item.short}</span>
        </a>
      {/each}
    </nav>
  {/if}
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: 220px minmax(0, 1fr);
    height: 100vh;
  }
  .shell[data-layout="medium"] {
    grid-template-columns: 72px minmax(0, 1fr);
  }
  .shell[data-layout="narrow"] {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: 48px minmax(0, 1fr) 56px;
  }
  .side {
    background: var(--side);
    color: var(--side-ink);
    display: flex;
    flex-direction: column;
    padding: 18px 14px;
    gap: 4px;
    overflow-x: hidden;
    overflow-y: auto;
    min-width: 0;
  }
  .rail {
    padding: 14px 8px;
    align-items: center;
  }
  .rail .brand {
    padding: 4px 0 14px;
  }
  .rail nav {
    align-items: center;
  }
  .rail .nav {
    width: 44px;
    height: 44px;
    padding: 0;
    justify-content: center;
  }
  .rail .bottom {
    padding: 0;
    justify-items: center;
  }
  .privacy-dot {
    border: 0;
    background: none;
    padding: 0;
    cursor: default;
    display: grid;
    place-items: center;
    width: 32px;
    height: 24px;
  }
  .privacy-dot .dot {
    margin: 0;
  }
  .upd-dot {
    position: absolute;
    top: 3px;
    right: 5px;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--amber);
    box-shadow: 0 0 0 2px var(--side);
  }
  .ver.icon {
    position: relative;
    width: 34px;
    height: 28px;
    display: grid;
    place-items: center;
  }
  .shell[data-short="true"] .brand-sub,
  .shell[data-short="true"] .foot-sub {
    display: none;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--side-ink-strong);
    font-weight: 700;
    font-size: 16px;
    letter-spacing: -0.01em;
    padding: 4px 8px 18px;
  }
  .wordmark {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  /* "AI" badge of the FlashTransAI wordmark */
  .ai {
    display: inline-grid;
    place-items: center;
    background: var(--brand-ai);
    color: var(--on-brand-ai);
    font-size: 12px;
    font-weight: 700;
    line-height: 1;
    padding: 3px 4px;
    border-radius: 4px;
    letter-spacing: 0.02em;
  }
  .brand small {
    display: block;
    font-weight: 400;
    font-size: 11px;
    color: var(--side-ink);
    letter-spacing: 0;
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .nav {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 12px;
    border-radius: 10px;
    font-size: 14px;
    font-weight: 500;
    color: inherit;
    text-decoration: none;
  }
  .nav:hover {
    background: var(--side-hover);
  }
  .nav[aria-current="page"] {
    background: var(--side-hover);
    color: var(--side-ink-strong);
    box-shadow: inset 3px 0 0 var(--amber);
  }
  .bottom {
    margin-top: auto;
    display: grid;
    gap: 8px;
    padding: 0 0 0 8px;
  }
  .foot {
    font-size: 11px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--side-hover);
    line-height: 1.5;
    margin-left: -8px;
  }
  .foot b {
    color: var(--side-ink-strong);
    font-weight: 500;
  }
  .foot-sub {
    margin-top: 2px;
  }
  .foot-ver {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 6px;
    margin-top: 10px;
    padding-top: 9px;
    border-top: 1px solid var(--side-line);
    font-variant-numeric: tabular-nums;
  }
  .ver {
    font: inherit;
    color: inherit;
    background: none;
    border: 0;
    padding: 0;
    cursor: pointer;
  }
  .ver:hover {
    color: var(--side-ink-strong);
  }
  .dot {
    display: inline-block;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--teal);
    margin-right: 6px;
  }
  .content {
    overflow-y: auto;
    overflow-x: hidden;
    min-width: 0;
  }
  /* narrow: top bar + bottom bar (SPEC-028) */
  .topbar {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    height: 48px;
    padding: 0 12px;
    background: var(--side);
    color: var(--side-ink-strong);
    font-weight: 700;
    font-size: 15px;
  }
  .brand-row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .more {
    font: inherit;
    font-size: 13px;
    font-weight: 500;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 32px;
    padding: 0 10px;
    border-radius: 8px;
    border: 1px solid var(--side-line);
    background: var(--side-hover);
    color: var(--side-ink-strong);
    cursor: pointer;
  }
  .menu {
    position: absolute;
    top: 44px;
    right: 8px;
    z-index: 50;
    width: min(280px, calc(100vw - 16px));
    display: grid;
    gap: 8px;
    padding: 12px;
    border-radius: 12px;
    background: var(--side);
    color: var(--side-ink);
    border: 1px solid var(--side-line);
    box-shadow: var(--shadow);
    font-size: 12px;
    font-weight: 400;
  }
  .menu-priv b {
    color: var(--side-ink-strong);
    font-weight: 500;
  }
  .bottombar {
    display: grid;
    grid-template-columns: repeat(5, minmax(0, 1fr));
    height: 56px;
    background: var(--side);
    border-top: 1px solid var(--side-line);
  }
  .bnav {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    min-width: 44px;
    min-height: 44px;
    color: var(--side-ink);
    text-decoration: none;
    font-size: 11px;
    font-weight: 500;
    line-height: 1.2;
    white-space: nowrap;
  }
  .bnav[aria-current="page"] {
    color: var(--side-ink-strong);
    box-shadow: inset 0 3px 0 var(--amber);
  }
</style>
