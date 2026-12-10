<script lang="ts">
  // Drawn colour picker (SPEC-036 AC-036-74/75): saturation x brightness area + hue bar, CSS gradients only.
  import { COLOR_TEXT } from "$lib/design/color-strings";
  import { HUE_GRADIENT, PICKER_RING, PICKER_RING_EDGE, SV_GRADIENT } from "$lib/design/palette";
  import { hexToHsv, hsvToHex, type Hsv } from "$lib/design/user-colors";

  let {
    value,
    onchange,
  }: {
    /** Colour shown, `#rrggbb`. */
    value: string;
    /** Every change, with the new `#rrggbb`. */
    onchange: (hex: string) => void;
  } = $props();

  let hsv = $state<Hsv>({ h: 0, s: 0, v: 0 });
  let dragging = $state<"area" | "hue" | null>(null);

  // Follow outside changes (typed code, swatch); keep the hue when it is lost (grey, black).
  $effect(() => {
    const v = value;
    if (hsvToHex(hsv) === v) return;
    const next = hexToHsv(v);
    hsv = next.s === 0 || next.v === 0 ? { ...next, h: hsv.h } : next;
  });

  const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

  function emit(next: Hsv) {
    hsv = next;
    onchange(hsvToHex(next));
  }

  function fromPointer(e: PointerEvent, el: HTMLElement) {
    const r = el.getBoundingClientRect();
    if (dragging === "hue") {
      const x = r.width ? (e.clientX - r.left) / r.width : 0;
      emit({ ...hsv, h: clamp(x, 0, 1) * 360 });
    } else {
      const x = r.width ? (e.clientX - r.left) / r.width : 0;
      const y = r.height ? (e.clientY - r.top) / r.height : 0;
      emit({ ...hsv, s: clamp(x, 0, 1) * 100, v: (1 - clamp(y, 0, 1)) * 100 });
    }
  }

  function down(kind: "area" | "hue", e: PointerEvent) {
    const el = e.currentTarget as HTMLElement;
    dragging = kind;
    try {
      el.setPointerCapture?.(e.pointerId);
    } catch {
      // Capture is only a convenience while the pointer leaves the element.
    }
    el.focus();
    fromPointer(e, el);
  }

  function move(e: PointerEvent) {
    if (dragging) fromPointer(e, e.currentTarget as HTMLElement);
  }

  function up() {
    dragging = null;
  }

  function areaKey(e: KeyboardEvent) {
    const step = e.shiftKey ? 10 : 1;
    let { s, v } = hsv;
    if (e.key === "ArrowLeft") s -= step;
    else if (e.key === "ArrowRight") s += step;
    else if (e.key === "ArrowUp") v += step;
    else if (e.key === "ArrowDown") v -= step;
    else return;
    e.preventDefault();
    emit({ ...hsv, s: clamp(s, 0, 100), v: clamp(v, 0, 100) });
  }

  function hueKey(e: KeyboardEvent) {
    const step = e.shiftKey ? 10 : 1;
    let h = hsv.h;
    if (e.key === "ArrowLeft" || e.key === "ArrowDown") h -= step;
    else if (e.key === "ArrowRight" || e.key === "ArrowUp") h += step;
    else if (e.key === "Home") h = 0;
    else if (e.key === "End") h = 360;
    else return;
    e.preventDefault();
    emit({ ...hsv, h: clamp(h, 0, 360) });
  }

  const sPct = $derived(Math.round(hsv.s));
  const vPct = $derived(Math.round(hsv.v));
</script>

<div class="picker" style:--pk-ring={PICKER_RING} style:--pk-edge={PICKER_RING_EDGE}>
  <div
    class="area"
    role="slider"
    tabindex="0"
    aria-label={COLOR_TEXT.area}
    aria-valuemin={0}
    aria-valuemax={100}
    aria-valuenow={sPct}
    aria-valuetext={COLOR_TEXT.areaValue(sPct, vPct)}
    data-testid="color-area"
    style:--pk-hue={hsvToHex({ h: hsv.h, s: 100, v: 100 })}
    style:background={SV_GRADIENT}
    onpointerdown={(e) => down("area", e)}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={up}
    onkeydown={areaKey}
  >
    <span class="knob" style:left={`${hsv.s}%`} style:top={`${100 - hsv.v}%`} style:background={value}></span>
  </div>
  <div
    class="hue"
    role="slider"
    tabindex="0"
    aria-label={COLOR_TEXT.hue}
    aria-valuemin={0}
    aria-valuemax={360}
    aria-valuenow={Math.round(hsv.h)}
    data-testid="color-hue"
    style:background={HUE_GRADIENT}
    onpointerdown={(e) => down("hue", e)}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={up}
    onkeydown={hueKey}
  >
    <span class="knob" style:left={`${(hsv.h / 360) * 100}%`} style:top="50%"></span>
  </div>
</div>

<style>
  .picker {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .area {
    position: relative;
    box-sizing: border-box;
    width: 100%;
    height: 140px;
    border-radius: 8px;
    cursor: crosshair;
    touch-action: none;
  }
  .hue {
    position: relative;
    box-sizing: border-box;
    width: 100%;
    height: 12px;
    border-radius: 6px;
    cursor: pointer;
    touch-action: none;
  }
  .area:focus-visible,
  .hue:focus-visible {
    outline: none;
    box-shadow: var(--focus);
  }
  .knob {
    position: absolute;
    width: 12px;
    height: 12px;
    box-sizing: border-box;
    margin: -6px 0 0 -6px;
    border: 2px solid var(--pk-ring);
    border-radius: 50%;
    box-shadow: 0 0 0 1px var(--pk-edge);
    pointer-events: none;
  }
</style>
