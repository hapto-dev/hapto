// The Vite plugin that `index.d.ts` describes. It is plain JavaScript because
// Vite compiles a page's config but leaves the packages that the config
// imports to Node, which runs no TypeScript from a package.

// The oldest engines that show a page: Chromium 111 for WebView2, and the
// WebKit of Safari 16.4, which macOS 14 and the WebKitGTK of current Debian
// and Ubuntu releases exceed. Vite's own default target rises with each major
// release of Vite.
const TARGET = ["chrome111", "safari16.4"];

/** @returns {import("./index.js").HaptoPlugin} */
export function hapto() {
  return {
    name: "hapto",
    config(config) {
      return {
        base: config.base ?? "./",
        build: { target: config.build?.target ?? TARGET },
        resolve: { dedupe: ["react", "react-dom"] },
      };
    },
  };
}
