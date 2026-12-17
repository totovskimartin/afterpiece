import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import App from "./App";
import { Overlay } from "./components/Overlay";

function isOverlayWindow() {
  try {
    return getCurrentWindow().label === "overlay";
  } catch {
    return false;
  }
}

const overlay = isOverlayWindow();
if (overlay) document.documentElement.classList.add("is-overlay");

window.addEventListener(
  "contextmenu",
  (event) => {
    event.preventDefault();
  },
  true,
);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>{overlay ? <Overlay /> : <App />}</React.StrictMode>,
);
