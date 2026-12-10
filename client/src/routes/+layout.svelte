<script lang="ts">
  import "../app.css";
  import type { Snippet } from "svelte";
  import { onMount } from "svelte";
  import { page } from "$app/state";
  import { goto } from "$app/navigation";
  import AppShell from "$lib/components/AppShell.svelte";
  import UpdateBanner from "$lib/components/UpdateBanner.svelte";
  import UpdateDialogs from "$lib/components/UpdateDialogs.svelte";
  import UpdateGate from "$lib/components/UpdateGate.svelte";
  import Toaster from "$lib/components/Toaster.svelte";
  import VersionBadge from "$lib/components/VersionBadge.svelte";
  import { distribution } from "$lib/distribution.svelte";
  import { update } from "$lib/update.svelte";
  import { getAppInfo } from "$lib/api";
  import { settings } from "$lib/settings.svelte";
  import { listen } from "@tauri-apps/api/event";
  import { NAVIGATE_EVENT } from "$lib/background";
  import { permissionGuide } from "$lib/pipeline.svelte";
  import { WELCOME_PATH, shouldShowWelcome } from "$lib/onboarding";

  let { children }: { children: Snippet } = $props();

  // Overlay windows (selector-*, region-frame, region-toolbar, region-context-button / -popup,
  // result-float, region-overlay, region-tooltip) render bare.
  const bare = $derived(
    /^\/(selector|frame|toolbar|float|overlay|context-button|context-popup|tooltip)\b/.test(
      page.url?.pathname ?? "",
    ),
  );
  let version = $state<string | null>(null);
  // The first-run guide (SPEC-010) renders full-window, without the sidebar.
  const welcome = $derived((page.url?.pathname ?? "").startsWith(WELCOME_PATH));
  /** Update status known (or failed to load): the guide waits for it (AC-010-08). */
  let updateReady = $state(false);
  /** Open the guide once per app start; leaving it via a link must not bounce back. */
  let redirected = false;

  $effect(() => {
    if (
      !redirected &&
      shouldShowWelcome({
        path: page.url?.pathname ?? "",
        bare,
        completed: settings.value?.onboarding?.completed,
        updateReady,
        updateStatus: update.view?.status,
      })
    ) {
      redirected = true;
      void goto(WELCOME_PATH, { replaceState: true });
    }
  });

  onMount(() => {
    if (bare) {
      document.body.classList.add("transparent");
      return;
    }
    settings.start().catch(() => {});
    void Promise.resolve(permissionGuide.connect()).catch(() => {}); // SPEC-002 AC-002-22
    // SPEC-020: tray menu "Cài đặt…" asks the main window to switch page.
    let stopNav: (() => void) | undefined;
    void Promise.resolve(
      listen<string>(NAVIGATE_EVENT, ({ payload }) => {
        if (typeof payload === "string" && payload.startsWith("/")) void goto(payload);
      }),
    )
      .then((stop) => (stopNav = stop))
      .catch(() => {});
    void distribution.load();
    update
      .start()
      .catch(() => {})
      .finally(() => (updateReady = true));
    getAppInfo()
      .then((i) => (version = i.version))
      .catch(() => {});
    return () => stopNav?.();
  });
</script>

{#if bare}
  {@render children()}
{:else if welcome}
  <main class="welcome" inert={update.view?.status === "required"} data-testid="welcome-shell">
    {@render children()}
  </main>
  <UpdateGate />
  <UpdateDialogs />
{:else}
  <AppShell
    {version}
    inert={update.view?.status === "required"}
    onversionclick={distribution.isStore ? undefined : () => (update.dialog = "all")}
  >
    {#snippet footer()}<VersionBadge />{/snippet}
    {#snippet banner()}<UpdateBanner />{/snippet}
    {@render children()}
  </AppShell>
  <UpdateGate />
  <UpdateDialogs />
{/if}

<!-- SPEC-025: toasts live in the main window only (not in selector / frame / toolbar / float / overlay). -->
{#if !bare}
  <Toaster />
{/if}

<style>
  .welcome {
    min-height: 100vh;
    background: var(--paper);
    color: var(--ink);
  }
</style>
