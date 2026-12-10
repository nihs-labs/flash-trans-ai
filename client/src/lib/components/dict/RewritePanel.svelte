<script lang="ts">
  import { getLocale, langName, t } from "$lib/i18n/index.svelte";
  // "Gợi ý cách nói" (SPEC-041): rewrites the sentence for five contexts with
  // the local AI. Nothing runs until the button is pressed; each context is
  // made when its tab is chosen; all text from the model carries the AI label.
  import { onDestroy, onMount, untrack } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import Icon from "$lib/icons/Icon.svelte";
  import StableLabel from "$lib/components/StableLabel.svelte";
  import { createCopyFeedback } from "$lib/copy-feedback.svelte";
  import { explainer } from "$lib/explainer.svelte";
  import { pipelineApi } from "$lib/pipeline.svelte";
  import { createBusyFlag, markRanges, nextRegister, type Mark } from "$lib/rewrite.svelte";
  import {
    EVENT_REWRITE,
    MAX_REWRITE_CHARS,
    REGISTERS,
    dictApi,
    loadRegister,
    saveRegister,
    type MeaningLang,
    type Register,
    type RewriteEvent,
    type RewriteResult,
    type RewriteSupport,
    type Seg,
  } from "$lib/dictionary";
  import AiBlock from "./AiBlock.svelte";
  import ExplainFailure from "./ExplainFailure.svelte";
  import RubyText from "./RubyText.svelte";

  type Status = "idle" | "loading" | "streaming" | "done" | "error";
  interface View {
    status: Status;
    req: number | null;
    /** The `rewrite` text received so far (AC-041-32). */
    partial: string;
    result: RewriteResult | null;
    lang: string;
    code: string | null;
    /** The rewritten sentence as furigana segments, one list per line (AC-041-34). */
    lines: Seg[][] | null;
  }
  const fresh = (): View => ({
    status: "idle",
    req: null,
    partial: "",
    result: null,
    lang: "vi",
    code: null,
    lines: null,
  });
  const freshViews = () => Object.fromEntries(REGISTERS.map((r) => [r, fresh()])) as Record<Register, View>;

  let {
    source,
    explaining = false,
    furigana = true,
    meaningLang = "vi",
    busy = $bindable(false),
    onmarks,
  }: {
    /** The sentence on screen (cut at 2000 characters, trimmed). */
    source: string;
    /** The sentence explanation is still streaming (AC-041-03). */
    explaining?: boolean;
    furigana?: boolean;
    meaningLang?: MeaningLang;
    /** A request is running; the page cancels it when the sentence changes (AC-041-43). */
    busy?: boolean;
    /** Parts of the source the current suggestion changes (AC-041-36). */
    onmarks?: (marks: Mark[]) => void;
  } = $props();

  const LABEL: Record<Register, () => string> = {
    casual: () => t("dict.rewrite.register.casual"),
    colleague: () => t("dict.rewrite.register.colleague"),
    superior: () => t("dict.rewrite.register.superior"),
    email: () => t("dict.rewrite.register.email"),
    chat: () => t("dict.rewrite.register.chat"),
  };

  let support = $state<RewriteSupport | null>(null);
  let opened = $state(false);
  let register = $state<Register>(loadRegister());
  let views = $state<Record<Register, View>>(freshViews());
  let unlisten: UnlistenFn | null = null;
  /** Highest request id the backend gave back; an event above it can only be from a request still being started. */
  let maxKnown = 0;
  /** Requests of this page that were replaced: their late events (a `cancelled` above all) change nothing. */
  const stale: number[] = [];
  let generation = 0;
  const flag = createBusyFlag();
  const copy = createCopyFeedback();

  const view = $derived(views[register]);
  const working = $derived(
    REGISTERS.some((r) => views[r].status === "loading" || views[r].status === "streaming"),
  );
  const hidden = $derived(
    support === null || (!support.supported && support.reason !== "model_not_qualified"),
  );
  const jp = $derived(/[぀-ヿㇰ-ㇿｦ-ﾟ一-鿿㐀-䶿々〆ー]/.test(source));
  const length = $derived([...source].length);
  /** Why the button is off, in the order of AC-041-03, 06, 07, 08. */
  const why = $derived.by<"only_japanese" | "too_long" | "not_qualified" | "explaining" | null>(() => {
    if (!jp) return "only_japanese";
    if (length > MAX_REWRITE_CHARS) return "too_long";
    if (support?.reason === "model_not_qualified") return "not_qualified";
    return explaining ? "explaining" : null;
  });
  const marks = $derived(
    view.status === "done" && view.result ? markRanges(source, view.result.changes) : [],
  );
  const model = $derived(view.result?.model || support?.model || "");

  $effect(() => {
    busy = working;
    flag.set(working);
  });
  $effect(() => {
    onmarks?.(marks);
  });

  /** Name of the explanation language inside a sentence: Vietnamese writes it with a small letter. */
  function languageName(code: string): string {
    const name = langName(code as "vi" | "en" | "ja");
    return getLocale() === "vi" ? name.charAt(0).toLocaleLowerCase("vi") + name.slice(1) : name;
  }

  async function loadSupport() {
    try {
      support = (await dictApi.rewriteSupport()) ?? null;
    } catch {
      support = null;
    }
  }

  // The explanation model can change while the page is open (SPEC-045).
  $effect(() => {
    void explainer.support;
    untrack(() => void loadSupport());
  });

  let shownFor = untrack(() => source);
  $effect(() => {
    const s = source;
    if (s === shownFor) return;
    shownFor = s;
    views = freshViews();
    opened = false;
  });

  async function start(r: Register, regenerate = false) {
    const mine = ++generation;
    // The request a tab had is replaced: its late events (the backend's
    // `cancelled` of A when A -> B -> A is quick) must not touch the new one.
    const drop = (o: Register) => {
      const old = views[o].req;
      if (old !== null) stale.push(old);
    };
    for (const o of REGISTERS) {
      if (o !== r && views[o].status !== "done") {
        drop(o);
        views[o] = fresh();
      }
    }
    drop(r);
    views[r] = { ...fresh(), status: "loading" };
    const forSource = source;
    try {
      const req = await dictApi.rewrite(forSource, r, regenerate);
      maxKnown = Math.max(maxKnown, req);
      if (mine !== generation || forSource !== source) {
        stale.push(req); // replaced while it was being started
      } else if (views[r].status !== "idle") {
        views[r].req = req;
      }
    } catch {
      views[r] = { ...fresh(), status: "error", code: "rewrite_failed" };
    }
  }

  function press() {
    opened = true;
    if (view.status === "idle") void start(register);
  }

  function choose(r: Register) {
    register = r;
    saveRegister(r);
    if (view.status === "idle") void start(r);
  }

  function onkey(e: KeyboardEvent) {
    const next = nextRegister(register, e.key);
    if (!next) return;
    e.preventDefault();
    choose(next);
    document.getElementById(`rewrite-tab-${next}`)?.focus();
  }

  async function pauseAndRetry() {
    await pipelineApi.pause().catch(() => {});
    void start(register, true);
  }

  async function loadLines(r: Register, text: string) {
    try {
      const parts = await Promise.all(
        text.split("\n").map((line) => (line.trim() ? dictApi.analyze(line, meaningLang) : null)),
      );
      if (views[r].result?.rewrite !== text) return;
      views[r].lines = parts.map((a) => a?.tokens.flatMap((tk) => tk.furigana) ?? []);
    } catch {
      /* the plain text stays */
    }
  }

  function onEvent(ev: RewriteEvent) {
    // Only the sentence on screen, and only the request this tab started (AC-041-43, 46).
    if (ev.key !== source) return;
    const v = views[ev.register];
    if (!v || v.status === "idle") return;
    if (stale.includes(ev.req)) return;
    // A plain `cancelled` can only be the end of an older request: the one this tab is still
    // starting is not cancelled by anything the page does (A -> B -> A race).
    if (ev.phase === "cancelled" && !ev.code && v.req === null) return;
    if (v.req !== null ? ev.req !== v.req : ev.req <= maxKnown) return;
    maxKnown = Math.max(maxKnown, ev.req);
    v.req = ev.req;
    v.lang = ev.lang;
    if (ev.phase === "streaming") {
      v.status = "streaming";
      v.partial = ev.data?.rewrite ?? v.partial;
    } else if (ev.phase === "done" && ev.data) {
      v.status = "done";
      v.result = ev.data as RewriteResult;
      if (v.result.rewrite) void loadLines(ev.register, v.result.rewrite);
    } else if (ev.phase === "error") {
      v.status = "error";
      v.code = ev.code ?? ev.message ?? "rewrite_failed";
    } else if (ev.phase === "cancelled") {
      // Preempted by a translation: say so; any other cancel just resets the tab.
      if (ev.code) {
        v.status = "error";
        v.code = ev.code;
      } else {
        views[ev.register] = fresh();
      }
    }
  }

  onMount(async () => {
    unlisten = await listen<RewriteEvent>(EVENT_REWRITE, ({ payload }) => onEvent(payload));
  });

  onDestroy(() => {
    unlisten?.();
    flag.destroy();
    // Leaving the page stops the AI (AC-041-44).
    if (working) dictApi.rewriteCancel().catch(() => {});
  });

  const announce = $derived(view.status === "done" ? (view.result?.rewrite ?? "") : "");
