// Version status, release notes and forced update (SPEC-013).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { distribution } from "./distribution.svelte";
import { formatDate, getLocale, t } from "./i18n/index.svelte";

export type UpdateStatus = "required" | "available" | "up_to_date" | "unknown";

export interface UpdateView {
  current: string;
  status: UpdateStatus;
  latest: string | null;
  min_supported: string | null;
  /** Every language the server sent; use `pick` (SPEC-030 AC-030-36). */
  message: Localized | null;
  release_notes: Localized | null;
  dismissed: boolean;
  just_updated_from: string | null;
  /** Unix seconds of the last successful check (AC-013-20). */
  last_checked_ok_at: number | null;
  /** The latest check failed (AC-013-20/21/22). */
  server_unreachable: boolean;
  /** https download page baked in at build time; null hides the button (AC-013-21). */
  download_url: string | null;
}

export type Localized = Record<string, string>;
export interface ReleaseItem {
  type: "new" | "improved" | "fixed";
  text: Localized;
}
export interface ReleaseNote {
  version: string;
  channel: string;
  date: string;
  summary: Localized;
  items: ReleaseItem[];
}

export interface InstallProgress {
  downloaded: number;
  total: number | null;
}

export const updateApi = {
  status: () => invoke<UpdateView>("update_status"),
  checkNow: () => invoke<UpdateView>("update_check_now"),
  dismiss: (version: string) => invoke<UpdateView>("update_dismiss", { version }),
  markSeen: () => invoke<UpdateView>("update_mark_seen"),
  install: () => invoke<void>("update_install"),
  openDownloadPage: () => invoke<void>("update_open_download_page"),
  releases: (after: string | null, upto: string | null) =>
    invoke<ReleaseNote[]>("releases_get", { after, upto }),
};

export const ITEM_LABELS: Record<ReleaseItem["type"], string> = {
  get new() {
    return t("update.new");
  },
  get improved() {
    return t("update.improved");
  },
  get fixed() {
    return t("update.fixed");
  },
};

/** Text of a server notice in the UI language (SPEC-030 AC-030-36): that language, then `en`,
 * then `vi`, then the first language the data has. */
export function pick(text: Localized | null | undefined, locale: string = getLocale()): string {
  if (!text) return "";
  const l = locale === "qps" ? "en" : locale;
  for (const code of [l, "en", "vi"]) {
    const v = text[code]?.trim();
    if (v) return v;
  }
  for (const v of Object.values(text)) if (v?.trim()) return v.trim();
  return "";
}

export function installErrorMessage(err: unknown): string {
  const e = (typeof err === "object" && err !== null ? err : {}) as { code?: string; message?: string };
  switch (e.code) {
    case "not_configured":
      return t("update.this_build_isn_t_set");
    case "invalid_source":
      return t("update.the_update_source_isn_t");
    case "package_managed":
      return t("update.installed_from_a_deb_package");
    case "msi_managed":
      return t("update.installed_from_an_msi_package");
    case "store_managed":
      return t("store.managed_by_store");
    case "install":
      return t("update.couldn_t_install_the_update");
    case "no_update":
      return t("update.no_update_for_this_machine");
    case "network":
      return t("update.can_t_reach_the_update");
    default:
      return t("update.couldn_t_update_try_again");
  }
}

/** Date + time of the last successful check in the UI language, or null when never checked (AC-013-21, AC-030-34). */
export function formatCheckedAt(secs: number | null | undefined): string | null {
  if (!secs) return null;
  return formatDate(secs * 1000);
}

class UpdateState {
  private raw = $state<UpdateView | null>(null);
  /**
   * What the core reported. In the Microsoft Store build the Store does the updating (SPEC-057 AC-057-14), so
   * whatever arrives (a stale "available" / "required") is shown as "unknown": no banner, badge, gate or dialog.
   */
  get view(): UpdateView | null {
    const v = this.raw;
    if (!v || !distribution.isStore) return v;
    return {
      ...v,
      status: "unknown",
      latest: null,
      min_supported: null,
      message: null,
      release_notes: null,
      just_updated_from: null,
      server_unreachable: false,
      download_url: null,
    };
  }
  set view(v: UpdateView | null) {
    this.raw = v;
  }
  progress = $state<InstallProgress | null>(null);
  /** Release notes dialog opened by the user ("before" an update, or "all"). */
  dialog = $state<"before" | "all" | null>(null);
  installing = $state(false);
  installError = $state<string | null>(null);
  checking = $state(false);
  openError = $state<string | null>(null);

  async install() {
    this.installing = true;
    this.installError = null;
    this.progress = null;
    try {
      await updateApi.install(); // restarts the app on success
    } catch (e) {
      this.installError = installErrorMessage(e);
    } finally {
      this.installing = false;
    }
  }
  /** "Thử lại": retries the failed install, otherwise re-checks the server (AC-013-21). */
  async retry() {
    if (this.installError) return this.install();
    this.checking = true;
    try {
      this.view = await updateApi.checkNow();
    } catch {
      // keep the cached view; the next scheduled check will try again
    } finally {
      this.checking = false;
    }
  }

  /** "Tải bản mới từ trang web" in the default browser (AC-013-21/22). */
  async openDownloadPage() {
    this.openError = null;
    try {
      await updateApi.openDownloadPage();
    } catch {
      this.openError = t("update.couldn_t_open_the_browser");
    }
  }

  private started = false;

  async start() {
    if (this.started) return;
    this.started = true;
    try {
      await this.init();
    } catch (e) {
      this.started = false; // allow a retry on the next mount
      throw e;
    }
  }

  private async init() {
    await distribution.load();
    await listen<UpdateView>("update://status", ({ payload }) => (this.view = payload));
    await listen<InstallProgress>("update://progress", ({ payload }) => (this.progress = payload));
    this.view = await updateApi.status();
  }

  async dismiss() {
    if (this.view?.latest) this.view = await updateApi.dismiss(this.view.latest);
  }

  async markSeen() {
    this.view = await updateApi.markSeen();
  }
}

export const update = new UpdateState();
