// SPEC-030 on the screens: the pseudo-locale shows every text that skipped `t()`, and the language
// picker changes everything at once.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { createRawSnippet } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => {});
  },
}));
vi.mock("$app/navigation", () => ({ goto: vi.fn() }));
vi.mock("$app/state", () => ({ page: { url: new URL("http://localhost/") } }));

import Layout from "./+layout.svelte";
import Home from "./+page.svelte";
import ModelsPage from "./models/+page.svelte";
import HistoryPage from "./history/+page.svelte";
import DictionaryPage from "./dictionary/+page.svelte";
import SourcesPage from "./dictionary/sources/+page.svelte";
import SettingsPage from "./settings/+page.svelte";
import WelcomePage from "./welcome/+page.svelte";
import FloatPage from "./float/+page.svelte";
import ToolbarPage from "./toolbar/+page.svelte";
import SelectorPage from "./selector/+page.svelte";
import ConfirmDialog from "$lib/components/ConfirmDialog.svelte";
import ReleaseNotesDialog from "$lib/components/ReleaseNotesDialog.svelte";
import GlossaryDialog from "$lib/components/GlossaryDialog.svelte";
import UpdateGate from "$lib/components/UpdateGate.svelte";
import { settings, type Settings } from "$lib/settings.svelte";
import {
  __clearBundles,
  __registerBundles,
  __resetLocale,
  getLocale,
  initLocale,
  loadLocale,
  setLocale,
  t,
} from "$lib/i18n/index.svelte";
import viSet from "$lib/i18n/locales/vi.json";
import enSet from "$lib/i18n/locales/en.json";
import jaSet from "$lib/i18n/locales/ja.json";
import { update } from "$lib/update.svelte";
import { toast } from "$lib/toast.svelte";

const SETTINGS: Settings = {
  translate: { source: "auto", target: "vi", display: "panel", disk_cache: true, ocr_only: false },
  realtime: {
    debounce_ms: 300,
    capture_fps: 3,
    sensitivity: "medium",
    keep_result_ms: 1500,
    context_sentences: 1,
  },
  overlay: {
    font_scale: 100,
    background_opacity: 85,
    float_window: true,
    float_show_original: true,
    bg_color: "",
    text_color: "",
  },
  shortcuts: {
    select_region: "CmdOrCtrl+Shift+E",
    toggle_translate: "CmdOrCtrl+Shift+T",
    toggle_frame: "CmdOrCtrl+Shift+H",
    clear_region: "",
    copy_source: "CmdOrCtrl+Alt+Shift+O",
    copy_translation: "CmdOrCtrl+Alt+Shift+T",
    edit_context: "",
    hold_translation: "",
    toggle_ocr_only: "",
    pinned_regions: true,
  },
  performance: { cpu_threads: 0, battery_saver: "auto", unload_after_min: 10, compute_device: "auto" },
  appearance: { theme: "system", frame_color: "", ui_language: "vi" },
  onboarding: { completed: false },
  history: { enabled: false, retention_days: 90 },
  background: { run_in_background: true, launch_at_login: false, hide_dock_icon: true },
  data: { auto_update: true },
  dictionary: { meaning_lang: "auto" },
};

const MODELS = {
  machine: { ram_mb: 8000, tier: "standard" },
  models: [
    {
      id: "m1",
      name: "Qwen3 4B",
      kind: "translate",
      runtime: "llama.cpp",
      languages: ["vi", "en", "ja"],
      size_bytes: 3e9,
      ram_required_mb: 4000,
      license: "Apache-2.0",
      commercial_use: true,
      description: "",
      fit: "recommended",
      status: "active",
      replaced_by: null,
      state: { status: "not_installed" },
      active: false,
      state_version: 1,
    },
  ],
};

const HISTORY = {
  entries: [
    {
      id: 1,
      at_ms: Date.UTC(2026, 10, 20, 9, 30),
      source_text: "猫が好きです",
      translation: "Tôi thích mèo",
      source_lang: "ja",
      target_lang: "vi",
      model: "qwen3-4b",
      region: null,
    },
  ],
  has_more: false,
};

