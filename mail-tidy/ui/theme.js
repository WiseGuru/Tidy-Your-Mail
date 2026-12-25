"use strict";
// Chooses light or dark. Loaded before the stylesheet, so that a dark window
// isn't drawn light first.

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
showTheme();
computerIsDark.addEventListener("change", showTheme);
