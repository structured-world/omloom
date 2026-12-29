import assert from 'node:assert/strict';
import test from 'node:test';
import { followInventory } from '../src/services/live-inventory.ts';

const timing = { silenceMs: 40, firstRetryMs: 5, longestRetryMs: 20 };

/** Ends only through its signal, as a stalled network connection does. */
function silent(abort: AbortSignal): Promise<never> {
  return new Promise((_, reject) => {
    const end = () => reject(new Error('aborted'));
    if (abort.aborted) end();
    else abort.addEventListener('abort', end, { once: true });
  });
}

/** A call answers after its caller has continued, never at once. */
const answered = () => Promise.resolve();

function recorder() {
  const log: string[] = [];
  return {
    log,
    received: (revision: bigint) => void log.push(String(revision)),
    lost: () => void log.push('lost'),
  };
}

// A stalled proxy reports no error; without a limit the page would look current forever.
test('a silent connection is closed and replaced', async () => {
  const stop = new AbortController();
  const events = recorder();
  const signals: AbortSignal[] = [];
  await followInventory(
    async function* (abort) {
      signals.push(abort);
      if (signals.length === 2) {
        yield { revision: 7n };
        stop.abort();
      }
      await silent(abort);
    },
    events,
    stop.signal,
    timing,
  );
  assert.deepEqual(events.log, ['lost', '7']);
  assert.equal(signals.length, 2);
  assert.ok(
    signals.every((signal) => signal.aborted),
    'no connection is left open',
  );
});

// The server repeats an unchanged revision so that a quiet inventory stays connected.
test('repeated messages keep a connection open past the silence limit', async () => {
  const stop = new AbortController();
  const events = recorder();
  let connections = 0;
  await followInventory(
    async function* () {
      connections++;
      for (let message = 0; message < 6; message++) {
        await new Promise((resolve) => setTimeout(resolve, 15));
        yield { revision: 3n };
      }
      stop.abort();
    },
    events,
    stop.signal,
    timing,
  );
  assert.equal(connections, 1);
  assert.deepEqual(events.log, ['3', '3', '3', '3', '3', '3']);
});

// A stopping host ends the stream normally; that is not the end of the updates.
test('a normally ended stream reconnects', async () => {
  const stop = new AbortController();
  const events = recorder();
  let connections = 0;
  await followInventory(
    async function* () {
      connections++;
      await answered();
      yield { revision: BigInt(connections) };
      if (connections === 2) stop.abort();
    },
    events,
    stop.signal,
    timing,
  );
  assert.deepEqual(events.log, ['1', 'lost', '2']);
});

// An unavailable host must not be called at a constant rate by every open page.
test('the retry delay doubles up to its limit and a message resets it', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const settle = () => new Promise((resolve) => setImmediate(resolve));
  const stop = new AbortController();
  let connections = 0;
  const following = followInventory(
    async function* () {
      connections++;
      await answered();
      if (connections === 5) yield { revision: 1n };
      throw new Error('unavailable');
    },
    recorder(),
    stop.signal,
    timing,
  );
  await settle();
  // The sixth attempt follows a message, so it waits for the first delay again.
  for (const delay of [5, 10, 20, 20, 5]) {
    const before = connections;
    context.mock.timers.tick(delay - 1);
    await settle();
    assert.equal(connections, before, `no attempt before ${delay} ms`);
    context.mock.timers.tick(1);
    await settle();
    assert.equal(connections, before + 1, `one attempt after ${delay} ms`);
  }
  stop.abort();
  await following;
});

// Hiding the page stops the updates; a late message or a pending retry must not revive them.
test('stopping reports nothing more and does not reconnect', async () => {
  const stop = new AbortController();
  const events = recorder();
  let connections = 0;
  await followInventory(
    async function* () {
      connections++;
      await answered();
      yield { revision: 1n };
      stop.abort();
      yield { revision: 2n };
    },
    events,
    stop.signal,
    timing,
  );
  assert.equal(connections, 1);
  assert.deepEqual(events.log, ['1']);
});

test('nothing is opened after stopping', async () => {
  await followInventory(
    () => assert.fail('opened a connection'),
    recorder(),
    AbortSignal.abort(),
    timing,
  );
});
