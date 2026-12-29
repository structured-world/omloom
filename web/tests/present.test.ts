import assert from 'node:assert/strict';
import test from 'node:test';
import { present } from '../src/services/present.ts';

// An optional protocol field is absent only when its key is missing.
test('undefined fields lose their key', () => {
  assert.deepEqual(Object.keys(present({ kept: 1, dropped: undefined })), ['kept']);
});

// Zero, false and empty text are recorded values, not missing ones.
test('empty values are kept', () => {
  const fields = { zero: 0, big: 0n, no: false, text: '', list: [], none: null };
  assert.deepEqual(present(fields), fields);
});

test('the given object is not changed', () => {
  const fields = { dropped: undefined };
  present(fields);
  assert.ok('dropped' in fields);
});
