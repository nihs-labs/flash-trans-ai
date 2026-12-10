// SPEC-028 §7: mocks the Tauri IPC in the browser (no test hook in production code).
// `installMock` runs `addInitScript` with a self-contained function that defines
// `window.__TAURI_INTERNALS__` (same surface as `@tauri-apps/api/mocks`) and fixture data.
import type { Page } from "@playwright/test";

export interface Fixture {
  /** UI language of the app (SPEC-030); default `vi`. */
  uiLanguage?: "vi" | "en" | "ja";
  /** a: no region; b: valid region; c: invalid region */
  region?: "none" | "valid" | "invalid";
  running?: boolean;
  saver?: boolean;
  /** (d) every warning of AC-028-23 at once */
  warnings?: boolean;
  /** (e) every ModelCard state */
  models?: boolean;
  history?: number;
  pinned?: boolean;
  longText?: boolean;
  updateBanner?: boolean;
  onboardingDone?: boolean;
  dict?: boolean;
  floatResult?: boolean;
  /** macOS dev build: permission guide shows the terminal note instead of the restart button */
  devNote?: boolean;
  /** (i) number of glossary terms */
  glossary?: number;
  /** SPEC-045: the translation model only translates; a model to explain can be downloaded */
  explainer?: boolean;
}

export const LONG_ID = "Qwen3-VeryLongModelNameForLayoutTesting-".repeat(3).slice(0, 120);
export const LONG_WORD = "あ".repeat(300);
export const LONG_URL = `https://example.com/${"path-".repeat(60)}`.slice(0, 300);