let current: Settings;
function backend(extra: Record<string, unknown> = {}) {
  current = structuredClone(SETTINGS);
  invoke.mockImplementation(
    async (cmd: string, args?: { patch?: Record<string, Record<string, unknown>> }) => {
      if (cmd in extra) {
        const v = extra[cmd];
        return typeof v === "function" ? (v as (a: unknown) => unknown)(args) : v;
      }
      switch (cmd) {
        case "settings_get":
          return current;
        case "settings_update": {
          const patch = args?.patch ?? {};
          for (const [k, v] of Object.entries(patch)) {
            (current as unknown as Record<string, object>)[k] = {
              ...(current as unknown as Record<string, object>)[k],
              ...v,
            };
          }
          return current;
        }
        case "app_info":
          return {
            name: "FlashTransAI",
            version: "1.2.3",
            languages: ["vi", "en", "ja"],
            os: "macos",
            cpu_cores: 8,
          };
        case "models_list":
          return MODELS;
        case "history_search":
          return HISTORY;
        case "region_get":
          return { region: null, status: "none", frame_visible: true, selecting: false };
        case "pipeline_state":
          return { status: "idle", reason: null, message: null, last_change_ms: null, running: false };
        case "permission_status":
          return "denied";
        case "update_status":
          return null;
        case "settings_diagnostics":
          return { recovered: false, shortcut_issues: [] };
        case "background_status":
          return { tray_available: true, platform: "macos", launch_at_login: false };
        case "dict_status":
          return { installed: false };
        case "dict_sources":
          return [];
        case "glossary_list":
          return [{ id: 1, source: "在庫", target: "tồn kho", note: "", enabled: true }];
        case "context_get":
          return { text: "", recent: [], max_chars: 500 };
        case "pinned_list":
          return [];
        case "selector_init":
          return { edit: null };
        default:
          throw new Error(cmd);
      }
    },
  );
}

