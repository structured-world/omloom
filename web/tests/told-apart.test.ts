import assert from 'node:assert/strict';
import test from 'node:test';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { build } from 'esbuild';
import type * as siblingsModule from '../src/services/told-siblings';
import { identityEnds, isIdentityEnd, speakApart, tellApart } from '../src/services/told-apart.ts';

const id = (end: string) => `01a2c9f9-5470-721e-9bed-${end.padStart(12, '0')}`;
const marks = (listed: [end: string, words: string][]) =>
  tellApart(listed.map(([end, words]) => ({ assetId: id(end), words }))).map((mark) => mark?.words);

test('words that read like the identity of a namesake give way to identities', () => {
  // A rack can be called like the end of the identity of a device without a place.
  assert.deepEqual(
    marks([
      ['6c05d72e', ''],
      ['415974e6', '6c05d72e'],
      ['a408629c', 'R09'],
    ]),
    ['6c05d72e', '415974e6', 'R09'],
  );
  // Nobody shows that identity here, so the place still tells more.
  assert.deepEqual(
    marks([
      ['6c05d72e', 'R07'],
      ['415974e6', '6c05d72e'],
    ]),
    ['R07', '6c05d72e'],
  );
});

test('an identity that replaces words is compared with the words of a third', () => {
  assert.deepEqual(
    marks([
      ['cccccccc', 'bbbbbbbb'],
      ['bbbbbbbb', 'aaaaaaaa'],
      ['aaaaaaaa', ''],
    ]),
    ['cccccccc', 'bbbbbbbb', 'aaaaaaaa'],
  );
});

test('identities with equal ends show as much as it takes to differ', () => {
  assert.deepEqual(identityEnds([id('16c05d72e'), id('26c05d72e'), id('415974e6')]), [
    '16c05d72e',
    '26c05d72e',
    '415974e6',
  ]);
  assert.deepEqual(
    marks([
      ['16c05d72e', ''],
      ['26c05d72e', ''],
    ]),
    ['16c05d72e', '26c05d72e'],
  );
  assert.ok(isIdentityEnd(id('16c05d72e'), '16c05d72e'));
  assert.ok(!isIdentityEnd(id('16c05d72e'), ''));
});

test('only namesakes are compared', () => {
  const listed = [
    { assetId: id('6c05d72e'), words: '', name: 'EDGE' },
    { assetId: id('415974e6'), words: '6c05d72e', name: 'CORE' },
  ];
  assert.deepEqual(
    tellApart(listed, (one, other) => one.name === other.name),
    [undefined, undefined],
  );
});

/** The names that a list with these names and identities says. */
const spoken = (listed: [end: string, name: string][]) =>
  speakApart(listed.map(([end, name]) => ({ assetId: id(end), name })));

test('a recorded name that reads like another one with its words is spoken with an identity', () => {
  assert.deepEqual(
    spoken([
      ['aaaaaaaa', 'EDGE, Upper switch'],
      ['bbbbbbbb', 'EDGE, Lower switch'],
      ['cccccccc', 'EDGE, Upper switch'],
    ]),
    ['EDGE, Upper switch, aaaaaaaa', 'EDGE, Lower switch', 'EDGE, Upper switch, cccccccc'],
  );
  // The longer name can be recorded too, and so can the one after it.
  assert.deepEqual(
    spoken([
      ['dddddddd', 'EDGE, aaaaaaaa, cccccccc'],
      ['cccccccc', 'EDGE, aaaaaaaa'],
      ['aaaaaaaa', 'EDGE'],
      ['bbbbbbbb', 'EDGE'],
    ]),
    [
      'EDGE, aaaaaaaa, cccccccc, dddddddd',
      'EDGE, aaaaaaaa, cccccccc',
      'EDGE, aaaaaaaa',
      'EDGE, bbbbbbbb',
    ],
  );
});

test('a name that ends with its own identity is spoken as it is', () => {
  assert.deepEqual(
    spoken([
      ['aaaaaaaa', 'EDGE, aaaaaaaa'],
      ['bbbbbbbb', 'EDGE, aaaaaaaa'],
      ['cccccccc', '192.0.2.0/24 (cccccccc)'],
      ['dddddddd', '192.0.2.0/24 (cccccccc)'],
    ]),
    [
      'EDGE, aaaaaaaa',
      'EDGE, aaaaaaaa, bbbbbbbb',
      '192.0.2.0/24 (cccccccc)',
      '192.0.2.0/24 (cccccccc), dddddddd',
    ],
  );
  // Records without a name have equal labels when the short ends of their identities are equal.
  assert.deepEqual(
    spoken([
      ['16c05d72e', 'rack (6c05d72e)'],
      ['26c05d72e', 'rack (6c05d72e)'],
    ]),
    ['rack (6c05d72e), 16c05d72e', 'rack (6c05d72e), 26c05d72e'],
  );
});

const outfile = resolve('dist/presentation/told-siblings.mjs');
await build({
  entryPoints: ['web/src/services/told-siblings.ts'],
  bundle: true,
  platform: 'node',
  format: 'esm',
  outfile,
});
const { tellSiblings, withPlace }: typeof siblingsModule = await import(
  pathToFileURL(outfile).href
);
/** What each row of one name says beside it. */
function said(
  rows: { end: string; description?: string; kind?: string; places?: string[] }[],
  placesShown = false,
) {
  const siblings = rows.map(({ end, description = '', kind = 'device', places = ['R07'] }) => ({
    assetId: id(end),
    description,
    kind,
    mark: '',
    places,
  }));
  const told = tellSiblings(siblings, placesShown);
  return siblings.map((sibling) => {
    const { before, words } = told.get(sibling)!;
    return withPlace(before, words);
  });
}

test('a description that reads like the identity of a neighbour does not stand for it', () => {
  assert.deepEqual(
    said([
      { end: 'cf4e825d' },
      { end: '9b81f0d9', description: 'cf4e825d' },
      { end: 'f0c67065', description: 'Lower switch' },
    ]),
    ['cf4e825d', '9b81f0d9', 'Lower switch'],
  );
});

test('a description that reads like the kind of a neighbour does not stand for it', () => {
  assert.deepEqual(
    said([
      { end: 'aaaaaaaa', kind: 'rack' },
      { end: 'bbbbbbbb', description: 'rack' },
      { end: 'cccccccc', description: 'Lower switch' },
    ]),
    ['aaaaaaaa', 'bbbbbbbb', 'Lower switch'],
  );
});

test('a place that reads like the identity of a row without one does not stand for it', () => {
  // Contents of several roots stand on one level and are told apart by their places.
  assert.deepEqual(
    said([
      { end: '6c05d72e', places: [] },
      { end: '415974e6', places: ['6c05d72e'] },
      { end: 'a408629c', places: ['R09'] },
    ]),
    ['6c05d72e', '415974e6', 'R09'],
  );
});

test('rows of several places keep the place before what tells them apart in it', () => {
  assert.deepEqual(
    said([
      { end: 'aaaaaaaa', places: ['R07'], description: 'Upper' },
      { end: 'bbbbbbbb', places: ['R07'], description: 'Lower' },
      { end: 'cccccccc', places: ['R08'], description: 'Upper' },
    ]),
    ['R07 · Upper', 'R07 · Lower', 'R08'],
  );
});
