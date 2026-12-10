<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Settings > Mạng: proxy of the company network (SPEC-027 AC-027-69..71).
  // The password is typed here, sent once, and never shown again.
  import { onMount } from "svelte";
  import Segmented from "$lib/components/Segmented.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import {
    DEFAULT_BYPASS,
    networkApi,
    proxyFieldError,
    testMessage,
    type PasswordChange,
    type ProxyField,
    type ProxyInput,
    type ProxyKind,
    type ProxyMode,
    type ProxyView,
    type TestResult,
  } from "$lib/network";

  let { os = "" }: { os?: string } = $props();

  let saved = $state<ProxyView | null>(null);
  let mode = $state<ProxyMode>("system");
  let kind = $state<ProxyKind>("http");
  let host = $state("");
  let port = $state("");
  let username = $state("");
  let password = $state("");
  let clearPassword = $state(false);
  let bypass = $state(DEFAULT_BYPASS);
  let errors = $state<Partial<Record<ProxyField, string>>>({});
  let testing = $state(false);
  let result = $state<TestResult | null>(null);
  let failed = $state(false);

  function fill(v: ProxyView) {
    saved = v;
    mode = v.mode;
    kind = v.kind;
    host = v.host;
    port = v.port ? String(v.port) : "";
    username = v.username;
    bypass = v.bypass || DEFAULT_BYPASS;
    password = "";
    clearPassword = false;
  }

  onMount(async () => {
    try {
      fill(await networkApi.get());
    } catch {
      /* no backend: keep the defaults */
    }
  });

  const hasPassword = $derived(!!saved?.has_password && !clearPassword);

  function draft(): ProxyInput {
    const n = port.trim() === "" ? 0 : Number(port.trim());
    return { mode, kind, host: host.trim(), port: Number.isFinite(n) ? n : -1, username, bypass };
  }

  function passwordChange(): PasswordChange {
    if (password) return { action: "set", value: password };
    if (clearPassword) return { action: "clear" };
    return { action: "keep" };
  }

  async function save() {
    errors = {};
    failed = false;
    try {
      fill(await networkApi.set(draft(), passwordChange()));
    } catch (e) {
      const f = proxyFieldError(e);
      if (f) errors = { [f.field]: f.text };
      else failed = true;
    }
  }

  /** "Tự động" and "Không dùng" need no fields: save at once. */
  async function pickMode(m: ProxyMode) {
    mode = m;
    result = null;
    if (m !== "manual") await save();
  }

  async function runTest() {
    testing = true;
    result = null;
    try {
      result = await networkApi.test(draft(), passwordChange());
    } catch (e) {
      const f = proxyFieldError(e);
      if (f) errors = { [f.field]: f.text };
      else result = { ok: false, kind: "offline" };
    } finally {
      testing = false;
    }
  }
</script>

