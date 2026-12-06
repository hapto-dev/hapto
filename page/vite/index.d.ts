// The type of the Vite plugin in `index.js`. It names none of Vite's types,
// because a linked `@hapto/page` would take them from its own copy of Vite,
// and a page whose Vite is another version would then fail its type check.

/** A build target, as Vite's `build.target` takes one. */
type Target = string | string[] | false;

/** The Vite plugin for a page in a Hapto plugin's editor. */
export interface HaptoPlugin {
  name: string;
  config(config: {
    base?: string | undefined;
    build?: { target?: Target | undefined } | undefined;
  }): {
    base: string;
    build: { target: Target };
    resolve: { dedupe: string[] };
  };
}

/**
 * Returns the Vite plugin for a page in a Hapto plugin's editor.
 *
 * It gives the page a relative `base`, so that the page loads from the
 * editor's scheme, and a build target that every system's web view runs. A
 * `base` or a target that the page sets wins. It also adds React to the page's
 * `resolve.dedupe`, so that the page and `@hapto/page` share one React.
 *
 * ```ts
 * import { defineConfig } from "vite";
 * import { hapto } from "@hapto/page/vite";
 *
 * export default defineConfig({ plugins: [hapto()] });
 * ```
 */
export function hapto(): HaptoPlugin;