</script>

{#if !hidden}
  <section class="rewrite" data-testid="rewrite-panel">
    <div class="head">
      <button class="btn" type="button" data-testid="rewrite-button" disabled={why !== null} onclick={press}>
        {t("dict.rewrite.button")}
      </button>
      {#if why}
        <span class="why" data-testid="rewrite-why">
          {#if why === "only_japanese"}
            {t("dict.rewrite.only_japanese")}
          {:else if why === "too_long"}
            {t("dict.rewrite.too_long", { max: MAX_REWRITE_CHARS })}
          {:else if why === "not_qualified"}
            {t("dict.rewrite.not_qualified")}
            {#if support?.suggest?.length}
              {t("dict.rewrite.try_model", { model: support.suggest[0].name })}
              <a href="/models?filter=translate">{t("app_shell.library")}</a>
            {/if}
          {:else}
            {t("dict.rewrite.explaining")}
          {/if}
        </span>
      {/if}
    </div>

    {#if opened}
      <AiBlock label={t("dict.rewrite.title")} streaming={view.status === "streaming"}>
        <div class="tabs" role="tablist" aria-label={t("dict.rewrite.tabs")} data-testid="rewrite-tabs">
          {#each REGISTERS as r (r)}
            <button
              type="button"
              role="tab"
              id="rewrite-tab-{r}"
              class="tab"
              aria-selected={register === r}
              tabindex={register === r ? 0 : -1}
              data-testid="rewrite-tab-{r}"
              onclick={() => choose(r)}
              onkeydown={onkey}
            >
              {LABEL[r]()}
            </button>
          {/each}
        </div>

        <div
          class="result"
          role="tabpanel"
          aria-labelledby="rewrite-tab-{register}"
          data-testid="rewrite-result"
        >
          {#if view.status === "loading" || view.status === "streaming"}
            {#if view.status === "streaming"}
              <p class="jp text" lang="ja" data-testid="rewrite-partial">{view.partial}</p>
            {/if}
          {:else if view.status === "error"}
            <ExplainFailure
              code={view.code ?? "rewrite_failed"}
              onretry={() => start(register, true)}
              onpause={pauseAndRetry}
            />
          {:else if view.status === "done" && view.result}
            {@const res = view.result}
            {#if res.unchanged}
              <p class="unchanged" data-testid="rewrite-unchanged">{t("dict.rewrite.unchanged")}</p>
            {:else if res.rewrite}
              <p class="jp text" lang="ja" data-testid="rewrite-text">
                {#if view.lines}
                  {#each view.lines as segs, li (li)}{#if li > 0}<br />{/if}<RubyText
                      {segs}
                      ruby={furigana}
                    />{/each}
                {:else}
                  {#each res.rewrite.split("\n") as line, li (li)}{#if li > 0}<br />{/if}{line}{/each}
                {/if}
              </p>
            {/if}
            {#if res.explanation}
              <p class="explain" data-testid="rewrite-explanation">{res.explanation}</p>
            {:else if res.failed.includes("explanation")}
              <p class="muted" data-testid="rewrite-explanation-missing">
                {t("dict.rewrite.explanation_missing", { language: languageName(view.lang) })}
              </p>
            {/if}
            {#if res.changes.length}
              <ul class="changes" aria-label={t("dict.rewrite.changes")} data-testid="rewrite-changes">
                {#each res.changes as c, i (i)}
                  <li>
                    <span class="jp" lang="ja">{c.from}</span> →
                    <span class="jp" lang="ja">{c.to}</span>{#if c.note}:
                      <span id="rewrite-note-{i}" data-testid="rewrite-note">{c.note}</span>{/if}
                  </li>
                {/each}
              </ul>
            {/if}
            <div class="actions">
              {#if res.rewrite && !res.unchanged}
                <button
                  class="btn"
                  type="button"
                  data-testid="rewrite-copy"
                  onclick={() => copy.copy(res.rewrite ?? "")}
                >
                  <Icon name="copy" size={16} /><StableLabel
                    text={copy.phase === "copied" ? t("dict.rewrite.copied") : t("dict.rewrite.copy")}
                    options={[t("dict.rewrite.copy"), t("dict.rewrite.copied")]}
                  />
                </button>
              {/if}
              <button
                class="btn"
                type="button"
                data-testid="rewrite-regenerate"
                onclick={() => start(register, true)}
              >
                {t("dict.rewrite.regenerate")}
              </button>
              <span class="model" data-testid="rewrite-model">{t("dict.rewrite.model", { model })}</span>
            </div>
          {/if}
          <!-- Shown after 300 ms of work, kept 400 ms after it ended (AC-041-38). -->
          {#if flag.shown}
            <span class="busy" data-testid="rewrite-spinner" role="status">
              <span class="spin"><Icon name="spinner" size={14} stroke={2} /></span>
              {t("dict.rewrite.creating")}
            </span>
          {/if}
          {#if view.status === "streaming"}
            <span class="model" data-testid="rewrite-model">{t("dict.rewrite.model", { model })}</span>
          {/if}
          <span class="sr" aria-live="polite" data-testid="rewrite-live">{announce}</span>
        </div>
      </AiBlock>
    {/if}
  </section>
{/if}

<style>
  .rewrite {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .head {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 12px;
    align-items: center;
  }
  .btn {
    min-height: 32px;
  }
  .why {
    font-size: 13px;
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }
  .why a {
    color: var(--amber-ink);
  }
  .tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .tab {
    font: inherit;
    font-size: 12.5px;
    padding: 5px 11px;
    min-height: 32px;
    border-radius: 999px;
    border: 1px solid var(--line-2);
    background: var(--surface);
    color: var(--ink-2);
    cursor: pointer;
  }
  .tab[aria-selected="true"] {
    background: var(--ink);
    color: var(--on-ink);
    border-color: var(--ink);
  }
  .result {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .text {
    margin: 0;
    font-size: 17px;
    line-height: 1.9;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .explain,
  .unchanged,
  .muted {
    margin: 0;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .muted,
  .model {
    font-size: 12.5px;
    color: var(--muted);
  }
  .changes {
    margin: 0;
    padding-left: 18px;
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13.5px;
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  .busy {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    font-size: 12.5px;
    color: var(--ink-2);
  }
  .spin {
    display: inline-flex;
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none;
    }
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
</style>
