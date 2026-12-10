// Mounts the gain's page, `Gain`, in the plugin's window.

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { Gain } from "./Gain";
import "./styles.css";

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <Gain />
    </StrictMode>,
  );
}
