// Cross-page navigation helpers.

/** URL of the dictionary's "Phân tích câu" tab with `text` filled in (AC-014-23). */
export function analyzeHref(text: string): string {
  return `/dictionary?tab=analyze&text=${encodeURIComponent(text)}`;
}

export async function openAnalysis(text: string): Promise<void> {
  const { goto } = await import("$app/navigation");
  await goto(analyzeHref(text));
}
