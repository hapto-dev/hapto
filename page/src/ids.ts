// The ids that the page gives its calls and its channels, which are u32s on
// the wire.

const ID_LIMIT = 0x1_0000_0000;

/** The id after `last` that `inUse` says is free. It wraps to zero past the
    largest u32. */
export function nextFreeId(last: number, inUse: (id: number) => boolean): number {
  let id = last;
  do {
    id = (id + 1) % ID_LIMIT;
  } while (inUse(id));
  return id;
}
