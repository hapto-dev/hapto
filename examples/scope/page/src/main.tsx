// Mounts the scope's page, `Scope`, in the plugin's window.

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { Scope } from "./Scope";
import "./styles.css";

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <Scope />
    </StrictMode>,
  );
}
