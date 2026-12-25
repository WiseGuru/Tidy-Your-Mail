"use strict";
// Chooses light or dark, and the text size. Loaded before the stylesheet, so
// that a dark window isn't drawn light first and text doesn't change size.

const THEMES = ["light", "dark"];
const computerIsDark = matchMedia("(prefers-color-scheme: dark)");

/* "auto" matches the computer. */
function savedTheme() {
  try {
    const theme = localStorage.getItem("theme");
    return THEMES.includes(theme) ? theme : "auto";
  } catch { return "auto"; }
}
function showTheme() {
  const theme = savedTheme();
  document.documentElement.dataset.theme = theme !== "auto" ? theme : computerIsDark.matches ? "dark" : "light";
}

/* In percent, the same steps as the slider in Settings. */
const TEXT_SIZES = [70, 80, 90, 100, 110, 120, 130, 140];
const FULL_SIZE_PX = 20;
function savedTextSize() {
  try {
    const size = Number(localStorage.getItem("text-size"));
    return TEXT_SIZES.includes(size) ? size : 100;
  } catch { return 100; }
}
function showTextSize() {
  document.documentElement.style.setProperty("--text-size", `${savedTextSize() / 100 * FULL_SIZE_PX}px`);
}

showTheme();
showTextSize();
computerIsDark.addEventListener("change", showTheme);
