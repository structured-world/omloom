import { ref, watch } from 'vue';

interface CurrentRead {
  /** The inventory revision that the page shows. */
  accepted: () => bigint | undefined;
  /** The revision of what the panel shows, absent while it shows nothing. */
  shown: () => bigint | undefined;
  /** The person's own request is running; its answer may already be current. */
  busy: () => boolean;
  /** Returns false when it gave way to the person's request and has to be repeated. */
  read: () => unknown;
}

/**
 * Reads again what a panel shows once the page has accepted a newer inventory.
 * A live refresh leaves the panels in place, so none of them is built anew for it.
 * Revisions that arrive during a read are covered by one read after it.
 */
export function useCurrentRead({ accepted, shown, busy, read }: CurrentRead) {
  const reading = ref(false);
  let requested: bigint | undefined;

  async function readCurrent(revision: bigint) {
    requested = revision;
    reading.value = true;
    try {
      if ((await read()) === false) requested = undefined;
    } finally {
      reading.value = false;
    }
  }
  watch([accepted, shown, busy, reading], ([current, known, running, pending]) => {
    if (pending) return;
    if (running) {
      requested = undefined;
      return;
    }
    if (current === undefined || known === undefined || known >= current) return;
    // A failed read is repeated after the person's next request or for the next revision.
    if (requested === current) return;
    void readCurrent(current);
  });
}
