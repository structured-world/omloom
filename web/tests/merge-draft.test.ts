import assert from 'node:assert/strict';
import test from 'node:test';
import { mergeDraft } from '../src/services/merge-draft.ts';

const read = () => ({
  name: 'Rear bay',
  basis: 'imported',
  size: { known: true, x: '10', y: '20' },
  mating: undefined as { contract: string } | undefined,
});

// A change of another field must reach the open form without taking what the person has typed.
test('takes recorded values into every field the person has not changed', () => {
  const draft = { ...read(), name: 'Typed name' };
  const current = { ...read(), basis: 'operator', size: { known: true, x: '15', y: '20' } };

  assert.deepEqual(mergeDraft(draft, read(), current), []);
  assert.deepEqual(draft, { ...current, name: 'Typed name' });
});

// Two people changed one field: the typed value stays and the recorded one is reported.
test('keeps the typed value of a field another person also changed', () => {
  const draft = read();
  draft.size.x = '11';
  const current = read();
  current.size.x = '12';

  assert.deepEqual(mergeDraft(draft, read(), current), [{ path: 'size.x', value: '12' }]);
  assert.equal(draft.size.x, '11');
});

// The same value from both sides needs no decision.
test('reports no difference when both people entered the same value', () => {
  const draft = { ...read(), name: 'Front bay' };

  assert.deepEqual(mergeDraft(draft, read(), { ...read(), name: 'Front bay' }), []);
});

// The base moves with every merge, so an undecided field would otherwise look settled.
test('keeps reporting an undecided field after an unrelated later change', () => {
  const draft = { ...read(), name: 'Typed name' };
  const second = { ...read(), name: 'Recorded name' };
  const first = mergeDraft(draft, read(), second);
  const third = { ...second, basis: 'operator' };

  assert.deepEqual(
    mergeDraft(
      draft,
      second,
      third,
      first.map(({ path }) => path),
    ),
    [{ path: 'name', value: 'Recorded name' }],
  );
  assert.equal(draft.basis, 'operator');
});

// An optional group appears or disappears as a whole.
test('follows an optional group that was recorded or removed', () => {
  const draft = read();
  const recorded = { ...read(), mating: { contract: 'C14' } };

  assert.deepEqual(mergeDraft(draft, read(), recorded), []);
  assert.deepEqual(draft.mating, { contract: 'C14' });

  assert.deepEqual(mergeDraft(draft, { ...read(), mating: { contract: 'C14' } }, read()), []);
  assert.equal(draft.mating, undefined);
});

test('reports a removed group whose fields the person has changed', () => {
  const draft = { ...read(), mating: { contract: 'C20' } };

  assert.deepEqual(mergeDraft(draft, { ...read(), mating: { contract: 'C14' } }, read()), [
    { path: 'mating', value: undefined },
  ]);
  assert.deepEqual(draft.mating, { contract: 'C20' });
});
