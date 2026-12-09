import { describe, expect, it } from "vitest";
import { localePath, splitPath, switchLang } from "./langs";

describe("language URLs", () => {
  it("AC-016-16: vi lives at /, en at /en/, ja at /ja/", () => {
    expect(localePath("vi", "/")).toBe("/");
    expect(localePath("en", "/")).toBe("/en/");
    expect(localePath("ja", "/download/")).toBe("/ja/download/");
  });

  it("AC-016-16: switching language keeps the same page", () => {
    expect(switchLang("/download/", "en")).toBe("/en/download/");
    expect(switchLang("/en/guides/weak-pc-offline-ai/", "ja")).toBe("/ja/guides/weak-pc-offline-ai/");
    expect(switchLang("/ja/faq/", "vi")).toBe("/faq/");
    expect(switchLang("/en/", "vi")).toBe("/");
    expect(splitPath("/english-page/")).toEqual({ lang: "vi", path: "/english-page/" });
  });
});
