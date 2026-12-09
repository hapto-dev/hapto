// The page's one client in a plugin's window. The window holds it, and not
// the module of the bindings that made it, so a test's `clearMocks` can close
// it.

import { openClient, type Client } from "./client";
import { type WebViewGlobals, webviewTransport } from "./transport";

/** The page's one client in a window, with the transport that it was made
    on. */
export interface WindowClient {
  readonly client: Client;
  /** Abandons the client, leaving its pending invokes unsettled, and closes
      its transport. */
  close(): void;
}

/** A window, which holds its page's one client once a hook has rendered. */
export interface WindowGlobals extends WebViewGlobals {
  __haptoClient?: WindowClient;
}

/** Returns the client that `scope`, the window, holds, and makes it on
    `webviewTransport(scope)` when the window holds none. */
export function windowClient(scope: WindowGlobals): WindowClient {
  if (!scope.__haptoClient) {
    const transport = webviewTransport(scope);
    const client = openClient(transport);
    scope.__haptoClient = {
      client,
      close() {
        client.abandon();
        transport.close();
      },
    };
  }
  return scope.__haptoClient;
}

/** Closes the client that `scope`, the window, holds, if any, so the next
    hook that renders there makes a new one. */
export function closeWindowClient(scope: WindowGlobals): void {
  const held = scope.__haptoClient;
  delete scope.__haptoClient;
  held?.close();
}
