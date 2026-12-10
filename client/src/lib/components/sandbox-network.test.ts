import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: () => Promise.resolve(() => {}),
}));

import NetworkSection from "./NetworkSection.svelte";
import SecuritySection from "./SecuritySection.svelte";
import { installErrorMessage } from "$lib/update.svelte";
import { resetConsentPrompt, sandboxLine, type SandboxStatus } from "$lib/sandbox";
import { DEFAULT_BYPASS, testMessage, type ProxyView } from "$lib/network";
import { setLocale } from "$lib/i18n/index.svelte";

const status = (over: Partial<SandboxStatus> = {}): SandboxStatus => ({
  state: "active",
  mechanism: "macos_seatbelt",
  network: "isolated",
  files: "isolated",
  detail: null,
  needs_consent: false,
  ...over,
});

const proxy = (over: Partial<ProxyView> = {}): ProxyView => ({
  mode: "system",
  kind: "http",
  host: "",
  port: 0,
  username: "",
  bypass: DEFAULT_BYPASS,
  has_password: false,
  ...over,
});

beforeEach(() => {
  invoke.mockReset();
  resetConsentPrompt();
});
afterEach(cleanup);

function sandboxBackend(st: SandboxStatus, grant: () => unknown = () => undefined) {
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "sandbox_status") return st;
    if (cmd === "sandbox_grant_loopback") return grant();
    throw new Error(cmd);
  });
}

describe("SPEC-027 Cài đặt › Bảo mật", () => {
  it("AC-027-18: one line per state", async () => {
    expect(sandboxLine(status())).toBe("Model dịch chạy cô lập: Đang bật (macOS Seatbelt)");
    expect(sandboxLine(status({ mechanism: "windows_appcontainer" }))).toContain("Windows AppContainer");
    expect(sandboxLine(status({ mechanism: "linux_seccomp_landlock" }))).toContain(
      "Linux seccomp + Landlock",
    );
    expect(sandboxLine(status({ mechanism: "linux_seccomp" }))).toContain("(Linux seccomp)");
    expect(sandboxLine(status({ state: "partial", detail: "chi tiết" }))).toBe(
      "Model dịch chạy cô lập: Bật một phần: chi tiết",
    );
    expect(sandboxLine(status({ state: "unavailable", detail: "lý do" }))).toBe(
      "Model dịch chạy cô lập: Không khả dụng: lý do",
    );
    expect(sandboxLine(status({ state: "disabled" }))).toBe("Model dịch chạy cô lập: Tắt (bản dev)");
    sandboxBackend(status());
    render(SecuritySection);
    expect(await screen.findByTestId("sandbox-line")).toHaveTextContent(
      "Model dịch chạy cô lập: Đang bật (macOS Seatbelt)",
    );
  });

  it("AC-027-15: Linux without Landlock shows the warning line", async () => {
    sandboxBackend(
      status({
        state: "partial",
        mechanism: "linux_seccomp",
        files: "unsupported",
        detail: "kernel 5.4 does not support Landlock",
        detail_code: "landlock_none",
        detail_params: { kernel: "5.4" },
      }),
    );
    render(SecuritySection);
    expect(await screen.findByTestId("sandbox-warning")).toHaveTextContent(
      "Kernel 5.4 không hỗ trợ Landlock",
    );
    expect(screen.getByTestId("sandbox-line")).toHaveTextContent("Bật một phần");
  });

  it("AC-027-14: unavailable sandbox says translation is off", async () => {
    sandboxBackend(status({ state: "unavailable", mechanism: null, detail: "macOS không có sandbox-exec" }));
    render(SecuritySection);
    expect(await screen.findByTestId("sandbox-unavailable")).toHaveTextContent(
      "Không thể chạy model dịch ở chế độ cô lập: macOS không có sandbox-exec. Bản dịch tạm tắt để bảo vệ dữ liệu.",
    );
  });

  it("AC-027-16: explains before UAC, once per session, then grants on agree", async () => {
    const grant = vi.fn(() => undefined);
    sandboxBackend(
      status({ state: "unavailable", mechanism: null, detail: "cần quyền", needs_consent: true }),
      grant,
    );
    render(SecuritySection);
    expect(await screen.findByTestId("sandbox-consent-text")).toHaveTextContent(
      "FlashTransAI cần quyền quản trị một lần để model dịch chạy cô lập, không truy cập được mạng.",
    );
    expect(grant).not.toHaveBeenCalled(); // nothing elevated before the user agrees
    await fireEvent.click(screen.getByRole("button", { name: "Đồng ý" }));
    await waitFor(() => expect(grant).toHaveBeenCalledTimes(1));
    // A second visit in the same session does not open the dialog by itself.
    cleanup();
    sandboxBackend(
      status({ state: "unavailable", mechanism: null, detail: "cần quyền", needs_consent: true }),
    );
    render(SecuritySection);
    await screen.findByTestId("sandbox-retry");
    expect(screen.queryByTestId("sandbox-consent-text")).toBeNull();
  });

  it("AC-027-16: refusing keeps it unavailable with a retry button", async () => {
    const grant = vi.fn(() => {
      throw "denied";
    });
    sandboxBackend(
      status({ state: "unavailable", mechanism: null, detail: "cần quyền", needs_consent: true }),
      grant,
    );
    render(SecuritySection);
    await fireEvent.click(await screen.findByRole("button", { name: "Đồng ý" }));
    expect(await screen.findByTestId("sandbox-consent-failed")).toBeInTheDocument();
    expect(screen.getByTestId("sandbox-unavailable")).toBeInTheDocument();
    await fireEvent.click(screen.getByTestId("sandbox-retry"));
    expect(await screen.findByTestId("sandbox-consent-text")).toBeInTheDocument();
  });
});

