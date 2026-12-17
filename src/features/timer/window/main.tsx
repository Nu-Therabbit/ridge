import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { MotionConfig } from "motion/react";
import "../../../styles/global.css";
import { TimerWindow } from "./TimerWindow";
import { startThemes } from "../../themes/store";

/*
 * Entry of the detached timer window (timer.html). Loads only the timer, its settings and
 * the styles; the timer state and the settings follow the other windows through localStorage
 * (src/lib/storeCore.ts).
 */

// The timer's colours and the font come from the theme variables.
startThemes();

// A window, not a web page: no browser menu, reload or print.
window.addEventListener("contextmenu", (e) => e.preventDefault());
// WebView2 would open a dropped file or link in this window; nothing can be dropped here.
window.addEventListener("dragover", (e) => {
  e.preventDefault();
  if (e.dataTransfer) e.dataTransfer.dropEffect = "none";
});
window.addEventListener("drop", (e) => e.preventDefault());
window.addEventListener("keydown", (e) => {
  if (e.key === "F5" || e.key === "F7" || e.key === "F12" || (e.ctrlKey && ["r", "p", "f", "j", "u", "s"].includes(e.key.toLowerCase()))) e.preventDefault();
});

function App() {
  return (
    <MotionConfig reducedMotion="user">
      <TimerWindow />
    </MotionConfig>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
