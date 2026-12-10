import { t } from "../i18n/index.svelte";
// Suggested colours of Settings > Giao diện (SPEC-036 AC-036-63). Hex codes are
// allowed here (SPEC-011 AC-011-07); `.svelte` files must not contain any.

export interface NamedColor {
  name: string;
  value: string;
}

/** Frame colours: picked to stand out on light, dark, orange and busy backgrounds. */
export const FRAME_COLORS: NamedColor[] = [
  {
    get name() {
      return t("palette.orange");
    },
    value: "#f27a1e",
  },
  {
    get name() {
      return t("palette.blue");
    },
    value: "#00b7ff",
  },
  {
    get name() {
      return t("palette.green");
    },
    value: "#22c55e",
  },
  {
    get name() {
      return t("palette.pink");
    },
    value: "#ff3b9a",
  },
  {
    get name() {
      return t("palette.yellow");
    },
    value: "#ffd400",
  },
  {
    get name() {
      return t("palette.purple");
    },
    value: "#a855f7",
  },
  {
    get name() {
      return t("palette.white");
    },
    value: "#ffffff",
  },
];

export interface ColorPair {
  name: string;
  bg: string;
  fg: string;
}

/** Overlay background / text pairs, each at least 7:1. */
export const OVERLAY_PAIRS: ColorPair[] = [
  {
    get name() {
      return t("palette.white_background_black_text");
    },
    bg: "#ffffff",
    fg: "#000000",
  },
  {
    get name() {
      return t("palette.black_background_white_text");
    },
    bg: "#000000",
    fg: "#ffffff",
  },
  {
    get name() {
      return t("palette.yellow_background_black_text");
    },
    bg: "#ffd400",
    fg: "#000000",
  },
  {
    get name() {
      return t("palette.dark_blue_background_white_text");
    },
    bg: "#0b2545",
    fg: "#ffffff",
  },
  {
    get name() {
      return t("palette.cream_background_dark_brown_text");
    },
    bg: "#fff7d6",
    fg: "#1a1410",
  },
];

/** Overlay background suggestions (AC-036-52: at least 6). */
export const OVERLAY_BG_COLORS: NamedColor[] = [
  {
    get name() {
      return t("palette.white");
    },
    value: "#ffffff",
  },
  {
    get name() {
      return t("palette.black");
    },
    value: "#000000",
  },
  {
    get name() {
      return t("palette.yellow");
    },
    value: "#ffd400",
  },
  {
    get name() {
      return t("palette.dark_blue");
    },
    value: "#0b2545",
  },
  {
    get name() {
      return t("palette.cream");
    },
    value: "#fff7d6",
  },
  {
    get name() {
      return t("palette.dark_brown");
    },
    value: "#1a1410",
  },
];

/** Overlay text suggestions (AC-036-52: at least 6). */
export const OVERLAY_TEXT_COLORS: NamedColor[] = [
  {
    get name() {
      return t("palette.black");
    },
    value: "#000000",
  },
  {
    get name() {
      return t("palette.white");
    },
    value: "#ffffff",
  },
  {
    get name() {
      return t("palette.dark_brown");
    },
    value: "#1a1410",
  },
  {
    get name() {
      return t("palette.cream");
    },
    value: "#f7f3ec",
  },
  {
    get name() {
      return t("palette.yellow");
    },
    value: "#ffd400",
  },
  {
    get name() {
      return t("palette.dark_blue");
    },
    value: "#0b2545",
  },
];

/** Basic colours row of the colour popover (AC-036-74). */
export const BASIC_COLORS: NamedColor[] = [
  {
    get name() {
      return t("palette.black");
    },
    value: "#000000",
  },
  {
    get name() {
      return t("palette.white");
    },
    value: "#ffffff",
  },
  {
    get name() {
      return t("palette.gray");
    },
    value: "#808080",
  },
  {
    get name() {
      return t("palette.red");
    },
    value: "#e53935",
  },
  {
    get name() {
      return t("palette.orange");
    },
    value: "#fb8c00",
  },
  {
    get name() {
      return t("palette.yellow");
    },
    value: "#fdd835",
  },
  {
    get name() {
      return t("palette.green");
    },
    value: "#43a047",
  },
  {
    get name() {
      return t("palette.blue");
    },
    value: "#1e88e5",
  },
];

/** Gradients of the drawn picker (AC-036-79: hex lives here, not in components). */
export const HUE_GRADIENT =
  "linear-gradient(to right, #ff0000 0%, #ffff00 16.67%, #00ff00 33.33%, #00ffff 50%, #0000ff 66.67%, #ff00ff 83.33%, #ff0000 100%)";
/** Saturation (left to right) by brightness (bottom to top) over `var(--pk-hue)`. */
export const SV_GRADIENT =
  "linear-gradient(to top, #000000, #00000000), linear-gradient(to right, #ffffff, var(--pk-hue))";
/** White ring and dark edge of the picker handles. */
export const PICKER_RING = "#ffffff";
export const PICKER_RING_EDGE = "#00000066";
