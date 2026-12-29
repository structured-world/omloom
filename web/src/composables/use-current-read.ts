import { watch } from 'vue';

interface CurrentRead {
  /** The inventory revision that the page shows. */
  accepted: () => bigint | undefined;
  /** The revision of what the panel shows, absent while it shows nothing. */
  shown: () => bigint | undefined;
  /** A request of the panel is running; its answer may already be current. */
  busy: () => boolean;
  read: () => unknown;
}

/**
 * Reads again what a panel shows once the page has accepted a newer inventory.
 * A live refresh leaves the panels in place, so none of them is built anew for it.
 */
export function useCurrentRead({ accepted, shown, busy, read }: CurrentRead) {
  let requested: bigint | undefined;
  watch([accepted, shown, busy], ([current, known, running]) => {
    if (running || current === undefined || known === undefined || known >= current) return;
    // A failed read is repeated by the person or for the next revision.
    if (requested === current) return;
    requested = current;
    void read();
  });
}
