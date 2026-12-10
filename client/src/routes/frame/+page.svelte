<!-- Click-through frame drawn just outside the selected region (SPEC-001 AC-11).
     SPEC-036: colour from `--frame-color`, a 1 px halo inside the main border,
     and `data-busy` while OCR / translation takes long. Nothing here draws inside
     the region, and nothing animates unless `data-busy` is set. -->
<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { busy } from "$lib/busy.svelte";
  import { pipelineApi } from "$lib/pipeline.svelte";
  import { bindUserColors } from "$lib/design/user-colors";
  import { settings } from "$lib/settings.svelte";

  const phase = $derived(busy.phase);
  // SPEC-039 AC-039-46: a frozen translation shows a dotted border.
  const held = $derived(busy.held);

  $effect(() => bindUserColors(document.documentElement, settings.value));

  onMount(() => {
    settings.start().catch(() => {});
    busy.connect().catch(() => {});
    // The window may open while the translation is already frozen.
    void Promise.resolve(pipelineApi.state())
      .then((st) => busy.initHeld(st.status === "held"))
      .catch(() => {});
  });
  onDestroy(() => busy.disconnect());
</script>

<div
  class="frame"
  data-testid="region-frame"
  data-busy={phase === "off" ? undefined : phase}
  data-held={held ? "true" : undefined}
  aria-hidden="true"
>
  <i class="c tl"></i><i class="c tr"></i><i class="c bl"></i><i class="c br"></i>
</div>

<style>
  .frame {
    position: fixed;
    inset: 0;
    border: 2px solid color-mix(in srgb, var(--frame-color) 70%, transparent);
    /* 1 px halo (black or white, `haloFor`) just inside the border: the frame stays
       visible on a background that has the frame's own colour (AC-036-72). */
    box-shadow: inset 0 0 0 1px var(--frame-halo);
    /* 2 px: the inner edge of the 2 px border stays square, so the halo never
       reaches the corner pixels inside the region (AC-036-37). */
    border-radius: 2px;
    pointer-events: none;
  }
  .c {
    position: absolute;
    width: 14px;
    height: 14px;
    border: 3px solid var(--frame-color);
  }
  .tl {
    left: -2px;
    top: -2px;
    border-right: 0;
    border-bottom: 0;
  }
  .tr {
    right: -2px;
    top: -2px;
    border-left: 0;
    border-bottom: 0;
  }
  .bl {
    left: -2px;
    bottom: -2px;
    border-right: 0;
    border-top: 0;
  }
  .br {
    right: -2px;
    bottom: -2px;
    border-left: 0;
    border-top: 0;
  }
  /* Frozen: dotted 2 px border, nothing animates (SPEC-039 AC-039-46). */
  .frame[data-held="true"] {
    border: 2px dotted var(--frame-color);
  }
  .frame[data-held="true"] .c {
    animation: none;
  }
  /* Working: the corners breathe (opacity only, composited, no layout). */
  .frame[data-busy="processing"] .c {
    animation: breathe 1200ms ease-in-out infinite;
  }
  /* Receiving the translation: solid, full-strength border, no animation. */
  .frame[data-busy="receiving"] {
    border-color: var(--frame-color);
  }
  @keyframes breathe {
    0%,
    100% {
      opacity: 1;
    }
    50% {
      opacity: 0.35;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .frame[data-busy] .c {
      animation: none;
    }
    /* Still different from idle: a dashed border while processing. */
    .frame[data-busy="processing"] {
      border-style: dashed;
    }
  }
</style>
