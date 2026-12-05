// The gain's page, which `build.rs` builds into the plugin under the names
// that Vite gives its files.

import { defineConfig } from "vite";

export default defineConfig({
  // Relative URLs, so the page loads from the plugin's own scheme.
  base: "./",
  // One React for the page and for `@hapto/page`, which is linked from the
  // repository and has a React of its own for its tests.
  resolve: { dedupe: ["react", "react-dom"] },
  oxc: { jsx: { runtime: "automatic" } },
  build: {
    // WebView2 is a current Chromium.
    target: "chrome120",
  },
});
