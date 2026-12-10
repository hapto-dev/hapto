// A parameter's menu as the page writes it and reads it: items that run an
// action, which the protocol carries as items named by an `id`.

import type { MenuItem } from "./generated/protocol";

/** An entry of a parameter's menu: an item that runs its `action` when the
    user chooses it, a separator, or a submenu. An item is enabled and not
    checked unless it says otherwise. The page gives its own items in this
    shape, and `listMenu` gives the native side's in it, so a page that
    draws its own menu draws both alike. */
export type ParamMenuItem =
  | { text: string; action: () => void; enabled?: boolean; checked?: boolean; items?: never; separator?: never }
  | { separator: true; text?: never; action?: never; items?: never }
  | { text: string; items: readonly ParamMenuItem[]; action?: never; separator?: never };

/** How many items the page has named, so no two items share an id, and a
    choice from an older menu can't run a newer menu's item. */
let named = 0;

/** Returns `items` as the protocol carries them, and puts each item's action
    in `actions` under the item's `id`, which no other item of the page
    has. */
export function toProtocol(items: readonly ParamMenuItem[], actions: Map<string, () => void>): MenuItem[] {
  return items.map((item): MenuItem => {
    if (item.separator === true) return { kind: "separator" };
    if (item.items !== undefined) return { kind: "submenu", text: item.text, items: toProtocol(item.items, actions) };
    const id = String(named++);
    actions.set(id, item.action);
    return { kind: "item", id, text: item.text, ...flags(item) };
  });
}

/** Returns the native side's `items` as the page reads them. Each item's
    action hands its `id` to `choose`. */
export function fromProtocol(items: readonly MenuItem[], choose: (id: string) => void): ParamMenuItem[] {
  return items.map((item): ParamMenuItem => {
    switch (item.kind) {
      case "separator":
        return { separator: true };
      case "submenu":
        return { text: item.text, items: fromProtocol(item.items, choose) };
      case "item":
        return { text: item.text, action: () => choose(item.id), ...flags(item) };
    }
  });
}

/** Returns an item's `enabled` and `checked`, which are true and false
    unless it says otherwise. */
export function flags(item: { enabled?: boolean; checked?: boolean }): { enabled: boolean; checked: boolean } {
  return { enabled: item.enabled ?? true, checked: item.checked ?? false };
}
