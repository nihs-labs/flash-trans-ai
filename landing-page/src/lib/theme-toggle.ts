// Light ↔ dark switch (SPEC-016 AC-016-27). Choice saved in localStorage (no cookie);
// with no saved choice the page is light (the OS setting is ignored).

export type Theme = "light" | "dark";
export const STORAGE_KEY = "ft-theme";

export interface ThemeEnv {
  root: HTMLElement;
  storage?: Pick<Storage, "getItem" | "setItem"> | null;
}

export function currentTheme(env: ThemeEnv): Theme {
  const t = env.root.dataset.theme;
  if (t === "light" || t === "dark") return t;
  return "light";
}

/** Flips the theme immediately (no reload) and remembers it. Returns the new theme. */
export function toggleTheme(env: ThemeEnv): Theme {
  const next: Theme = currentTheme(env) === "dark" ? "light" : "dark";
  env.root.dataset.theme = next;
  try {
    env.storage?.setItem(STORAGE_KEY, next);
  } catch {
    /* private mode: the switch still works for this page */
  }
  return next;
}

/** Button label says which theme it will switch TO. */
export function toggleLabel(env: ThemeEnv, labels: { toDark: string; toLight: string }): string {
  return currentTheme(env) === "dark" ? labels.toLight : labels.toDark;
}

export function bindThemeButton(button: HTMLButtonElement, env: ThemeEnv, onChange?: () => void): () => void {
  const labels = { toDark: button.dataset.toDark ?? "", toLight: button.dataset.toLight ?? "" };
  const sync = () => {
    const label = toggleLabel(env, labels);
    button.setAttribute("aria-label", label);
    button.title = label;
  };
  button.addEventListener("click", () => {
    toggleTheme(env);
    sync();
    onChange?.();
  });
  sync();
  return sync;
}
