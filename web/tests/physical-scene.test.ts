import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buildSync } from 'esbuild';
import type * as scene from '../src/components/physical-scene-data';
import type * as contracts from '../src/generated/omloom/v1/contracts';
import type * as workspace from '../src/generated/omloom/v1/workspace';
type AssetRef = contracts.AssetRef;
type PhysicalVolume = workspace.PhysicalVolume;
const built = buildSync({
  stdin: {
    contents:
      'export {sceneData} from "./web/src/components/physical-scene-data"; export {Item,PhysicalDefinition,PhysicalOccupancy,PhysicalSceneConnection,PhysicalView} from "./web/src/generated/omloom/v1/workspace"; export {AssetKind} from "./web/src/generated/omloom/v1/contracts";',
    resolveDir: process.cwd(),
  },
  alias: { '@': './web/src' },
  bundle: true,
  write: false,
  format: 'esm',
  platform: 'node',
  define: { 'location.origin': '"http://localhost"' },
});
const {
  sceneData,
  AssetKind: K,
  Item,
  PhysicalDefinition,
  PhysicalOccupancy,
  PhysicalSceneConnection,
  PhysicalView,
} = (await import(
  'data:text/javascript;base64,' + Buffer.from(built.outputFiles[0].contents).toString('base64')
)) as typeof scene & typeof workspace & typeof contracts;
const target = (id: string): AssetRef => ({ assetId: id, incarnation: id });
const rack = target('rack'),
  server = target('server'),
  a = target('a'),
  b = target('b'),
  cable = target('cable');
const box = (start: bigint, length = 1n): PhysicalVolume => ({
  x: { startUm: start, lengthUm: length },
  y: { startUm: start, lengthUm: length },
  z: { startUm: start, lengthUm: length },
});
const placed = (item: AssetRef, enclosure: AssetRef, volume: PhysicalVolume) =>
  PhysicalOccupancy.create({ placement: { item, enclosure, volume } });
const end = (port: AssetRef, endKey: string) =>
  PhysicalSceneConnection.create({ cable, port, endKey });
function view() {
  return PhysicalView.create({
    items: [
      { target: rack, kind: K.RACK },
      { target: server, kind: K.DEVICE },
    ],
    definitions: [{ target: rack, volume: box(90071992547409999n, 1000n) }],
  });
}
const boxOf = (scene: ReturnType<typeof sceneData>, item: AssetRef) =>
  scene.boxes.find(({ target }) => target.assetId === item.assetId)!;
test('scene origin cancellation precedes float conversion and preserves half micrometres', () => {
  // Large surveyed site offsets must not lose small geometry or round odd lengths down.
  const v = view();
  v.occupancy = [placed(server, rack, box(90071992547410001n))];
  const result = sceneData(v, rack);
  assert.equal(result.boxes.length, 2);
  assert.deepEqual(result.boxes[1].center, [0.0000025, -0.0000025, -0.0000025]);
});
test('unknown or ambiguous placements never acquire a fabricated position', () => {
  // A resource remains in the accessible list until one unambiguous measured binding exists.
  const v = view();
  assert.equal(sceneData(v, rack).missing.length, 1);
  v.occupancy = [placed(server, rack, box(1n)), placed(server, rack, box(2n))];
  assert.equal(sceneData(v, rack).missing.length, 1);
});
test('an inset usable volume does not translate measured child anchors', () => {
  // Correcting the usable interior cannot move a port measured from the chassis.
  const v = view(),
    offset = 90071992547409999n;
  v.items.push(Item.create({ target: a, kind: K.PORT }));
  const chassis = PhysicalDefinition.create({ target: server, volume: box(10n, 500n) });
  v.definitions.push(chassis);
  v.occupancy = [placed(server, rack, box(offset + 100n, 600n)), placed(a, server, box(20n, 10n))];
  const anchor = boxOf(sceneData(v, rack), a);
  assert.deepEqual(anchor.center, [0.000125, -0.000125, -0.000125]);
  chassis.volume = box(15n, 490n);
  assert.deepEqual(boxOf(sceneData(v, rack), a).center, anchor.center);
});
test('only enclosures of displayed measured children open as cutaways', () => {
  // Expanding a measured port opens its owning chassis, without opening a
  // closed sibling or manufacturing a location for an unknown component.
  const v = view();
  v.items.push(
    Item.create({ target: a, kind: K.PORT }),
    Item.create({ target: b, kind: K.DEVICE }),
  );
  const offset = 90071992547409999n;
  v.occupancy = [
    placed(server, rack, box(offset + 100n, 600n)),
    placed(b, rack, box(offset + 800n, 100n)),
  ];
  assert.equal(boxOf(sceneData(v, rack), server).cutaway, false);
  v.occupancy.push(placed(a, server, box(20n, 10n)));
  const result = sceneData(v, rack);
  assert.equal(boxOf(result, server).cutaway, true);
  assert.equal(boxOf(result, b).cutaway, false);
  assert.equal(boxOf(result, a).cutaway, false);
});
test('cables require exactly two visible located ends and never guess breakout pairs', () => {
  // A third named end or an unknown anchor cannot become an apparently surveyed route.
  const v = view();
  v.items.push(Item.create({ target: a, kind: K.PORT }), Item.create({ target: b, kind: K.PORT }));
  v.occupancy = [a, b].map((item, i) => placed(item, rack, box(90071992547410000n + BigInt(i))));
  v.sceneConnections = [end(a, 'a'), end(b, 'b')];
  v.twoEndCables = [cable];
  assert.equal(sceneData(v, rack).lines.length, 1);
  v.sceneConnections.push(end(a, 'c'));
  assert.equal(sceneData(v, rack).lines.length, 0);
  v.sceneConnections.pop();
  v.occupancy.pop();
  assert.equal(sceneData(v, rack).lines.length, 0);
});

test('two visible breakout legs without complete topology remain unpaired', () => {
  // The third accepted end may be outside this scope. Visible cardinality is
  // insufficient to establish a two-end assembly.
  const v = view();
  v.items.push(Item.create({ target: a, kind: K.PORT }), Item.create({ target: b, kind: K.PORT }));
  v.occupancy = [a, b].map((item, i) => placed(item, rack, box(90071992547410000n + BigInt(i))));
  v.sceneConnections = [end(a, 'leg-a'), end(b, 'leg-b')];
  v.twoEndCables = [];
  assert.equal(sceneData(v, rack).lines.length, 0);
});
