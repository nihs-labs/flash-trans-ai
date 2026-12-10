import { describe, expect, it } from "vitest";
import fields from "./issue-fields.json";
import { buildIssueUrl, MAX_URL_BYTES, REPO, TRUNCATED_NOTE, type IssueDraft } from "./issue-url";

const base: IssueDraft = {
  title: "Lỗi khi dịch",
  app_version: "0.1.0",
  os: "macOS 15.1 arm64",
  description: "Không dịch được",
  steps: "1. Mở\n2. Dịch",
  logs: "line",
};

describe("issue URL", () => {
  it("AC-056-63: uses the issue form with one query param per field id and no body=", () => {
    const { url, truncated } = buildIssueUrl(base);
    const u = new URL(url);
    expect(u.origin + u.pathname).toBe(`https://github.com/${REPO}/issues/new`);
    expect(u.searchParams.get("template")).toBe("bug_report.yml");
    expect(u.searchParams.has("body")).toBe(false);
    for (const id of fields.fields) expect(u.searchParams.has(id)).toBe(true);
    expect(u.searchParams.get("description")).toBe("Không dịch được");
    expect(truncated).toBe(false);
  });

  it("AC-056-63: stays within 8000 encoded bytes for 3000 Japanese characters, cutting logs first", () => {
    const ja = "日本語のログ".repeat(500);
    const r = buildIssueUrl({ ...base, logs: ja });
    expect(r.url.length).toBeLessThanOrEqual(MAX_URL_BYTES);
    expect(r.truncated).toBe(true);
    const u = new URL(r.url);
    expect(u.searchParams.get("logs")).toContain(TRUNCATED_NOTE);
    expect(u.searchParams.get("steps")).toBe(base.steps);
    expect(u.searchParams.get("title")).toBe(base.title);
    expect(u.searchParams.get("app_version")).toBe(base.app_version);
    expect(u.searchParams.get("os")).toBe(base.os);
  });

  it("AC-056-63: when logs alone cannot fit, steps and then description are cut", () => {
    const big = "字".repeat(3000);
    const r = buildIssueUrl({ ...base, logs: big, steps: big, description: big });
    expect(r.url.length).toBeLessThanOrEqual(MAX_URL_BYTES);
    expect(new URL(r.url).searchParams.get("title")).toBe(base.title);
  });
});
