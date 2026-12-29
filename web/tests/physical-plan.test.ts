import { test } from 'node:test';
import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const outfile = resolve('dist/presentation/physical-plan.mjs');
await build({
  stdin: {
    contents:
      "export * from './web/src/components/physical-plan.ts'; export * from './web/src/generated/omloom/v1/workspace.ts';",
    resolveDir: process.cwd(),
  },
  bundle: true,
  platform: 'node',
  format: 'esm',
  packages: 'external',
  outfile,
  alias: { '@': resolve('web/src') },
});
// The API module names its server by the page address; nothing here sends a request.
Object.assign(globalThis, { location: new URL('http://localhost') });
const { dropStep, placementKey, placementTarget, stepSubject, PhysicalPlan, PhysicalStep } =
  await import(pathToFileURL(outfile).href);

const asset = (assetId: string) => ({ assetId, incarnation: 'i' });
const placing = (after: number[] = []) => ({
  action: { oneofKind: 'placement', placement: { item: asset('a') } },
  control: { after: after.map((step) => ({ step })) },
});
const wiring = (afterStep: number) => ({
  action: {
    oneofKind: 'wiring',
    wiring: { cable: asset('c'), basis: { oneofKind: 'afterStep', afterStep } },
  },
});

test('removing a step moves the links to the steps behind it', () => {
  // A link left on its old number would wait for unrelated work.
  const plan = PhysicalPlan.create({ steps: [placing(), placing(), placing([1]), wiring(1)] });
  assert.equal(dropStep(plan, 0), true);
  assert.equal(plan.steps.length, 3);
  assert.equal(plan.steps[1].control.after[0].step, 0);
  assert.equal(plan.steps[2].action.wiring.basis.afterStep, 0);
});
test('a link to a step before the removed one stays', () => {
  const plan = PhysicalPlan.create({ steps: [placing(), placing(), placing([0])] });
  assert.equal(dropStep(plan, 1), true);
  assert.equal(plan.steps[1].control.after[0].step, 0);
});
test('a step that others depend on is not removed', () => {
  // Both kinds of links count; a refused removal must change nothing.
  for (const dependent of [placing([0]), wiring(0)]) {
    const plan = PhysicalPlan.create({ steps: [placing(), dependent] });
    const before = PhysicalPlan.clone(plan);
    assert.equal(dropStep(plan, 0), false);
    assert.ok(PhysicalPlan.equals(plan, before));
  }
});
test('a requested unit names actual equipment only after that very unit was received', () => {
  const plan = PhysicalPlan.create({
    materials: [{ allocations: [{ unit: 1, item: asset('received') }] }],
  });
  assert.equal(placementTarget(plan, { material: { material: 0, unit: 1 } }).assetId, 'received');
  assert.equal(placementTarget(plan, { material: { material: 0, unit: 0 } }), undefined);
  assert.equal(placementTarget(plan, { material: { material: 7, unit: 1 } }), undefined);
  assert.equal(placementTarget(undefined, { item: asset('chosen') }).assetId, 'chosen');
});
test('requested units and actual equipment never share an identity', () => {
  assert.notEqual(
    placementKey({ material: { material: 0, unit: 1 } }),
    placementKey({ material: { material: 1, unit: 0 } }),
  );
  assert.equal(placementKey({ item: asset('a') }), 'a/i');
});
test('a removal without an incoming part is about the previous part', () => {
  const plan = PhysicalPlan.create();
  const step = (replacement: object) =>
    PhysicalStep.create({ action: { oneofKind: 'replacement', replacement } });
  assert.equal(stepSubject(plan, step({ previous: asset('old') })).assetId, 'old');
  assert.equal(
    stepSubject(plan, step({ previous: asset('old'), replacement: asset('new') })).assetId,
    'new',
  );
  assert.equal(stepSubject(plan, PhysicalStep.create()), undefined);
});
