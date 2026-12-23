// First, so every feature stylesheet comes after the shared controls.
import "./index.css";
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { enableWebTransport } from "./lib/transport";
import { applyTheme, getTheme } from "./lib/theme";

// Apply the saved theme before first paint so there is no flash.
applyTheme(getTheme());

function mount() {
  const root = document.getElementById("root");
  if (!root) throw new Error("root element missing");
  ReactDOM.createRoot(root).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
}

const isDesktop = "__TAURI_INTERNALS__" in window;

// Running `pnpm dev` in a plain browser (no Tauri shell): install a canned IPC
// bridge first so the studios can be eyeballed. Dead code in a production build.
if (import.meta.env.DEV && !isDesktop) {
  import("./lib/dev-mock")
    .then((m) => m.installDevMock())
    .finally(mount);
} else {
  // A built page outside the desktop shell comes from the core itself.
  if (!isDesktop) enableWebTransport();
  mount();
}
