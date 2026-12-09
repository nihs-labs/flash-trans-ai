// Drives the scroll demo (AC-016-22): requestAnimationFrame + IntersectionObserver, passive
// scroll listener (AC-016-25), and only transform / opacity / clip-path change per frame.
// Element geometry (selection frame) is measured once and on resize; the loop only reads
// the section position.
import { clamp, sceneAt, scrollProgress, typed } from "../lib/demo";

export function startDemo(): void {
  const $ = (id: string) => document.getElementById(`d-${id}`) as HTMLElement | null;
  const section = document.getElementById("demo");
  const cfgEl = $("config");
  if (!section || !cfgEl || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const cfg = JSON.parse(cfgEl.textContent ?? "{}") as { captions: string[][]; target: string[] };
  const el = {
    stage: $("stage")!,
    scene: $("scene")!,
    doc: $("doc")!,
    ssub: $("ssub")!,
    l1: $("l1")!,
    l2: $("l2")!,
    dim: $("dim")!,
    keys: $("keys")!,
    box: $("selbox")!,
    size: $("selsize")!,
    cursor: $("cursor")!,
    scan: $("scan")!,
    fres: $("fres")!,
    text: $("ftext")!,
    ctx: $("ctxp")!,
    prog: $("prog")!,
    cap: $("cap")!,
  };
  if (Object.values(el).some((x) => !x)) return;

  // Selection frame around the document line, measured outside the scroll loop.
  let g = { x: 0, y: 0, w: 0, h: 0 };
  const measure = () => {
    const sub = el.ssub.getBoundingClientRect();
    const sc = el.scene.getBoundingClientRect();
    const scale = el.stage.getBoundingClientRect().width / el.stage.offsetWidth || 1;
    g = {
      x: (sub.left - sc.left) / scale - 6,
      y: (sub.top - sc.top) / scale - 4,
      w: sub.width / scale + 12,
      h: sub.height / scale + 8,
    };
    Object.assign(el.box.style, { left: `${g.x}px`, top: `${g.y}px`, width: `${g.w}px`, height: `${g.h}px` });
    Object.assign(el.scan.style, { top: `${g.y}px`, height: `${g.h}px` });
  };

  let lastScene = -1;
  let lastText = "";
  const render = () => {
    const r = section.getBoundingClientRect();
    const p = scrollProgress(r.top, r.height, innerHeight);
    const s = sceneAt(p);
    const hFrac = Math.min(1, s.sel * 1.6);
    el.prog.style.transform = `scaleX(${p.toFixed(4)})`;
    el.dim.style.opacity = (s.keys * (1 - s.settled)).toFixed(3);
    el.keys.style.opacity = (s.keys * (1 - s.keysOut)).toFixed(3);
    el.keys.style.transform = `translate(-50%,-50%) scale(${(0.8 + 0.2 * s.keys).toFixed(3)})`;
    el.box.style.opacity = s.sel > 0 ? "1" : "0";
    el.box.style.clipPath = `inset(-24px calc(${((1 - s.sel) * 100).toFixed(2)}% - ${(24 * s.sel).toFixed(1)}px) calc(${((1 - hFrac) * 100).toFixed(2)}% - ${(24 * hFrac).toFixed(1)}px) -24px)`;
    el.box.style.setProperty("--halo", (s.settled * (1 - s.swap * 0.4)).toFixed(3));
    const size = `${Math.round(g.w * s.sel * 2)} × ${Math.round(g.h * hFrac * 2)}`;
    if (el.size.textContent !== size) el.size.textContent = size;
    el.size.style.opacity = String(1 - s.settled);
    el.scan.style.opacity = s.scan > 0 && s.scan < 1 ? "1" : "0";
    el.scan.style.transform = `translateX(${(g.x + g.w * s.scan).toFixed(1)}px)`;
    el.fres.style.transform = `translate(-50%, ${(140 * (1 - s.res)).toFixed(1)}%)`;
    el.l1.style.opacity = String(1 - s.swap);
    el.l2.style.opacity = String(s.swap);
    const text = s.swap > 0.5 ? typed(cfg.target[1], s.type2) : typed(cfg.target[0], s.type1);
    if (text !== lastText) el.text.textContent = lastText = text;
    el.ctx.style.transform = `translateX(${(130 * (1 - s.ctx)).toFixed(1)}%)`;
    const enter = 1 - Math.pow(1 - clamp(1 - r.top / innerHeight), 3);
    el.stage.style.transform = `scale(${(0.9 + 0.1 * enter).toFixed(4)})`;
    el.stage.style.setProperty("--gk", (s.res * 0.9).toFixed(3));
    el.doc.style.transform = `translateY(${(-26 * s.swap).toFixed(1)}%)`;
    el.cursor.style.opacity = (s.cursorIn * (1 - s.cursorOut)).toFixed(3);
    el.cursor.style.transform = `translate(${(g.x - 4 + g.w * s.sel).toFixed(1)}px, ${(g.y - 4 + g.h * hFrac + 30 * s.cursorOut).toFixed(1)}px)`;
    if (s.scene !== lastScene) {
      lastScene = s.scene;
      const [t, d] = cfg.captions[s.scene];
      el.cap.replaceChildren(Object.assign(document.createElement("b"), { textContent: t }));
      el.cap.append(Object.assign(document.createElement("span"), { textContent: d }));
      el.cap.animate(
        [
          { opacity: 0, transform: "translateY(10px)" },
          { opacity: 1, transform: "none" },
        ],
        { duration: 450, easing: "ease" },
      );
    }
  };

  let raf = 0;
  const schedule = () => {
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(render);
  };
  // Listen to scroll only while the demo is on screen.
  let active = false;
  new IntersectionObserver(([e]) => {
    if (e.isIntersecting === active) return;
    active = e.isIntersecting;
    if (active) addEventListener("scroll", schedule, { passive: true });
    else removeEventListener("scroll", schedule);
    schedule();
  }).observe(section);
  addEventListener("resize", () => {
    measure();
    schedule();
  });
  // First measure + paint in a frame of its own (no forced reflow during page load).
  requestAnimationFrame(() => {
    measure();
    render();
  });
}
