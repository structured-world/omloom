import { test } from 'node:test';
import assert from 'node:assert/strict';
import { LAST_CHANNEL, MAX_CHANNELS, parseChannels } from '../src/components/channel-list.ts';

test('a channel list keeps the entered numbers and their order', () => {
  assert.deepEqual(parseChannels('4, 1,2 '), [4, 1, 2]);
  assert.deepEqual(parseChannels(String(LAST_CHANNEL)), [LAST_CHANNEL]);
});
test('an empty channel list means unknown, not an error', () => {
  assert.deepEqual(parseChannels(''), []);
  assert.deepEqual(parseChannels('  '), []);
});
test('a channel list refuses repeated, malformed and out-of-range numbers', () => {
  // A silently dropped or merged channel would describe a different internal path.
  for (const text of [
    '1,1',
    '0',
    '01',
    '1,,2',
    '1,',
    '1 2',
    '-1',
    '1.5',
    String(LAST_CHANNEL + 1),
    'A',
  ])
    assert.equal(parseChannels(text), undefined, text);
});
test('a channel list holds at most the supported number of channels', () => {
  const list = (length: number) => Array.from({ length }, (_, index) => index + 1);
  assert.deepEqual(parseChannels(list(MAX_CHANNELS).join()), list(MAX_CHANNELS));
  assert.equal(parseChannels(list(MAX_CHANNELS + 1).join()), undefined);
});
