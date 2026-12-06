// @vitest-environment node
/// <reference types="node" />
// The Vite plugin's settings, a page's own settings beside them, and a page
// built with the plugin, whose files load from relative URLs.

import { fileURLToPath } from "node:url";
import { build, resolveConfig } from "vite";
import { assert, expect, test } from "vitest";

import { hapto } from "@hapto/page/vite";

test("a page gets a relative base, a target for every web view and React's dedupe", async () => {
  const config = await resolveConfig({ configFile: false, plugins: [hapto()] }, "build");
  expect(config.base).toBe("./");
  expect(config.build.target).toEqual(["chrome111", "safari16.4"]);
  expect(config.resolve.dedupe).toEqual(["react", "react-dom"]);
});

test("a base and a target that the page sets are kept, and its dedupe adds to React's", async () => {
  const config = await resolveConfig(
    {
      configFile: false,
      base: "/editor/",
      build: { target: "es2022" },
      resolve: { dedupe: ["zustand"] },
      plugins: [hapto()],
    },
    "build",
  );
  expect(config.base).toBe("/editor/");
  expect(config.build.target).toBe("es2022");
  expect(config.resolve.dedupe).toEqual(["zustand", "react", "react-dom"]);
});

test("a page built with the plugin loads its files from relative URLs", async () => {
  const built = await build({
    root: fileURLToPath(new URL("./vite-page", import.meta.url)),
    configFile: false,
    logLevel: "silent",
    build: { write: false },
    plugins: [hapto()],
  });
  assert(!Array.isArray(built) && "output" in built, "one build's output");
  const html = built.output.find((file) => file.fileName === "index.html");
  assert(html?.type === "asset", "the page's index.html");
  expect(String(html.source)).toMatch(/src="\.\/assets\/index-[\w-]+\.js"/);
});