const LETTERS = /[A-Za-zÀ-ɏ぀-ヿ一-鿿]{2,}/;
/** Text nodes / labels that are allowed to stay as they are: names, numbers, keys, sample data. */
const ALLOWED =
  /^(FlashTransAI|FlashTrans|AI|OCR|GGUF|Beta|Tiếng Việt|English|日本語|Qwen3 4B|Model m1|Apache-2\.0|JLPT.*|JMdict.*|Wiktionary|Tatoeba.*|KanjiVG|kbd|Ctrl|Shift|Alt|Esc|Enter|⌘|[A-Z]{1,3}|猫が好きです|Tôi thích mèo|在庫|tồn kho|qwen3-4b|Aa|EN|VI|HTTP|SOCKS5|Windows|macOS|Linux|FTAI.*|#RRGGBB|llama\.cpp|pnpm tauri dev|(macOS|Windows|Linux) · .*|Xin chào · Hello · こんにちは|Tiếng Việt · English · 日本語|今日はいい天気ですね|日本語 \(Beta\)|[\d.,]+ ?(GB|MB|ms|KB|px|%|s)|\d+ ?[×x] ?\d+ px|[\d/.:, -]+(AM|PM)?)$/;

function untranslated(root: HTMLElement = document.body): string[] {
  const bad: string[] = [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    const text = (n.textContent ?? "").replace(/\s+/g, " ").trim();
    const el = n.parentElement;
    if (!text || !LETTERS.test(text) || text.includes("⟦") || ALLOWED.test(text)) continue;
    if (el && ["SCRIPT", "STYLE", "TITLE", "CODE", "KBD"].includes(el.tagName)) continue;
    // Pieces of a sentence that surround an inline element share the ⟦…⟧ of their neighbours.
    if (el?.closest("[data-sample]")) continue;
    bad.push(`text: ${text.slice(0, 70)}`);
  }
  for (const el of root.querySelectorAll<HTMLElement>("[aria-label],[title],[placeholder],[alt]")) {
    for (const attr of ["aria-label", "title", "placeholder", "alt"]) {
      const v = el.getAttribute(attr);
      if (v && LETTERS.test(v) && !v.includes("⟦") && !ALLOWED.test(v))
        bad.push(`${attr}: ${v.slice(0, 70)}`);
    }
  }
  return [...new Set(bad)];
}

beforeEach(() => {
  invoke.mockReset();
  toast.reset();
  localStorage.clear();
});
afterEach(() => {
  cleanup();
  __resetLocale("vi");
});

async function renderRoute(name: string, Comp: unknown, ready: () => Promise<unknown> | unknown) {
  backend();
  // The backend says `qps` (test only), so the page's own settings request keeps the pseudo-locale.
  (current.appearance as { ui_language: string }).ui_language = "qps";
  settings.set(structuredClone(current));
  render(Comp as never);
  try {
    await waitFor(() => ready(), { timeout: 2000 });
  } catch (e) {
    throw new Error(`${name} did not render: ${document.body.textContent?.slice(0, 200)}`, { cause: e });
  }
  // let the page finish its first requests
  await new Promise((r) => setTimeout(r, 30));
  const bad = untranslated();
  expect(bad, `${name} shows text that does not come from t()`).toEqual([]);
}

describe("pseudo-locale (AC-030-30)", () => {
  it("AC-030-30: / (Translate)", async () => {
    await renderRoute("/", Home, () => screen.getAllByText(/⟦Select a region/));
  });
  it("AC-030-30: /models", async () => {
    await renderRoute("/models", ModelsPage, () => screen.getAllByTestId("model-card"));
  });
  it("AC-030-30: /history", async () => {
    backend();
    await renderRoute("/history", HistoryPage, () => screen.getByText(/猫が好きです/));
  });
  it("AC-030-30: /dictionary", async () => {
    await renderRoute("/dictionary", DictionaryPage, () => document.body.textContent);
  });
  it("AC-030-30: /dictionary/sources", async () => {
    await renderRoute("/dictionary/sources", SourcesPage, () => document.body.textContent);
  });
  it("AC-030-30: /settings", async () => {
    await renderRoute("/settings", SettingsPage, () => screen.getByTestId("about-sources"));
  });
  it("AC-030-30: /welcome (intro and every step)", async () => {
    await renderRoute("/welcome", WelcomePage, () => screen.getByTestId("welcome-intro"));
    await fireEvent.click(screen.getByTestId("begin"));
    for (let step = 0; step < 4; step++) {
      await waitFor(() => screen.getByTestId("progress"));
      await new Promise((r) => setTimeout(r, 30));
      expect(untranslated(), `welcome step ${step + 1}`).toEqual([]);
      const next = screen.queryByRole("button", { name: /⟦(Continue|Finish)⟧/ });
      if (!next) break;
      await fireEvent.click(next);
    }
  });
  it("AC-030-30: /float", async () => {
    await renderRoute("/float", FloatPage, () => screen.getByTestId("float"));
  });
  it("AC-030-30: /toolbar", async () => {
    await renderRoute("/toolbar", ToolbarPage, () => document.body.textContent);
  });
  it("AC-030-30: /selector", async () => {
    await renderRoute("/selector", SelectorPage, () => document.body.textContent);
  });
  it("AC-030-30: the main layout (sidebar, version) and AC-030-43 icon-only labels", async () => {
    backend();
    (current.appearance as { ui_language: string }).ui_language = "qps";
    settings.set(structuredClone(current));
    render(Layout, { children: createRawSnippet(() => ({ render: () => "<p>⟦child⟧</p>" })) });
    await waitFor(() => screen.getByTestId("app-version"));
    await new Promise((r) => setTimeout(r, 30));
    expect(untranslated()).toEqual([]);
  });
  it("AC-030-30: confirm, release notes, glossary and update dialogs", async () => {
    backend({
      update_release_notes: [
        {
          version: "1.2.3",
          channel: "stable",
          date: "2026-11-20",
          summary: { en: "Faster" },
          items: [{ type: "new", text: { en: "Dark mode" } }],
        },
      ],
    });
    setLocale("qps");
    render(ConfirmDialog, {
      title: t("settings.restore_default_settings"),
      onconfirm: () => {},
      oncancel: () => {},
    });
    expect(untranslated()).toEqual([]);
    cleanup();
    render(GlossaryDialog, { onclose: () => {} } as never);
    await waitFor(() => expect(document.body.textContent).toContain("⟦"));
    expect(untranslated()).toEqual([]);
    cleanup();
    update.view = {
      current: "0.1.0",
      status: "required",
      latest: "0.2.0",
      min_supported: "0.2.0",
      message: { en: "⟦server notice⟧" },
      release_notes: null,
      dismissed: false,
      just_updated_from: null,
      last_checked_ok_at: null,
      server_unreachable: false,
      download_url: null,
    } as never;
    render(UpdateGate);
    await new Promise((r) => setTimeout(r, 20));
    expect(untranslated()).toEqual([]);
    cleanup();
    render(ReleaseNotesDialog, { onclose: () => {}, oninstall: () => {}, mode: "all" } as never);
    await new Promise((r) => setTimeout(r, 30));
    expect(untranslated()).toEqual([]);
  });
});

describe("language picker (AC-030-09, AC-030-16)", () => {
  async function openSettings() {
    backend();
    settings.set(structuredClone(SETTINGS));
    render(SettingsPage);
    await screen.findByTestId("about-sources");
  }

  it("AC-030-09: three choices named in their own language, with lang, at every UI language", async () => {
    for (const l of ["vi", "en", "ja"] as const) {
      cleanup();
      await openSettings();
      setLocale(l);
      const group = await screen.findByRole("group", { name: t("settings.app_language") });
      const buttons = within(group).getAllByRole("button");
      expect(buttons.map((b) => b.textContent?.replace("Beta", "").trim())).toEqual([
        "Tiếng Việt",
        "English",
        "日本語",
      ]);
      expect(buttons.map((b) => b.getAttribute("lang"))).toEqual(["vi", "en", "ja"]);
    }
  });

  it("AC-030-10, AC-030-11, AC-030-14: choosing English changes the text at once, keeps the page and calls no pipeline command", async () => {
    await openSettings();
    const before = screen.getByRole("heading", { level: 1 }).textContent;
    expect(before).toBe("Cài đặt");
    const scroller = document.documentElement;
    scroller.scrollTop = 0;
    invoke.mockClear();
    const group = screen.getByRole("group", { name: "Ngôn ngữ giao diện" });
    await fireEvent.click(within(group).getByRole("button", { name: "English" }));
    await waitFor(() => expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("Settings"));
    expect(document.documentElement.lang).toBe("en");
    expect(invoke).toHaveBeenCalledWith("settings_update", { patch: { appearance: { ui_language: "en" } } });
    const names = invoke.mock.calls.map((c) => String(c[0]));
    expect(names.filter((n) => /^(pipeline_|models_|region_)/.test(n))).toEqual([]);
    await fireEvent.click(
      within(screen.getByRole("group", { name: "App language" })).getByRole("button", { name: /日本語/ }),
    );
    await waitFor(() => expect(document.documentElement.lang).toBe("ja"));
    expect(screen.getByRole("heading", { level: 1 }).textContent).toBe("設定");
  });

  it("AC-030-12: a window opened after the change shows the new language on its first render", async () => {
    backend();
    setLocale("ja");
    render(ToolbarPage);
    expect(getLocale()).toBe("ja");
    await waitFor(() => expect(document.body.textContent).not.toMatch(/Chọn vùng|Select region/));
  });

  it("AC-030-12: another window follows settings://changed without reloading", async () => {
    backend();
    settings.set(structuredClone(SETTINGS));
    render(FloatPage);
    await waitFor(() => expect(handlers["settings://changed"]).toBeDefined());
    expect(getLocale()).toBe("vi");
    const next = structuredClone(SETTINGS);
    next.appearance.ui_language = "en";
    handlers["settings://changed"]({ payload: next });
    await waitFor(() => expect(getLocale()).toBe("en"));
    expect(document.documentElement.lang).toBe("en");
  });

  it("AC-030-13, AC-030-44: /welcome has the picker above step 1; choosing 日本語 saves once and switches the guide", async () => {
    backend();
    settings.set(structuredClone(SETTINGS));
    render(WelcomePage);
    await screen.findByTestId("welcome-intro");
    const box = await screen.findByTestId("ui-language");
    const group = within(box).getByRole("group", { name: "Ngôn ngữ giao diện" });
    const ja = within(group).getByRole("button", { name: "日本語 (Beta)" });
    expect(ja).toHaveTextContent("Beta");
    invoke.mockClear();
    await fireEvent.click(ja);
    await waitFor(() => expect(document.documentElement.lang).toBe("ja"));
    const calls = invoke.mock.calls.filter((c) => c[0] === "settings_update" && c[1]?.patch?.appearance);
    expect(calls).toHaveLength(1);
    expect(screen.getByTestId("welcome-intro")).toHaveTextContent(t("welcome.welcome_to_flashtransai"));
  });

  it("AC-030-16: changing the translation target leaves the UI language alone", async () => {
    backend();
    settings.set(structuredClone(SETTINGS));
    setLocale("en");
    current.appearance.ui_language = "en";
    render(SettingsPage);
    await screen.findByTestId("about-sources");
    const select = screen.getByRole("combobox", { name: "Target language" });
    await fireEvent.change(select, { target: { value: "ja" } });
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("settings_update", { patch: { translate: { target: "ja" } } }),
    );
    expect(getLocale()).toBe("en");
  });

  it("AC-030-07 (web side): restoring defaults does not change the language the backend returns", async () => {
    backend({
      settings_reset: () => ({
        ...structuredClone(SETTINGS),
        appearance: { ...SETTINGS.appearance, ui_language: "en" },
      }),
    });
    settings.set(structuredClone(SETTINGS));
    const s = await settings.reset();
    expect(s.appearance.ui_language).toBe("en");
    expect(getLocale()).toBe("en");
  });

  it("AC-030-43: the sidebar items are named in the UI language", async () => {
    backend();
    setLocale("en");
    render(Layout, { children: createRawSnippet(() => ({ render: () => "<p>child</p>" })) });
    const nav = await screen.findByRole("navigation", { name: "Main navigation" });
    const labels = within(nav)
      .getAllByRole("link")
      .map((a) => a.textContent?.trim());
    expect(labels).toEqual(
      expect.arrayContaining(["Translate", "Dictionary", "History", "Library", "Settings"]),
    );
  });
});