export async function installMock(page: Page, fx: Fixture): Promise<void> {
  await page.addInitScript(
    (opts: { fx: Fixture; LONG_ID: string; LONG_WORD: string; LONG_URL: string }) => {
      const { fx, LONG_ID, LONG_WORD, LONG_URL } = opts;
      type Any = Record<string, unknown>;
      const w = window as unknown as Any & Window;
      const calls: Record<string, number> = {};
      const callbacks = new Map<number, (e: unknown) => void>();
      const listeners = new Map<string, number[]>();
      let nextId = 1;
      let rewriteReq = 6; // request ids only go up, as in the backend (SPEC-041)

      const settings = {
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
        appearance: { theme: "system", frame_color: "", ui_language: fx.uiLanguage ?? "vi" },
        onboarding: { completed: fx.onboardingDone ?? true },
        history: { enabled: true, retention_days: 90 },
        background: { run_in_background: true, launch_at_login: false, hide_dock_icon: true },
        data: { auto_update: true },
        dictionary: { meaning_lang: "auto" },
      };
      const region = {
        x: 200,
        y: 800,
        width: 1120,
        height: 120,
        monitor_id: "m1",
        monitor_name: fx.longText ? LONG_ID : "Màn hình chính",
        scale_factor: 2,
      };
      const regionState = () => ({
        region: fx.region === "valid" || fx.region === "invalid" ? region : null,
        status: fx.region === "valid" ? "valid" : fx.region === "invalid" ? "invalid" : "none",
        frame_visible: true,
        selecting: false,
      });
      const base = {
        name: "x",
        kind: "translate",
        runtime: "llama.cpp",
        languages: ["vi", "en", "ja"],
        size_bytes: 2_400_000_000,
        ram_required_mb: 4000,
        license: "Apache-2.0",
        commercial_use: true,
        description: fx.longText ? LONG_WORD : "Model dịch cỡ vừa, chạy trên CPU.",
        fit: "ok",
        status: "active",
        replaced_by: null,
        state: { status: "not_installed" },
        state_version: 1,
        active: false,
        blocked_reasons: [],
        slow_reasons: [],
        evaluated: true,
        needs_app_update: false,
      };
      const mk = (id: string, over: Record<string, unknown>) => ({ ...base, id, name: LONG_ID, ...over });
      const MB = 1024 * 1024;
      const modelList = () => {
        if (fx.warnings) {
          // AC-026-39: the model in use no longer fits this machine
          return {
            machine: { ram_mb: 2048, tier: "tiny" },
            models: [
              mk("ocr", { name: "PaddleOCR", kind: "ocr", state: { status: "installed" }, active: true }),
              mk("tr", {
                state: { status: "installed" },
                active: true,
                blocked_reasons: [{ code: "ram", required_mb: 16384, available_mb: 2048 }],
              }),
            ],
          };
        }
        if (!fx.models) {
          return {
            machine: { ram_mb: 16384, tier: "standard" },
            models: [
              mk("ocr", { name: "PaddleOCR", kind: "ocr", state: { status: "installed" }, active: true }),
              mk("tr", {
                name: fx.longText ? LONG_ID : "Qwen3 4B",
                state: { status: "installed" },
                active: true,
              }),
            ],
          };
        }
        return {
          machine: { ram_mb: 4096, tier: "lite" },
          models: [
            mk("m-new", { fit: "recommended", name: "Qwen3 1.7B" }),
            mk("m-blocked", {
              fit: "insufficient_ram",
              size_bytes: 5_000_000_000,
              blocked_reasons: [
                { code: "ram", required_mb: 16384, available_mb: 4096 },
                { code: "disk", needed_bytes: 9_000_000_000, available_bytes: 1_000_000_000 },
                { code: "cpu_feature", feature: "AVX2" },
                { code: "arch", arch: "aarch64" },
              ],
            }),
            mk("m-queued", {
              state: { status: "queued" },
              fit: "may_be_slow",
              slow_reasons: [{ code: "few_cores", cores: 2 }],
            }),
            mk("m-dl", {
              kind: "ocr",
              state: { status: "downloading", downloaded_bytes: 400 * MB, total_bytes: 1000 * MB },
              evaluated: false,
            }),
            mk("m-paused", {
              state: { status: "paused", downloaded_bytes: 100 * MB, total_bytes: 1000 * MB },
            }),
            mk("m-verify", { state: { status: "verifying" } }),
            mk("m-installed", {
              state: { status: "installed" },
              blocked_reasons: [{ code: "ram", required_mb: 16384, available_mb: 4096 }],
              needs_app_update: true,
            }),
            mk("m-active", { state: { status: "installed" }, active: true }),
            mk("m-failed", { state: { status: "failed", error: { code: "network", message: LONG_WORD } } }),
            mk("m-broken", { state: { status: "broken" } }),
            mk("m-retired", { status: "retired", state: { status: "not_installed" } }),
            mk("m-depr", { status: "deprecated", replaced_by: "m-new", state: { status: "installed" } }),
            mk("m-dict", { kind: "dictionary", name: "JMdict", languages: ["ja", "en"] }),
          ],
        };
      };
      const historyEntries = Array.from({ length: fx.history ?? 0 }, (_, i) => ({
        id: i + 1,
        at_ms: Date.UTC(2026, 10, 20, 9, i),
        source_text: fx.longText ? LONG_WORD : `猫が好きです ${i}`,
        translation: fx.longText ? LONG_URL : `Tôi thích mèo ${i}`,
        source_lang: "ja",
        target_lang: "vi",
        model: LONG_ID,
        region: LONG_ID,
      }));
      const entry = {
        id: 1,
        headword: "勉強",
        reading: "べんきょう",
        furigana: [{ text: "勉強", ruby: "べんきょう" }],
        kanji_forms: ["勉強"],
        readings: ["べんきょう"],
        hanviet: "MIỄN CƯỜNG",
        common: true,
        senses: [{ pos: ["n", "vs"], misc: [], glosses: ["study", "diligence"] }],
        vi: [{ gloss: "Học, học tập", pos: "Danh từ", url: "https://vi.wiktionary.org/wiki/x" }],
        mt: [{ ord: 0, gloss: "học tập; sự chăm chỉ" }],
        ai: null,
        examples: [],
        kanji: [
          { literal: "勉", hanviet: "MIỄN", strokes: 10, grade: 3, meaning_vi: null, meaning_en: "exertion" },
        ],
        jlpt: null,
        starred: false,
      };
      const settingsUpdate = (patch: Any) => ({ ...settings, ...patch });
      const update = {
        current: "1.0.0",
        status: fx.updateBanner ? "available" : "up_to_date",
        latest: fx.updateBanner ? "2.0.0" : null,
        min_supported: null,
        message: null,
        release_notes: null,
        dismissed: false,
        just_updated_from: null,
        last_checked_ok_at: null,
        server_unreachable: false,
        download_url: null,
      };

      const handlers: Record<string, (a: Any) => unknown> = {
        app_info: () => ({
          name: "FlashTransAI",
          version: "1.0.0",
          languages: ["vi", "en", "ja"],
          os: "macos",
          cpu_cores: 8,
          dev_unbundled: !!fx.devNote,
        }),
        settings_get: () => settings,
        settings_update: (a) => settingsUpdate((a.patch as Any) ?? {}),
        settings_diagnostics: () => ({
          recovered: false,
          shortcut_issues: fx.warnings
            ? [{ action: "select_region", accelerator: "CmdOrCtrl+Shift+E", error: "đã bị chiếm" }]
            : [],
        }),
        models_list: () => modelList(),
        region_get: () => regionState(),
        region_select_start: () => undefined,
        pipeline_state: () => ({
          status: fx.running ? "watching" : "idle",
          reason: null,
          message: null,
          last_change_ms: null,
          running: !!fx.running,
        }),
        pipeline_start: () => ({
          status: "watching",
          reason: null,
          message: null,
          last_change_ms: null,
          running: true,
        }),
        permission_status: () => "granted",
        translate_ram_warning: () =>
          fx.warnings ? { code: "ram_low", params: { needed: 6000, free: 1200 } } : null,
        ocr_capability_warning: () =>
          fx.warnings
            ? [
                { code: "ocr_no_vietnamese", params: {} },
                { code: "ocr_no_model", params: {} },
              ]
            : null,
        power_status: () => ({ status: "battery", saver_active: !!fx.saver }),
        pinned_list: () => (fx.pinned ? [1, 2, 3].map((id) => ({ id, name: LONG_ID, region })) : []),
        context_get: () => ({
          text: fx.longText ? LONG_WORD + " " + LONG_WORD : "",
          recent: fx.longText ? [LONG_WORD] : [],
        }),
        context_presets: () => [
          { id: "a", label: "Phụ đề phim", text: "x" },
          { id: "b", label: "Tài liệu kỹ thuật", text: "y" },
        ],
        glossary_list: () =>
          Array.from({ length: fx.glossary ?? 1 }, (_, i) => ({
            id: i + 1,
            source: "在庫" + i,
            target: "tồn kho " + i,
            note: "kho",
            enabled: true,
          })),
        update_status: () => update,
        content_status: () => ({
          channel: "stable",
          enabled: true,
          auto_update: true,
          installed: true,
          version: "2026.11.0",
          updated_at: null,
          phase: "idle",
          target_version: null,
          download_bytes: null,
          done_bytes: 0,
          error: null,
        }),
        background_status: () => ({ tray: true }),
        // SPEC-027: Settings > Bảo mật / Mạng, with long values so the layout is stressed.
        sandbox_status: () => ({
          state: "partial",
          mechanism: "linux_seccomp",
          network: "isolated",
          files: "unsupported",
          detail: "Kernel 5.4.0-sieu-dai-khong-ho-tro-Landlock-nen-khong-gioi-han-ghi-file-ngoai-thu-muc-tam",
          needs_consent: false,
        }),
        network_proxy_get: () => ({
          mode: "manual",
          kind: "http",
          host: "proxy-rat-dai.chi-nhanh-ha-noi.cong-ty-vi-du.example.local",
          port: 8080,
          username: "nguyen.van.a@cong-ty-vi-du.example.local",
          bypass: "localhost, 127.0.0.1, ::1, *.local, 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16",
          has_password: true,
        }),
        history_search: () => ({ entries: historyEntries, has_more: false }),
        dict_status: () => ({
          installed: true,
          meta: {
            version: "2026.11.0",
            built_at: "0",
            license: "CC-BY-SA-4.0",
            content_hash: "sha256:x",
            attribution: "",
            jlpt_words_verified: false,
          },
          pack_model_id: "ja-dict",
          pack_size_bytes: 98 * MB,
          ai: { available: false, model_id: null, explainer: false },
          error: null,
        }),
        dict_history: () => (fx.dict ? ["勉強", "日本語"] : []),
        dict_stars: () => [],
        dict_sources: () => [],
        dict_search: () => ({
          hits: Array.from({ length: 12 }, (_, i) => ({
            id: i + 1,
            headword: "勉強" + (fx.longText ? LONG_WORD.slice(0, 40) : ""),
            reading: "べんきょう",
            gloss: "study, diligence",
            gloss_lang: i % 2 ? "en" : "vi",
            gloss_src: i % 2 ? "jmdict" : "wiktionary",
            common: true,
            jlpt: null,
          })),
          base_form: null,
          kana: null,
          multi_word: false,
          other_lang_hits: 0,
          en_search_supported: true,
        }),
        dict_entry: () => entry,
        dict_kanji: () => ({
          literal: "勉",
          strokes: 10,
          grade: 3,
          jlpt: null,
          hanviet: "MIỄN",
          meanings: ["exertion"],
          meanings_vi: [],
          mt: ["nỗ lực; cố gắng"],
          on: ["ベン"],
          kun: ["つと.める"],
          words: Array.from({ length: 8 }, (_, i) => ({
            id: i + 1,
            headword: "勉強",
            reading: "べんきょう",
            gloss: "study",
            gloss_lang: "en",
            gloss_src: "jmdict",
          })),
          stroke_paths: [],
          starred: false,
        }),
        dict_history_add: () => undefined,
        // SPEC-045
        explain_support: () =>
          fx.explainer
            ? {
                available: false,
                reason: "translate_only",
                translate_model: "m-active",
                translate_name: "Hy-MT2 1.8B",
                choice: "auto",
                suggest: {
                  id: "m-new",
                  name: "Qwen3 1.7B",
                  size_bytes: 1_107_409_472,
                  installed: false,
                  blocked_reasons: [],
                },
              }
            : { available: true, model: "m-active", mode: "shared", choice: "auto" },
        dict_analyze: (a) => ({
          text: String(a.text),
          truncated: false,
          ms: 1,
          ai: null,
          tokens: ["毎日", "勉強"].map((surface, i) => ({
            surface,
            start: i * 2,
            reading: surface,
            furigana: [{ text: surface }],
            base: surface,
            pos: "noun",
            pos_label: "Danh từ",
            hanviet: "",
            romaji: "",
            entry_id: 100 + i,
            gloss: null,
            gloss_lang: null,
            gloss_src: null,
          })),
        }),
        dict_explain: () => 1,
        dict_cancel: () => undefined,
        dict_rewrite_support: () => ({ supported: true, model: "m-active" }),
        dict_rewrite: () => ++rewriteReq,
        dict_rewrite_cancel: () => undefined,
        releases_get: () => [
          {
            version: "2.0.0",
            date: "2026-11-01",
            summary: { vi: LONG_WORD, en: LONG_WORD, ja: LONG_WORD },
            items: Array.from({ length: 12 }, () => ({
              type: "new",
              text: { vi: LONG_URL, en: LONG_URL, ja: LONG_URL },
            })),
          },
        ],
        model_download: (a) => {
          throw { code: "network", message: "kết nối bị ngắt giữa chừng ".repeat(4) + String(a.id) };
        },
        // SPEC-043: Develop menu (only reachable in a debug build)
        dev_settings_get: () => ({}),
        dev_settings_set: (a) => a.settings,
        // SPEC-039: freeze / resume and the overlay's cut flag.
        pipeline_hold: () => ({
          status: "held",
          reason: null,
          message: null,
          last_change_ms: null,
          running: false,
        }),
        pipeline_resume: () => ({
          status: "watching",
          reason: null,
          message: null,
          last_change_ms: null,
          running: true,
        }),
        pipeline_pause: () => ({
          status: "paused",
          reason: null,
          message: null,
          last_change_ms: null,
          running: false,
        }),
        overlay_truncated: () => undefined,
        float_show: () => undefined,
        float_hide: () => undefined,
        toolbar_copy_feedback: () => undefined,
      };

      w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => undefined };
      w.__TAURI_INTERNALS__ = {
        metadata: {
          currentWindow: { label: "main" },
          currentWebview: { windowLabel: "main", label: "main" },
        },
        transformCallback: (cb: (e: unknown) => void) => {
          const id = nextId++;
          callbacks.set(id, cb);
          return id;
        },
        unregisterCallback: (id: number) => callbacks.delete(id),
        convertFileSrc: (p: string) => p,
        invoke: async (cmd: string, args: Any = {}) => {
          calls[cmd] = (calls[cmd] ?? 0) + 1;
          if (cmd === "plugin:event|listen") {
            const ev = String(args.event);
            listeners.set(ev, [...(listeners.get(ev) ?? []), args.handler as number]);
            return args.handler;
          }
          if (cmd.startsWith("plugin:")) return null;
          const h = handlers[cmd];
          if (h) return h(args);
          return null;
        },
      };
      /** Test hook living only in the page created by the test: delivers a backend event. */
      w.__emit = (event: string, payload: unknown) => {
        for (const id of listeners.get(event) ?? []) callbacks.get(id)?.({ event, id, payload });
      };
      w.__calls = calls;
      w.__fx = fx;
    },
    { fx, LONG_ID, LONG_WORD, LONG_URL },
  );
}

