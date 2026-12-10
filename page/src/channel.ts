// A command's stream of messages to the page, as Tauri's `Channel` is. The
// page passes one as an argument, and the native side sends through it until
// it no longer holds it.

import { nextFreeId } from "./ids";

/** The channels that the native side may still send through, by id. */
const open = new Map<number, Channel<unknown>>();
let lastId = 0;

/** A stream of messages from one of the plugin's commands, as Tauri's
    `Channel` is. Pass one as the argument of a command that takes a
    `Channel<T>`, and each message that the command sends reaches
    `onmessage`, in the order sent, and before the call resolves when the
    command sent it first. The channel stays open until the native side no
    longer holds it, so a command may go on sending after it returns. Each call
    takes a channel of its own, because the end of the first call's channel
    closes it.

    ```ts
    const progress = new Channel<number>((done) => setDone(done));
    await run({ progress });
    ``` */
export class Channel<T = unknown> {
  /** The channel's id, which the call's arguments carry. */
  readonly id: number;
  /** Called with each message, in order. */
  onmessage: (message: T) => void;

  constructor(onmessage: (message: T) => void = () => {}) {
    this.id = nextFreeId(lastId, (id) => open.has(id));
    lastId = this.id;
    this.onmessage = onmessage;
    open.set(this.id, this as Channel<unknown>);
  }

  /** The text that a call's arguments carry the channel as, which is the
      text that Tauri's `Channel` serializes as. */
  toJSON(): string {
    return `__CHANNEL__:${this.id}`;
  }
}

/** Hands `message` to the open channel `id`'s `onmessage`. A message for a
    channel that isn't open is dropped. */
export function deliverToChannel(id: number, message: unknown): void {
  open.get(id)?.onmessage(message);
}

/** Closes the channel `id`, which the native side no longer holds. */
export function endChannel(id: number): void {
  open.delete(id);
}

/** Whether the channel `id` is open, for a test. */
export function isChannelOpen(id: number): boolean {
  return open.has(id);
}
