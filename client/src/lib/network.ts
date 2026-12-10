// Settings > Mạng: proxy (SPEC-027 §4.4, AC-027-57..58, 69..71).
import { invoke } from "@tauri-apps/api/core";
import { t } from "./i18n/index.svelte";

export type ProxyMode = "system" | "none" | "manual";
export type ProxyKind = "http" | "socks5";

/** What the backend sends: never the password, only whether one is stored. */
export interface ProxyView {
  mode: ProxyMode;
  kind: ProxyKind;
  host: string;
  port: number;
  username: string;
  bypass: string;
  has_password: boolean;
}

export type ProxyInput = Omit<ProxyView, "has_password">;

export type PasswordChange = { action: "keep" } | { action: "clear" } | { action: "set"; value: string };

export interface TestResult {
  ok: boolean;
  via?: "direct" | "proxy";
  proxy?: string;
  ms?: number;
  kind?: "offline" | "proxy" | "tls" | "server" | "host_not_allowed";
  detail?: string;
}

export const DEFAULT_BYPASS = "localhost, 127.0.0.1, ::1, *.local, 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16";

export const networkApi = {
  get: () => invoke<ProxyView>("network_proxy_get"),
  set: (config: ProxyInput, password: PasswordChange) =>
    invoke<ProxyView>("network_proxy_set", { config, password }),
  test: (config: ProxyInput, password: PasswordChange) =>
    invoke<TestResult>("network_test", { config, password }),
};

export type ProxyField = "host" | "port" | "username";

const FIELD_TEXT: Record<string, string> = {
  get invalid_host() {
    return t("network.invalid_server_enter_a_host");
  },
  get invalid_port() {
    return t("network.the_port_must_be_a");
  },
  get invalid_username() {
    return t("network.the_user_name_is_too");
  },
};

/** A rejected save: which field, and the sentence for under it (AC-027-58). */
export function proxyFieldError(err: unknown): { field: ProxyField; text: string } | null {
  const e = (typeof err === "object" && err !== null ? err : {}) as {
    code?: string;
    field?: string;
    reason?: string;
  };
  if (e.code !== "invalid" || !e.field || !e.reason) return null;
  const text = FIELD_TEXT[e.reason];
  if (!text || !["host", "port", "username"].includes(e.field)) return null;
  return { field: e.field as ProxyField, text };
}

const FAIL_TEXT: Record<string, string> = {
  get offline() {
    return t("network.there_is_no_network_connection");
  },
  get proxy() {
    return t("network.can_t_get_through_this");
  },
  get tls() {
    return t("network.the_connection_was_blocked_because");
  },
  get server() {
    return t("network.the_server_is_having_problems");
  },
  get host_not_allowed() {
    return t("network.the_server_address_isn_t");
  },
};

/** The line under "Kiểm tra kết nối". Never shows the raw error (AC-027-71). */
export function testMessage(r: TestResult): string {
  if (r.ok) {
    const how = r.via === "proxy" ? t("network.via_proxy", { proxy: r.proxy ?? "" }) : t("network.direct");
    return t("network.connected_to_the_flashtransai_server", { how, v: r.ms ?? 0 });
  }
  if (r.kind === "proxy" && r.detail === "auth_required") return t("network.the_proxy_requires_a_sign");
  if (r.kind === "proxy" && r.detail === "auth_unsupported") return t("network.the_proxy_requires_a_windows");
  return FAIL_TEXT[r.kind ?? "offline"] ?? FAIL_TEXT.offline;
}
