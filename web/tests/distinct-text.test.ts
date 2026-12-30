import assert from 'node:assert/strict';
import test from 'node:test';
import { distinctPart } from '../src/services/distinct-text.ts';

/** What each of the texts shows beside the others. */
const shown = (texts: string[]) =>
  texts.map((text, at) =>
    distinctPart(
      text,
      texts.filter((_, other) => other !== at),
    ),
  );

test('a long common beginning gives way to the words that differ', () => {
  assert.deepEqual(
    shown(['Core replacement for Warsaw, R07 upper', 'Core replacement for Warsaw, R08 lower']),
    ['…R07 upper', '…R08 lower'],
  );
});

test('a text that differs early or stands alone stays whole', () => {
  assert.deepEqual(shown(['Left feed', 'Right feed']), ['Left feed', 'Right feed']);
  assert.deepEqual(shown(['Rack A', 'Rack B']), ['Rack A', 'Rack B']);
  assert.equal(distinctPart('Core replacement for Warsaw', []), 'Core replacement for Warsaw');
  assert.equal(distinctPart('', ['Core replacement for Warsaw']), '');
});

test('equal ends after different beginnings do not look the same', () => {
  const texts = ['Warsaw', 'Berlin'].flatMap((city) =>
    ['upper', 'lower'].map((half) => `Replacement of the core in ${city} rack, ${half}`),
  );
  assert.equal(new Set(shown(texts)).size, texts.length);
});

test('a text that continues another one differs from it', () => {
  const [short, long] = shown(['Core replacement for Warsaw', 'Core replacement for Warsaw two']);
  assert.notEqual(short, long);
  assert.ok(long.endsWith('two'));
});