/** Opens the permission guide the way the tray / shortcut start does. */
export async function emitPermissionRequired(page: Page): Promise<void> {
  await page.evaluate(() =>
    (window as unknown as { __emit: (e: string, p: unknown) => void }).__emit("permission://required", null),
  );
}

/** How many times the page called each backend command so far. */
export async function callCounts(page: Page): Promise<Record<string, number>> {
  return page.evaluate(() => ({ ...(window as unknown as { __calls: Record<string, number> }).__calls }));
}

/** Delivers any backend event to the page (listeners registered through the mocked event plugin). */
export async function emitEvent(page: Page, event: string, payload: unknown): Promise<void> {
  await page.evaluate(
    ({ event, payload }) =>
      (window as unknown as { __emit: (e: string, p: unknown) => void }).__emit(event, payload),
    { event, payload },
  );
}

/** Emits a finished translation so the ResultCard / "Gần đây" list render. */
export async function emitResult(page: Page, long: boolean): Promise<void> {
  await page.evaluate(
    ({ long, word, url }) => {
      const w = window as unknown as { __emit: (e: string, p: unknown) => void };
      for (let i = 1; i <= 20; i++) {
        w.__emit("pipeline://ocr", {
          job_id: i,
          text: long ? word : `猫が好きです ${i}`,
          source: "ja",
          target: "vi",
          ms: 10,
        });
        w.__emit("translate://done", {
          job_id: i,
          text: long ? url : `Tôi thích mèo ${i}`,
          ms: 900,
          cached: false,
          suspicious: i === 20,
          note: null,
        });
      }
    },
    { long, word: LONG_WORD, url: LONG_URL },
  );
}
