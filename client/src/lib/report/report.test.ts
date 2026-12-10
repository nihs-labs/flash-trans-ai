import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));

import BugReportDialog from "$lib/components/BugReportDialog.svelte";

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string, args?: { text?: string; url?: string }) => {
    if (cmd === "report_sanitize") return args?.text ?? "";
    return undefined;
  });
});

describe("bug report dialog", () => {
  it("AC-056-62: shows the whole report in editable boxes with Open issue and Copy, no auto-send switch", async () => {
    render(BugReportDialog, { appVersion: "0.1.0", os: "macos", onclose: () => {} });
    for (const id of ["app_version", "os", "description", "steps", "logs"]) {
      expect(screen.getByTestId(`report-${id}`)).toBeTruthy();
    }
    expect((screen.getByTestId("report-app_version") as HTMLInputElement).value).toBe("0.1.0");
    expect(screen.getByTestId("report-open")).toBeTruthy();
    expect(screen.getByTestId("report-copy")).toBeTruthy();
    expect(screen.queryByRole("checkbox")).toBeNull();
  });

  it("AC-056-63, AC-056-64: Open issue sends only open_external with the issue-form URL, nothing else leaves the app", async () => {
    render(BugReportDialog, { appVersion: "0.1.0", os: "macos", onclose: () => {} });
    await fireEvent.input(screen.getByTestId("report-description"), { target: { value: "No translation" } });
    await fireEvent.click(screen.getByTestId("report-open"));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("open_external", expect.anything()));
    const call = invoke.mock.calls.find((c) => c[0] === "open_external");
    const url = new URL((call?.[1] as { url: string }).url);
    expect(url.pathname).toBe("/nihs-labs/flash-trans-ai/issues/new");
    expect(url.searchParams.get("description")).toBe("No translation");
    expect(
      invoke.mock.calls.map((c) => c[0]).filter((c) => c !== "report_sanitize" && c !== "open_external"),
    ).toEqual([]);
  });

  it("AC-056-65: Copy writes exactly the box contents to the clipboard command", async () => {
    render(BugReportDialog, { appVersion: "0.1.0", os: "macos", onclose: () => {} });
    await fireEvent.input(screen.getByTestId("report-steps"), { target: { value: "1. open" } });
    await fireEvent.click(screen.getByTestId("report-copy"));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("clipboard_write_text", expect.anything()));
    const text = (invoke.mock.calls.find((c) => c[0] === "clipboard_write_text")?.[1] as { text: string })
      .text;
    expect(text).toContain("## app_version\n0.1.0");
    expect(text).toContain("## steps\n1. open");
    expect(invoke.mock.calls.some((c) => c[0] === "open_external")).toBe(false);
  });
});