describe("permission guide and help links (AC-030-37, AC-030-38)", () => {
  it("AC-030-38: the macOS permission guide uses the language's own names for System Settings", async () => {
    for (const [l, name, button] of [
      ["en", "Privacy & Security", "Open System Settings"],
      ["ja", "プライバシーとセキュリティ", "システム設定を開く"],
      ["vi", "Quyền riêng tư & Bảo mật", "Mở Cài đặt hệ thống"],
    ] as const) {
      cleanup();
      backend({
        region_get: {
          region: {
            x: 200,
            y: 800,
            width: 1120,
            height: 120,
            monitor_id: "m1",
            monitor_name: "m",
            scale_factor: 2,
          },
          status: "valid",
          frame_visible: true,
          selecting: false,
        },
      });
      (current.appearance as { ui_language: string }).ui_language = l;
      settings.set(structuredClone(current));
      setLocale(l);
      render(Home);
      await fireEvent.click(await screen.findByTestId("toggle-translate"));
      const guide = await screen.findByTestId("permission-guide");
      expect(guide).toHaveTextContent(name);
      expect(within(guide).getAllByRole("button", { name: button }).length).toBeGreaterThan(0);
      const link = within(guide).getByTestId("help-link-permissions");
      expect(link.getAttribute("href")).toBe(
        l === "vi"
          ? "https://nihs-labs.github.io/flash-trans-ai/help/permissions/"
          : `https://nihs-labs.github.io/flash-trans-ai/${l}/help/permissions/`,
      );
      await fireEvent.click(link);
      expect(invoke).toHaveBeenCalledWith("open_external", { url: link.getAttribute("href") });
    }
  });
});

