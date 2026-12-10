<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Release notes "Có gì mới" (SPEC-013 AC-15..19). Text is rendered with
  // normal interpolation only — never raw HTML — so server content stays text.
  import { onMount } from "svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import { ITEM_LABELS, pick, updateApi, type ReleaseNote } from "$lib/update.svelte";

  type Mode = "before" | "required" | "after" | "all";

  let {
    mode,
    current,
    latest = null,
    from = null,
    oninstall,
    onclose,
  }: {
    mode: Mode;
    current: string;
    latest?: string | null;
    /** Version updated from (mode "after"). */
    from?: string | null;
    oninstall?: () => void;
    onclose: () => void;
  } = $props();

  let notes = $state<ReleaseNote[] | null>(null);
  let failed = $state(false);
  let limit = $state(20);

  const range = $derived.by(() => {
    if (mode === "before" || mode === "required") return { after: current, upto: latest };
    if (mode === "after") return { after: from, upto: current };
    return { after: null, upto: null };
  });

  const title = $derived(
    mode === "after"
      ? t("release_notes_dialog.updated_to", { current })
      : mode === "all"
        ? t("app_shell.version_history")
        : t("release_notes_dialog.what_s_new_in", { latest }),
  );
  const subtitle = $derived(
    mode === "after"
      ? t("release_notes_dialog.from_here_s_what_changed", { from })
      : mode === "all"
        ? t("release_notes_dialog.you_re_on", { current })
        : notes?.length
          ? t("release_notes_dialog.you_re_on_2", { current, count: notes.length })
          : t("release_notes_dialog.you_re_on", { current }),
  );

  async function load() {
    failed = false;
    try {
      notes = await updateApi.releases(range.after, range.upto);
    } catch {
      failed = true;
    }
  }

  onMount(load);

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape" && mode !== "required") onclose();
  }
</script>

<svelte:window {onkeydown} />

<div class="scrim">
  <div class="modal" role="dialog" aria-modal="true" aria-labelledby="rn-title" data-testid="release-notes">
    <div class="head">
      <div class="badge"><Icon name="gift" size={22} stroke={1.8} /></div>
      <div>
        <h2 id="rn-title">{title}</h2>
        <div class="subt">{subtitle}</div>
      </div>
      {#if mode !== "required"}
        <button class="x" aria-label={t("common.close")} onclick={onclose}>
          <Icon name="close" size={18} stroke={1.9} />
        </button>
      {/if}
    </div>

    <div class="scroll">
      {#if failed}
        <div class="rel">
          <p class="err">{t("release_notes_dialog.couldn_t_load_the_release")}</p>
          <button class="btn" onclick={load}>
            <Icon name="refresh" size={16} />{t("common.try_again")}
          </button>
        </div>
      {:else if notes === null}
        <div class="rel"><p class="muted">{t("release_notes_dialog.loading")}</p></div>
      {:else}
        {#each notes.slice(0, limit) as n, i (n.version)}
          <div class="rel" class:older={i > 0} data-testid="release">
            <div class="rel-head">
              <b>{n.version}</b><span>{n.date}</span>
              {#if n.version === current}<span class="cur">{t("model_card.in_use")}</span>{/if}
            </div>
            {#if pick(n.summary)}<p>{pick(n.summary)}</p>{/if}
            <ul>
              {#each n.items as it, j (j)}
                <li>
                  <span class="kind {it.type}">{ITEM_LABELS[it.type] ?? it.type}</span><span>
                    {pick(it.text)}
                  </span>
                </li>
              {/each}
            </ul>
          </div>
        {/each}
        {#if mode === "all" && notes.length > limit}
          <div class="rel">
            <button class="btn" onclick={() => (limit += 20)}>{t("release_notes_dialog.show_more")}</button>
          </div>
        {/if}
      {/if}
    </div>

    <div class="foot">
      {#if mode === "before"}
        <span>{t("release_notes_dialog.models_and_settings_are_kept")}</span>
        <div class="acts">
          <button class="btn" onclick={onclose}>{t("release_notes_dialog.later")}</button>
          <button class="btn primary" onclick={oninstall}>
            <Icon name="update" size={16} />{t("release_notes_dialog.update")}
          </button>
        </div>
      {:else if mode === "required"}
        <span>{t("release_notes_dialog.models_and_settings_are_kept")}</span>
        <button class="btn primary" onclick={oninstall}>
          <Icon name="update" size={16} />{t("release_notes_dialog.update_now")}
        </button>
      {:else if mode === "after"}
        <span></span>
        <button class="btn primary" onclick={onclose}>{t("release_notes_dialog.get_started")}</button>
      {:else}
        <span></span>
        <button class="btn" onclick={onclose}>{t("common.close")}</button>
      {/if}
    </div>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 60;
    display: grid;
    place-items: center;
    padding: 24px;
    background: var(--scrim);
  }
  .modal {
    width: min(540px, 100%);
    max-height: calc(100vh - 48px);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 18px;
    box-shadow: var(--shadow-lg);
  }
  .scroll {
    flex: 1 1 auto;
    min-height: 0;
    overflow-y: auto;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .head,
  .foot {
    flex: none;
  }
  .foot {
    flex-wrap: wrap;
  }
  .head {
    display: flex;
    gap: 14px;
    align-items: center;
    padding: 20px 22px 14px;
  }
  .badge {
    width: 40px;
    height: 40px;
    border-radius: 11px;
    background: var(--amber);
    color: var(--on-amber);
    display: grid;
    place-items: center;
    flex: none;
  }
  h2 {
    margin: 0;
    font-size: 18px;
  }
  .subt {
    font-size: 12.5px;
    color: var(--muted);
  }
  .x {
    margin-left: auto;
    width: 32px;
    height: 32px;
    border-radius: 9px;
    border: 0;
    background: transparent;
    color: var(--muted);
    display: grid;
    place-items: center;
    cursor: pointer;
  }
  .rel {
    padding: 14px 22px;
    border-top: 1px solid var(--line);
  }
  .rel.older {
    opacity: 0.85;
  }
  .rel-head {
    display: flex;
    align-items: baseline;
    gap: 10px;
    margin-bottom: 4px;
  }
  .rel-head b {
    font-size: 15px;
    font-variant-numeric: tabular-nums;
  }
  .rel-head span {
    font-size: 12px;
    color: var(--muted);
  }
  .rel-head .cur {
    margin-left: auto;
    font-size: 10.5px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--teal-soft);
    color: var(--teal-ink);
  }
  .rel p {
    margin: 2px 0 10px;
    font-size: 13px;
    color: var(--ink-2);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 8px;
  }
  li {
    display: grid;
    grid-template-columns: 74px minmax(0, 1fr);
    gap: 10px;
    font-size: 13px;
    line-height: 1.5;
  }
  .kind {
    font-size: 10.5px;
    font-weight: 600;
    padding: 2px 0;
    border-radius: 6px;
    text-align: center;
    height: max-content;
  }
  .kind.new {
    background: var(--amber-soft);
    color: var(--amber-ink);
  }
  .kind.improved {
    background: var(--teal-soft);
    color: var(--teal-ink);
  }
  .kind.fixed {
    background: var(--surface-2);
    color: var(--ink-2);
    border: 1px solid var(--line);
  }
  .foot {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    padding: 14px 22px 18px;
    border-top: 1px solid var(--line);
    font-size: 12px;
    color: var(--muted);
  }
  .acts {
    display: flex;
    gap: 8px;
  }
  .err {
    color: var(--rose);
  }
  .muted {
    color: var(--muted);
  }
</style>