function networkBackend(view: ProxyView, over: Record<string, (a?: unknown) => unknown> = {}) {
  invoke.mockImplementation(async (cmd: string, args?: unknown) => {
    if (over[cmd]) return over[cmd](args);
    if (cmd === "network_proxy_get") return view;
    throw new Error(cmd);
  });
}

describe("SPEC-027 Cài đặt › Mạng", () => {
  it("AC-027-69: three choices, manual fields appear, password is a password field", async () => {
    networkBackend(proxy());
    render(NetworkSection, { os: "macos" });
    const group = await screen.findByRole("group", { name: "Proxy" });
    const buttons = group.querySelectorAll("button");
    expect([...buttons].map((b) => b.textContent?.trim())).toEqual([
      "Tự động (theo hệ thống)",
      "Không dùng proxy",
      "Thủ công",
    ]);
    expect(buttons[0].getAttribute("aria-pressed")).toBe("true");
    expect(screen.queryByTestId("proxy-manual")).toBeNull();
    expect(screen.queryByTestId("proxy-linux-note")).toBeNull();
    await fireEvent.click(buttons[2]);
    expect(screen.getByTestId("proxy-manual")).toBeInTheDocument();
    expect(screen.getByLabelText("Loại proxy")).toBeInTheDocument();
    expect(screen.getByLabelText("Máy chủ proxy")).toBeInTheDocument();
    expect(screen.getByLabelText("Cổng proxy")).toBeInTheDocument();
    expect(screen.getByLabelText("Tên đăng nhập proxy")).toBeInTheDocument();
    expect(screen.getByLabelText("Mật khẩu proxy").getAttribute("type")).toBe("password");
    expect((screen.getByLabelText("Không dùng proxy cho") as HTMLInputElement).value).toBe(DEFAULT_BYPASS);
  });

  it("AC-027-69: Linux in automatic mode shows the environment-variable note", async () => {
    networkBackend(proxy());
    render(NetworkSection, { os: "linux" });
    expect(await screen.findByTestId("proxy-linux-note")).toHaveTextContent(
      "Trên Linux app đọc biến môi trường HTTP(S)_PROXY; PAC chưa hỗ trợ, hãy chọn Thủ công nếu cần.",
    );
  });

  it("AC-027-69: a saved password is never filled back, only 'Đã lưu' and a clear button", async () => {
    networkBackend(
      proxy({ mode: "manual", host: "proxy.corp", port: 3128, username: "u", has_password: true }),
    );
    render(NetworkSection, { os: "macos" });
    expect(await screen.findByTestId("password-saved")).toHaveTextContent("Đã lưu");
    expect(screen.queryByLabelText("Mật khẩu proxy")).toBeNull();
    expect(document.body.innerHTML).not.toMatch(/value="[^"]*secret/);
    await fireEvent.click(screen.getByTestId("password-clear"));
    await fireEvent.click(screen.getByTestId("proxy-save"));
    const call = invoke.mock.calls.find((c) => c[0] === "network_proxy_set");
    expect(call?.[1].password).toEqual({ action: "clear" });
  });

  it("AC-027-70: a typed HTTP password gets the unencrypted-transfer note, SOCKS5 does not", async () => {
    networkBackend(proxy({ mode: "manual", kind: "http", host: "p", port: 1 }));
    render(NetworkSection, { os: "macos" });
    expect(screen.queryByTestId("http-password-note")).toBeNull();
    await fireEvent.input(await screen.findByLabelText("Mật khẩu proxy"), { target: { value: "x" } });
    expect(screen.getByTestId("http-password-note")).toHaveTextContent(
      "Mật khẩu proxy HTTP được gửi tới máy proxy không mã hoá.",
    );
    await fireEvent.change(screen.getByLabelText("Loại proxy"), { target: { value: "socks5" } });
    expect(screen.queryByTestId("http-password-note")).toBeNull();
  });

  it("AC-027-58: a refused field is named under its box", async () => {
    networkBackend(proxy({ mode: "manual" }), {
      network_proxy_set: () => {
        throw { code: "invalid", field: "port", reason: "invalid_port" };
      },
    });
    render(NetworkSection, { os: "macos" });
    await fireEvent.input(await screen.findByLabelText("Máy chủ proxy"), { target: { value: "proxy.corp" } });
    await fireEvent.input(screen.getByLabelText("Cổng proxy"), { target: { value: "70000" } });
    await fireEvent.click(screen.getByTestId("proxy-save"));
    expect(await screen.findByTestId("err-port")).toHaveTextContent("Cổng phải là số từ 1 đến 65535.");
    expect(screen.queryByTestId("err-host")).toBeNull();
    const sent = invoke.mock.calls.find((c) => c[0] === "network_proxy_set")?.[1];
    expect(sent.config).toMatchObject({ mode: "manual", host: "proxy.corp", port: 70000 });
  });

  it("AC-027-71: the test button runs the draft and shows the sentence", async () => {
    const test = vi.fn(() => ({ ok: true, via: "proxy", proxy: "proxy.corp:3128", ms: 120 }));
    networkBackend(proxy(), { network_test: test });
    render(NetworkSection, { os: "macos" });
    await fireEvent.click(await screen.findByRole("button", { name: "Thủ công" }));
    await fireEvent.input(screen.getByLabelText("Máy chủ proxy"), { target: { value: "proxy.corp" } });
    await fireEvent.input(screen.getByLabelText("Cổng proxy"), { target: { value: "3128" } });
    await fireEvent.click(screen.getByTestId("proxy-test"));
    expect(await screen.findByTestId("proxy-test-result")).toHaveTextContent(
      "Kết nối được máy chủ FlashTransAI (qua proxy proxy.corp:3128) — 120 ms",
    );
    expect(test).toHaveBeenCalledTimes(1);
    expect(invoke.mock.calls.some((c) => c[0] === "network_proxy_set")).toBe(false); // nothing saved
  });

  it("AC-027-71: failures use fixed sentences, never the raw error", () => {
    expect(testMessage({ ok: true, via: "direct", ms: 40 })).toBe(
      "Kết nối được máy chủ FlashTransAI (trực tiếp) — 40 ms",
    );
    expect(testMessage({ ok: false, kind: "proxy", detail: "auth_required" })).toBe(
      "Proxy yêu cầu đăng nhập hoặc sai tài khoản / mật khẩu",
    );
    expect(testMessage({ ok: false, kind: "proxy", detail: "auth_unsupported" })).toBe(
      "Proxy yêu cầu đăng nhập kiểu Windows (NTLM / Kerberos), app chưa hỗ trợ. Hãy nhờ bộ phận IT cho github.com và huggingface.co đi qua không cần đăng nhập.",
    );
    for (const kind of ["offline", "proxy", "tls", "server"] as const) {
      const text = testMessage({ ok: false, kind, detail: "reqwest dns error github.com 503" });
      expect(text).not.toMatch(/reqwest|rustls|dns|flashtrans\.app|503|\d+\.\d+\.\d+\.\d+/i);
    }
    expect(testMessage({ ok: false, kind: "tls" })).toContain("chứng chỉ");
  });

  it('AC-027-71: the "via proxy" part follows the UI language', () => {
    const ok = { ok: true, via: "proxy", proxy: "127.0.0.1:1080", ms: 8 } as const;
    try {
      setLocale("en");
      expect(testMessage(ok)).toBe("Connected to the FlashTransAI server (via proxy 127.0.0.1:1080) — 8 ms");
      setLocale("ja");
      expect(testMessage(ok)).toContain("プロキシ 127.0.0.1:1080 経由");
      setLocale("qps");
      expect(testMessage(ok)).not.toMatch(/qua proxy/);
      expect(testMessage(ok)).toContain("⟦via proxy 127.0.0.1:1080⟧");
    } finally {
      setLocale("vi");
    }
  });
});

describe("SPEC-027 update source", () => {
  it("AC-027-37: a package outside the allow-list is reported", () => {
    expect(installErrorMessage({ code: "invalid_source" })).toBe("Nguồn bản cập nhật không hợp lệ.");
  });
});
