import { t } from "../i18n/index.svelte";
// Text of the colour popover in one place (SPEC-036 §6.6) so SPEC-030 can move it to `t()`.
export const COLOR_TEXT = {
  swatchName: (label: string, hex: string, isDefault: boolean) =>
    isDefault ? t("color_strings.default", { label, hex }) : `${label}: ${hex}`,
  get suggested() {
    return t("color_strings.suggested_colors");
  },
  get basic() {
    return t("color_strings.basic_colors");
  },
  get hue() {
    return t("color_strings.hue");
  },
  get area() {
    return t("color_strings.saturation_and_brightness");
  },
  areaValue: (s: number, v: number) => t("color_strings.saturation_brightness", { s, v }),
  get code() {
    return t("color_strings.color_code");
  },
  get reset() {
    return t("color_strings.default_2");
  },
} as const;