<section class="set" id="network" data-testid="network-settings">
  <h2><Icon name="update" size={18} />{t("network_section.network")}</h2>
  <div class="row">
    <div>
      <div class="t">{t("network_section.proxy")}</div>
      <div class="d">
        {t("network_section.use_this_when_your_network")}
      </div>
    </div>
    <Segmented
      label={t("network_section.proxy")}
      value={mode}
      options={[
        { value: "system", label: t("network_section.automatic_follow_the_system") },
        { value: "none", label: t("network_section.no_proxy") },
        { value: "manual", label: t("network_section.manual") },
      ]}
      onchange={pickMode}
    />
  </div>

  {#if mode === "system" && os === "linux"}
    <p class="note" data-testid="proxy-linux-note">
      {t("network_section.on_linux_the_app_reads")}
    </p>
  {/if}

  {#if mode === "manual"}
    <div class="row" data-testid="proxy-manual">
      <div class="t">{t("network_section.type")}</div>
      <select
        class="box"
        aria-label={t("network_section.proxy_type")}
        value={kind}
        onchange={(e) => (kind = (e.currentTarget as HTMLSelectElement).value as ProxyKind)}
      >
        <option value="http">{t("network_section.http")}</option>
        <option value="socks5">{t("network_section.socks5")}</option>
      </select>
    </div>
    <div class="row">
      <div class="t">{t("network_section.host")}</div>
      <div>
        <input
          class="box"
          aria-label={t("network_section.proxy_host")}
          placeholder={t("network_section.proxy_company_local")}
          autocomplete="off"
          bind:value={host}
        />
        {#if errors.host}<p class="err" role="alert" data-testid="err-host">{errors.host}</p>{/if}
      </div>
    </div>
    <div class="row">
      <div class="t">{t("network_section.port")}</div>
      <div>
        <input
          class="box"
          aria-label={t("network_section.proxy_port")}
          inputmode="numeric"
          placeholder="8080"
          autocomplete="off"
          bind:value={port}
        />
        {#if errors.port}<p class="err" role="alert" data-testid="err-port">{errors.port}</p>{/if}
      </div>
    </div>
    <div class="row">
      <div class="t">
        {t("network_section.user_name")} <span class="opt">{t("network_section.optional")}</span>
      </div>
      <div>
        <input
          class="box"
          aria-label={t("network_section.proxy_user_name")}
          autocomplete="off"
          bind:value={username}
        />
        {#if errors.username}<p class="err" role="alert" data-testid="err-username">{errors.username}</p>{/if}
      </div>
    </div>
    <div class="row">
      <div class="t">
        {t("network_section.password")} <span class="opt">{t("network_section.optional")}</span>
      </div>
      <div>
        {#if hasPassword && !password}
          <div class="saved" data-testid="password-saved">
            <span>{t("network_section.saved")}</span>
            <button
              class="btn ghost"
              type="button"
              data-testid="password-clear"
              onclick={() => (clearPassword = true)}
            >
              {t("network_section.clear_password")}
            </button>
          </div>
        {:else}
          <input
            class="box"
            type="password"
            aria-label={t("network_section.proxy_password")}
            autocomplete="new-password"
            bind:value={password}
          />
        {/if}
        {#if kind === "http" && (password || hasPassword)}
          <p class="d" data-testid="http-password-note">
            {t("network_section.the_http_proxy_password_is")}
          </p>
        {/if}
      </div>
    </div>
    <div class="row">
      <div class="t">{t("network_section.don_t_use_the_proxy")}</div>
      <input
        class="box"
        aria-label={t("network_section.don_t_use_the_proxy")}
        autocomplete="off"
        bind:value={bypass}
      />
    </div>
  {/if}

  <div class="row actions">
    <div>
      {#if result}
        <p class="d" class:okline={result.ok} role="status" data-testid="proxy-test-result">
          {testMessage(result)}
        </p>
      {/if}
      {#if failed}<p class="err" role="alert">{t("network_section.couldn_t_save_the_proxy")}</p>{/if}
    </div>
    <div class="btns">
      <button class="btn" type="button" data-testid="proxy-test" disabled={testing} onclick={runTest}>
        {testing ? t("model_card.checking") : t("network_section.test_connection")}
      </button>
      {#if mode === "manual"}
        <button class="btn primary" type="button" data-testid="proxy-save" onclick={save}>
          {t("glossary_dialog.save")}
        </button>
      {/if}
    </div>
  </div>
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
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(220px, 280px);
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
  .opt {
    font-weight: 400;
    font-size: 12px;
    color: var(--muted);
  }
  .d,
  .note {
    font-size: 12px;
    color: var(--muted);
    margin: 2px 0 0;
    line-height: 1.45;
  }
  .note {
    padding: 8px 18px;
    border-top: 1px solid var(--line);
  }
  .okline {
    color: var(--teal);
  }
  .t,
  .d,
  .note,
  .err {
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .err {
    margin: 6px 0 0;
    font-size: 12.5px;
    color: var(--red, var(--amber-ink));
  }
  .box {
    font: inherit;
    font-size: 13px;
    padding: 7px 10px;
    border-radius: 10px;
    border: 1px solid var(--line-2);
    background: var(--surface);
    color: var(--ink);
    width: 100%;
  }
  .saved {
    display: flex;
    gap: 10px;
    align-items: center;
    flex-wrap: wrap;
    font-size: 13px;
  }
  .actions {
    grid-template-columns: minmax(0, 1fr) auto;
  }
  .btns {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  @media (max-width: 639.98px) {
    .row,
    .actions {
      grid-template-columns: minmax(0, 1fr);
      gap: 8px;
    }
  }
</style>