describe("loading the string set of a language (AC-030-47, AC-030-50)", () => {
  type Set_ = Record<string, string | boolean>;
  /** Only `vi` is loaded; the fake loader holds / fails the other sets. */
  function onlyVi(fake: (l: string) => Promise<Set_>) {
    __clearBundles(fake as never);
    __registerBundles({ vi: viSet });
  }
  const RAW_KEY = /^[a-z0-9_]+(\.[a-z0-9_]+)+$/;

  it("AC-030-47: choosing 日本語 keeps the vi text, lang and storage until the set arrives, then switches", async () => {
    let release: (b: Set_) => void = () => {};
    const calls: string[] = [];
    onlyVi((l) => {
      calls.push(l);
      return new Promise((r) => (release = r));
    });
    backend();
    const reload = vi.fn();
    vi.stubGlobal("location", { ...window.location, reload });
    settings.set(structuredClone(SETTINGS));
    render(Layout, { children: createRawSnippet(() => ({ render: () => "<p>child</p>" })) });
    render(SettingsPage);
    await screen.findByTestId("about-sources");
    const group = screen.getByRole("group", { name: "Ngôn ngữ giao diện" });
    await fireEvent.click(within(group).getByRole("button", { name: /日本語/ }));
    await new Promise((r) => setTimeout(r, 20));
    expect(calls).toEqual(["ja"]);
    expect(screen.getAllByRole("heading", { level: 1 }).map((h) => h.textContent)).toContain("Cài đặt");
    expect(screen.getByRole("navigation", { name: "Điều hướng chính" })).toBeTruthy();
    expect(document.documentElement.lang).toBe("vi");
    expect(invoke.mock.calls.filter((c) => c[0] === "settings_update")).toHaveLength(0);
    for (const n of document.body.querySelectorAll("h1, nav a")) {
      expect((n.textContent ?? "").trim()).not.toMatch(RAW_KEY);
    }
    release(jaSet);
    await waitFor(() => expect(document.documentElement.lang).toBe("ja"));
    expect(screen.getAllByRole("heading", { level: 1 }).map((h) => h.textContent)).toContain("設定");
    expect(reload).not.toHaveBeenCalled();
    vi.unstubAllGlobals();
  });

  it("AC-030-49: Settings and /welcome show the Beta label without loading the ja set", async () => {
    const calls: string[] = [];
    onlyVi((l) => {
      calls.push(l);
      return Promise.resolve(jaSet);
    });
    vi.stubGlobal("__FLASHTRANS_JA_REVIEWED__", false);
    backend();
    settings.set(structuredClone(SETTINGS));
    render(SettingsPage);
    await screen.findByTestId("about-sources");
    expect(screen.getByRole("button", { name: "日本語 (Beta)" })).toBeTruthy();
    cleanup();
    render(WelcomePage);
    const box = await screen.findByTestId("ui-language");
    expect(within(box).getByRole("button", { name: "日本語 (Beta)" })).toBeTruthy();
    expect(calls).toEqual([]);
    vi.unstubAllGlobals();
  });

  it("AC-030-50 (race): choosing 日本語 and then English saves English only, even when ja arrives last", async () => {
    let releaseJa: (b: Set_) => void = () => {};
    onlyVi((l) => (l === "ja" ? new Promise((r) => (releaseJa = r)) : Promise.resolve(enSet)));
    backend();
    settings.set(structuredClone(SETTINGS));
    render(SettingsPage);
    await screen.findByTestId("about-sources");
    const group = screen.getByRole("group", { name: "Ngôn ngữ giao diện" });
    await fireEvent.click(within(group).getByRole("button", { name: /日本語/ }));
    await fireEvent.click(within(group).getByRole("button", { name: "English" }));
    await waitFor(() => expect(document.documentElement.lang).toBe("en"));
    releaseJa(jaSet);
    await new Promise((r) => setTimeout(r, 20));
    const saved = invoke.mock.calls.filter((c) => c[0] === "settings_update" && c[1]?.patch?.appearance);
    expect(saved.map((c) => c[1].patch.appearance.ui_language)).toEqual(["en"]);
  });

  it("AC-030-52 (redraw): text drawn as keys because every set failed is redrawn once a set loads", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    let fail = true;
    onlyVi((l) => (fail ? Promise.reject(new Error("x")) : Promise.resolve(l === "en" ? enSet : viSet)));
    __clearBundles((l) =>
      fail ? Promise.reject(new Error("x")) : Promise.resolve(l === "en" ? enSet : viSet),
    );
    await initLocale();
    backend();
    settings.set(structuredClone(SETTINGS));
    render(SettingsPage);
    await waitFor(() => expect(document.body.textContent).toContain("settings."));
    fail = false;
    await loadLocale("vi");
    await waitFor(() =>
      expect(screen.getAllByRole("heading", { level: 1 }).map((h) => h.textContent)).toContain("Cài đặt"),
    );
  });

  it("AC-030-51: the /float window keeps vi when the en set fails to load, warning once", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    onlyVi(() => Promise.reject(new Error("x")));
    backend();
    settings.set(structuredClone(SETTINGS));
    render(FloatPage);
    await waitFor(() => expect(handlers["settings://changed"]).toBeDefined());
    const next = structuredClone(SETTINGS);
    next.appearance.ui_language = "en";
    handlers["settings://changed"]({ payload: next });
    await new Promise((r) => setTimeout(r, 20));
    expect(getLocale()).toBe("vi");
    expect(document.documentElement.lang).toBe("vi");
    expect(warn.mock.calls.filter((c) => String(c[0]).includes("[i18n]"))).toHaveLength(1);
  });

  it("AC-030-50: a failed load keeps vi, saves nothing and shows error.ui_language_load_failed under the picker", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    onlyVi(() => Promise.reject(new Error("chunk missing")));
    backend();
    settings.set(structuredClone(SETTINGS));
    render(SettingsPage);
    await screen.findByTestId("about-sources");
    const group = screen.getByRole("group", { name: "Ngôn ngữ giao diện" });
    await fireEvent.click(within(group).getByRole("button", { name: /日本語/ }));
    const alert = await screen.findByText("Không tải được ngôn ngữ 日本語. Hãy thử lại hoặc cài lại app.");
    expect(alert.getAttribute("role")).toBe("alert");
    expect(document.documentElement.lang).toBe("vi");
    expect(invoke.mock.calls.filter((c) => c[0] === "settings_update")).toHaveLength(0);
    expect(localStorage.getItem("ft.ui_language")).toBe("vi");
    warn.mockRestore();
  });

  it("AC-030-50: the same on /welcome", async () => {
    onlyVi(() => Promise.reject(new Error("chunk missing")));
    backend();
    settings.set(structuredClone(SETTINGS));
    render(WelcomePage);
    const box = await screen.findByTestId("ui-language");
    await fireEvent.click(within(box).getByRole("button", { name: /日本語/ }));
    await screen.findByText("Không tải được ngôn ngữ 日本語. Hãy thử lại hoặc cài lại app.");
    expect(
      invoke.mock.calls.filter((c) => c[0] === "settings_update" && c[1]?.patch?.appearance),
    ).toHaveLength(0);
    expect(document.documentElement.lang).toBe("vi");
  });
});
