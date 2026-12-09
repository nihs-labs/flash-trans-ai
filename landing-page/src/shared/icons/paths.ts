// FlashTransAI icon set (SPEC-011): drawn in-house on a 24px grid, 1.75px
// rounded strokes. No third-party icon library (AC-011-01).

export type IconPart =
  | { tag: "path"; d: string; fill?: boolean }
  | { tag: "circle"; cx: number; cy: number; r: number }
  | { tag: "rect"; x: number; y: number; width: number; height: number; rx: number };

const p = (d: string): IconPart => ({ tag: "path", d });
const c = (cx: number, cy: number, r: number): IconPart => ({ tag: "circle", cx, cy, r });
const r = (x: number, y: number, width: number, height: number, rx: number): IconPart => ({
  tag: "rect",
  x,
  y,
  width,
  height,
  rx,
});

export const ICONS = {
  translate: [
    p(
      "M3 19.5l4-11 4 11M4.4 15.6h5.2M13.5 5h7M17 3.5V5M14.5 12.5c2.8-1.2 4.8-3.8 5.4-7.5M15.5 8.5c1.1 2.2 2.7 3.8 5 4.8",
    ),
  ],
  region: [
    p(
      "M4 9V5.5A1.5 1.5 0 0 1 5.5 4H9M15 4h3.5A1.5 1.5 0 0 1 20 5.5V9M20 15v3.5a1.5 1.5 0 0 1-1.5 1.5H15M9 20H5.5A1.5 1.5 0 0 1 4 18.5V15M9.5 12h5M12 9.5v5",
    ),
  ],
  layers: [p("M12 3.5l8 4.3-8 4.3-8-4.3zM4 12.2l8 4.3 8-4.3M4 16.4l8 4.3 8-4.3")],
  sliders: [p("M4 7h8.5M16.5 7H20M4 17h2.5M10.5 17H20"), c(14.5, 7, 2), c(8.5, 17, 2)],
  download: [p("M12 4v11M7.5 10.5L12 15l4.5-4.5M5 20h14")],
  power: [p("M12 3.5v8M7.2 6.8a7 7 0 1 0 9.6 0")],
  pause: [p("M9 6.5v11M15 6.5v11")],
  // SPEC-039: "Đóng băng bản dịch" (six arms with tips).
  snowflake: [
    p("M12 3.5v17M4.6 7.75l14.8 8.5M19.4 7.75l-14.8 8.5M9.6 5.3L12 7.7l2.4-2.4M9.6 18.7l2.4-2.4 2.4 2.4"),
  ],
  play: [p("M8 5.8v12.4a.8.8 0 0 0 1.2.7l9.6-6.2a.8.8 0 0 0 0-1.4L9.2 5.1A.8.8 0 0 0 8 5.8z")],
  edit: [p("M5 19l.9-4L16.2 4.7a1.8 1.8 0 0 1 2.6 0l.5.5a1.8 1.8 0 0 1 0 2.6L9 18.1zM14.5 6.5l3 3")],
  close: [p("M6.5 6.5l11 11M17.5 6.5l-11 11")],
  trash: [p("M5 7h14M10 7V5h4v2M7 7l.9 12.1a1 1 0 0 0 1 .9h6.2a1 1 0 0 0 1-.9L17 7")],
  check: [p("M5 12.5l4.5 4.5L19 7.5")],
  alert: [p("M12 4.5l8.5 15h-17zM12 10v4.2M12 17h.01")],
  chip: [r(5, 7, 14, 10, 2), p("M8.5 4v3M12 4v3M15.5 4v3M8.5 17v3M12 17v3M15.5 17v3")],
  disk: [
    p(
      "M4 14.5L6.4 6.2A1 1 0 0 1 7.4 5.5h9.2a1 1 0 0 1 1 .7L20 14.5M4 14.5h16v4a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1zM16.5 17h.01",
    ),
  ],
  scan: [p("M4 8V5h3M17 5h3v3M20 16v3h-3M7 19H4v-3M8 10h8M8 14h5")],
  keyboard: [r(3, 6.5, 18, 11, 2), p("M7 10.2h.01M10.3 10.2h.01M13.7 10.2h.01M17 10.2h.01M8 14h8")],
  "arrow-right": [p("M5 12h14M13 6l6 6-6 6")],
  "arrow-left": [p("M19 12H5M11 6l-6 6 6 6")],
  refresh: [p("M19 8.5A7.5 7.5 0 0 0 5.2 9M5 15.5A7.5 7.5 0 0 0 18.8 15M19 4.5v4h-4M5 19.5v-4h4")],
  eye: [p("M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"), c(12, 12, 2.5)],
  "eye-off": [
    p(
      "M4 4l16 16M9.9 6A9.6 9.6 0 0 1 12 5.5c6 0 9.5 6.5 9.5 6.5a17 17 0 0 1-2.6 3.4M6.6 7.3A16 16 0 0 0 2.5 12S6 18.5 12 18.5a9.3 9.3 0 0 0 4.1-.9M10.2 10.3a2.5 2.5 0 0 0 3.5 3.5",
    ),
  ],
  sun: [
    c(12, 12, 3.6),
    p(
      "M12 3.5v1.8M12 18.7v1.8M3.5 12h1.8M18.7 12h1.8M6 6l1.3 1.3M16.7 16.7L18 18M6 18l1.3-1.3M16.7 7.3L18 6",
    ),
  ],
  moon: [p("M19.5 14.6A7.6 7.6 0 0 1 9.4 4.5a7.6 7.6 0 1 0 10.1 10.1z")],
  auto: [c(12, 12, 7.8), { tag: "path", d: "M12 4.2a7.8 7.8 0 0 1 0 15.6z", fill: true }],
  timer: [c(12, 13.2, 7.3), p("M12 9.3v4.2l2.8 1.8M9.6 3.2h4.8")],
  overlay: [r(3.5, 5, 17, 10, 1.5), p("M7 19h10M7.5 9h9M7.5 11.8h5.5")],
  update: [c(12, 12, 8.5), p("M12 16V8.2M8.6 11.4L12 8l3.4 3.4")],
  exit: [p("M14 4.5H6.5a1 1 0 0 0-1 1v13a1 1 0 0 0 1 1H14M10 12h10M16.5 8.5L20 12l-3.5 3.5")],
  gift: [
    r(4, 9, 16, 11, 1.5),
    p("M3 9h18M12 9v11M12 9S10.6 4.5 8.2 4.5a2.2 2.2 0 0 0 0 4.4M12 9s1.4-4.5 3.8-4.5a2.2 2.2 0 0 1 0 4.4"),
  ],
  monitor: [r(3.5, 4.5, 17, 11.5, 1.5), p("M9 20h6M12 16v4")],
  book: [
    p("M4 5.6c2.6-1 5.4-1 8 .6 2.6-1.6 5.4-1.6 8-.6v13c-2.6-1-5.4-1-8 .6-2.6-1.6-5.4-1.6-8-.6zM12 6.2v13.2"),
  ],
  search: [c(10.5, 10.5, 6), p("M15 15l5 5")],
  copy: [r(8.5, 8.5, 11, 11, 2), p("M15.5 5.5V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v9.5a1 1 0 0 0 1 1h.5")],
  minus: [p("M6 12h12")],
  grip: [c(9, 7, 0.6), c(15, 7, 0.6), c(9, 12, 0.6), c(15, 12, 0.6), c(9, 17, 0.6), c(15, 17, 0.6)],
  info: [c(12, 12, 8.5), p("M12 11v5M12 8h.01")],
  note: [p("M6 4.5h8.5L18 8v11.5H6zM14 4.5V8h4M9 12h6M9 15.5h4")],
  star: [p("M12 4l2.4 5 5.4.6-4 3.7 1.1 5.4L12 16l-4.9 2.7 1.1-5.4-4-3.7 5.4-.6z")],
  starFilled: [
    { tag: "path", d: "M12 4l2.4 5 5.4.6-4 3.7 1.1 5.4L12 16l-4.9 2.7 1.1-5.4-4-3.7 5.4-.6z", fill: true },
  ],
  brush: [p("M14.5 4.5l5 5-7.5 7.5-5-5zM7 12l-2.5 2.5c-1 1-1 3 0 4s3 1 4 0L11 16")],
  replay: [p("M5 12a7 7 0 1 0 2.1-5M5 4.5V8h3.5")],
  arrowLeft: [p("M19 12H5.5M11 6l-6 6 6 6")],
  external: [p("M14 5h5v5M19 5l-8 8M17 14v4.5a1 1 0 0 1-1 1H5.5a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1H10")],
  // SPEC-009: history (clock with a back arrow) and pinned region (push pin).
  history: [p("M4.6 12a7.4 7.4 0 1 0 2.2-5.3M4.4 3.8v3.4h3.4"), p("M12 8.2v4.1l2.7 1.7")],
  // SPEC-036: busy indicator (open arc, rotated by CSS while processing).
  spinner: [p("M12 3.5a8.5 8.5 0 1 0 8.5 8.5")],
  pin: [p("M9 4h6M10 4v5.2l-3 3.3h10l-3-3.3V4M12 12.5V20")],
} satisfies Record<string, IconPart[]>;

export type IconName = keyof typeof ICONS;
export const ICON_NAMES = Object.keys(ICONS) as IconName[];
