// The scope's page, which `build.rs` embeds in the plugin. The Vite plugin
// from `@hapto/page/vite` gives it a relative base, a build target for every
// web view and one React.

/// <reference types="vitest/config" />

import { defineConfig } from "vite";
import { hapto } from "@hapto/page/vite";

export default defineConfig({
  plugins: [hapto()],
  test: { environment: "jsdom" },
});
