import type { Theme } from "./store";

const light = window.matchMedia("(prefers-color-scheme: light)");
let wanted: Theme = "dark";

function paint(): void {
  document.documentElement.dataset.theme = wanted === "system" ? (light.matches ? "light" : "dark") : wanted;
}

light.addEventListener("change", paint);

/** Show the app in this theme; "system" follows the desktop's preference. */
export function applyTheme(theme: Theme): void {
  wanted = theme;
  paint();
}
