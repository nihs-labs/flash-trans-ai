<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Stroke order from KanjiVG (AC-014-14): strokes drawn one after another with
  // their numbers, a replay button, and a static drawing for reduced motion.
  import Icon from "$lib/icons/Icon.svelte";

  let { paths, literal }: { paths: string[]; literal: string } = $props();

  const reduced =
    typeof window !== "undefined" && window.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true;
  let run = $state(0);
  const STROKE_MS = 550;

  /** Start point of a path ("M32.13,12.15…") for its number label. */
  function start(d: string): [number, number] {
    const m = d.match(/^[Mm]\s*(-?[\d.]+)[ ,](-?[\d.]+)/);
    return m ? [Number(m[1]), Number(m[2])] : [0, 0];
  }
</script>

<figure class="strokes" data-testid="kanji-strokes" data-animated={!reduced}>
  {#key run}
    <svg viewBox="0 0 109 109" role="img" aria-label={t("dict.stroke_order_of", { literal })}>
      <g class="guide"><path d="M54.5 4v101M4 54.5h101" /></g>
      {#each paths as d, i (i)}
        <path
          {d}
          class="stroke"
          class:animate={!reduced}
          pathLength="1"
          style="animation-delay: {i * STROKE_MS}ms; animation-duration: {STROKE_MS}ms"
          data-testid="stroke"
        />
      {/each}
      {#each paths as d, i (i)}
        {@const [x, y] = start(d)}
        <text x={x - 4} y={y - 2} class="num" data-testid="stroke-number">{i + 1}</text>
      {/each}
    </svg>
  {/key}
  {#if !reduced}
    <button class="btn" type="button" onclick={() => run++}>
      <Icon name="replay" size={15} />{t("dict.replay")}
    </button>
  {/if}
</figure>

<style>
  .strokes {
    margin: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
  }
  svg {
    width: min(220px, 100%);
    height: auto;
    aspect-ratio: 1;
    background: var(--surface-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
  }
  .guide path {
    stroke: var(--line);
    stroke-dasharray: 3 3;
    fill: none;
  }
  .stroke {
    fill: none;
    stroke: var(--ink);
    stroke-width: 3.2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .stroke.animate {
    stroke-dasharray: 1;
    stroke-dashoffset: 1;
    animation-name: draw;
    animation-timing-function: linear;
    animation-fill-mode: forwards;
  }
  @keyframes draw {
    to {
      stroke-dashoffset: 0;
    }
  }
  .num {
    font-size: 7px;
    fill: var(--amber-ink);
    font-weight: 700;
  }
</style>
