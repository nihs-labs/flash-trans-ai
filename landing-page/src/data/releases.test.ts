import { describe, expect, it, vi } from "vitest";
import { loadReleases, pick, snapshotReleases } from "./releases";

const note = (version: string, date = "2026-12-01") => ({
  version,
  channel: "stable",
  date,
  summary: { vi: `Bản ${version}`, en: `Release ${version}` },
  items: [{ type: "new", text: { vi: "Mới", en: "New" } }],
});
const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

describe("release notes at build time", () => {
  it("AC-016-15: reads /v1/app/releases from the API, newest first", async () => {
    const fetchImpl = vi.fn(async () => json({ releases: [note("0.2.0"), note("0.10.0"), note("0.3.1")] }));
    const r = await loadReleases({ apiUrl: "https://api.example.test/", fetchImpl, log: () => {} });
    expect(fetchImpl).toHaveBeenCalledOnce();
    expect(String((fetchImpl.mock.calls[0] as unknown[])[0])).toMatch(
      /^https:\/\/api\.example\.test\/v1\/app\/releases\?/,
    );
    expect(r.source).toBe("api");
    expect(r.releases.map((n) => n.version)).toEqual(["0.10.0", "0.3.1", "0.2.0"]);
  });

  it("AC-016-15: falls back to the repo snapshot when the API errors, without throwing", async () => {
    const log = vi.fn();
    for (const fetchImpl of [
      vi.fn(async () => json({ error: "boom" }, 500)),
      vi.fn(async () => {
        throw new TypeError("network down");
      }),
      vi.fn(async () => json({ releases: [{ version: "bad" }] })),
      vi.fn(async () => new Response("<html>not json</html>")),
    ]) {
      const r = await loadReleases({ apiUrl: "https://api.example.test", fetchImpl, log });
      expect(r.source).toBe("snapshot");
      expect(r.releases).toEqual(snapshotReleases());
    }
    expect(log).toHaveBeenCalledTimes(4);
  });

  it("AC-016-15: without an API URL the snapshot from src/data/releases is used", async () => {
    const fetchImpl = vi.fn();
    const r = await loadReleases({ apiUrl: "", fetchImpl });
    expect(fetchImpl).not.toHaveBeenCalled();
    expect(r.releases.length).toBeGreaterThan(0);
    expect(r.releases[0].version).toMatch(/^\d+\.\d+\.\d+/);
  });

  it("falls back to English when a language is missing", () => {
    expect(pick({ vi: "Xin chào", en: "Hello" }, "ja")).toBe("Hello");
  });
});
