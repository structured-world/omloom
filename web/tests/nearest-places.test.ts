import assert from 'node:assert/strict';
import test from 'node:test';
import { nearestPlaces } from '../src/services/nearest-places.ts';

test('a path grows only until it differs from the others', () => {
  const path = ['Main site', 'R08', 'edge-07'];
  assert.deepEqual(nearestPlaces(path, [], 1), ['edge-07']);
  assert.deepEqual(nearestPlaces(path, [['Main site', 'R07', 'edge-07']], 1), ['R08', 'edge-07']);
  assert.deepEqual(nearestPlaces(path, [['Second site', 'R08', 'edge-07']], 1), path);
  // A host whose rack is hidden has a shorter path, which must not pass for this one.
  assert.deepEqual(nearestPlaces(path, [['edge-07']], 1), ['R08', 'edge-07']);
});

test('the same path twice does not become longer in vain', () => {
  const path = ['Main site', 'R08', 'edge-07'];
  assert.deepEqual(nearestPlaces(path, [[...path]], 1), ['edge-07']);
  assert.deepEqual(nearestPlaces(path, [[...path]], 2), ['R08', 'edge-07']);
});

test('a path shorter than asked for is shown whole', () => {
  assert.deepEqual(nearestPlaces(['R08'], [['R08']], 2), ['R08']);
  assert.deepEqual(nearestPlaces([], [], 2), []);
});
