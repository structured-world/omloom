import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';
import { resolve } from 'node:path';
import { build } from 'esbuild';
import { parse, compileScript } from 'vue/compiler-sfc';
import type * as apiModule from '../src/components/api';
import type { EquipmentReference, Field } from '../src/generated/omloom/v1/contracts';

/** What the interface code reads of the page's address when no browser provides it. */
function servedFrom(origin: string) {
  Object.assign(globalThis, { location: new URL(origin) });
}

async function renderer(name: string): Promise<(props: object) => Promise<string>> {
  const outfile = resolve(`dist/presentation/${name}.mjs`);
  await build({
    stdin: {
      contents: `
      import component from './web/src/components/${name}.vue';
      import { i18n } from './web/src/services/i18n';
      import * as quasar from 'quasar';
      import { createSSRApp } from 'vue';
      import { renderToString } from 'vue/server-renderer';
      const components = Object.fromEntries(Object.entries(quasar).filter(([key]) => /^Q[A-Z]/.test(key)));
      export const render = props => {
        const context = { req: { headers: {} }, res: {} };
        return renderToString(createSSRApp(component, props).use(i18n).use(quasar.Quasar, { components }, context), context);
      };`,
      resolveDir: process.cwd(),
    },
    alias: { '@': './web/src' },
    bundle: true,
    platform: 'node',
    format: 'esm',
    packages: 'external',
    outfile,
    plugins: [
      {
        name: 'vue',
        setup(plugin) {
          plugin.onLoad({ filter: /\.vue$/ }, async ({ path }) => {
            const { descriptor } = parse(await readFile(path, 'utf8'), { filename: path });
            return {
              contents: compileScript(descriptor, { id: name, inlineTemplate: true }).content,
              loader: 'ts',
            };
          });
        },
      },
    ],
  });
  servedFrom('http://127.0.0.1');
  return (await import(pathToFileURL(outfile).href)).render;
}

async function api(): Promise<typeof apiModule> {
  const outfile = resolve('dist/presentation/equipment-api.mjs');
  await build({
    entryPoints: ['web/src/components/api.ts'],
    alias: { '@': './web/src' },
    bundle: true,
    platform: 'node',
    format: 'esm',
    packages: 'external',
    outfile,
  });
  servedFrom('http://127.0.0.1');
  return (await import(pathToFileURL(outfile).href)) as typeof apiModule;
}

test('equipment references keep opaque issuer key and basis distinguishable', async () => {
  // Delimiters in opaque components cannot disguise distinct references.
  const { input } = await api();
  const left = { issuer: 'a / b', key: 'c', basis: 'v1' };
  const right = { issuer: 'a', key: 'b / c', basis: 'v1' };
  for (const mode of ['model', 'alternatives']) {
    const show = (reference: EquipmentReference) =>
      input({
        name: 'model',
        value: {
          oneofKind: 'equipment',
          equipment: {
            basis: 'Reviewed label',
            assertion:
              mode === 'model'
                ? { oneofKind: 'model', model: reference }
                : {
                    oneofKind: 'alternatives',
                    alternatives: {
                      candidates: [{ value: 'Same label', reference }],
                      excluded: [],
                      exhaustive: false,
                      domain: '',
                    },
                  },
          },
        },
      });
    assert.notEqual(show(left), show(right));
    assert.match(show(left), /issuer: "a \/ b"; key: "c"; basis: "v1"/);
  }
});

test('incomplete equipment alternatives name the field that remains unknown', async () => {
  // A drive bus or manufacturer alternative is not an unresolved model identity.
  const { input } = await api();
  for (const name of ['model', 'variant', 'manufacturer', 'drive_bus']) {
    const claim: Field = {
      name,
      value: {
        oneofKind: 'equipment',
        equipment: {
          basis: 'Partial label',
          assertion: {
            oneofKind: 'alternatives',
            alternatives: { candidates: [], excluded: [], exhaustive: false, domain: '' },
          },
        },
      },
    };
    assert.ok(
      input(claim).includes(
        `Incomplete alternatives; other ${name.replaceAll('_', ' ')} values remain unknown`,
      ),
    );
  }
});

test('unnamed prefix labels use CIDR instead of clear markers', async () => {
  // Clearing an optional label must preserve a useful, distinguishable identity choice.
  const { resourceName, identityName, AssetKind, NullValue, model } = await api();
  const target = { assetId: 'example-resource', incarnation: 'current' };
  const cidr: Field = { name: 'cidr', value: { oneofKind: 'text', text: '192.0.2.0/24' } };
  const cleared: Field = {
    name: 'name',
    value: { oneofKind: 'clear', clear: NullValue.NULL_VALUE },
  };
  for (const name of [undefined, cleared]) {
    const item = model.Item.create({ kind: AssetKind.PREFIX, target, fields: name ? [name] : [] });
    assert.equal(resourceName(item, [cidr]), '192.0.2.0/24');
    assert.equal(identityName(item, [cidr]), '192.0.2.0/24 (resource)');
  }
});

test('identities with equal ends stay different in the list', async () => {
  // Without a column of names the end of the identity is all that a row says on a phone.
  const { AssetKind, key, model } = await api();
  const render = await renderer('InventoryTable');
  const items = ['16c05d72e', '26c05d72e', '0415974e6'].map((end) =>
    model.Item.create({
      kind: AssetKind.DEVICE,
      target: { assetId: `01a2c9f9-5470-721e-9bed-000${end}`, incarnation: 'current' },
      fields: [{ name: 'name', value: { oneofKind: 'text', text: 'EDGE' } }],
    }),
  );
  for (const phone of [true, false]) {
    const output = await render({
      items,
      contexts: new Map(items.map(({ target }) => [key(target), model.ItemContext.create({})])),
      columns: [{ id: 'description', name: 'description' }],
      sort: 'name',
      descending: false,
      loading: false,
      pending: false,
      opened: '',
      grouping: 'none',
      phone,
      selected: [],
      selecting: false,
    });
    const shown = [...output.matchAll(/>([0-9a-f]{8,12})</g)].map(([, end]) => end);
    assert.deepEqual(shown, ['16c05d72e', '26c05d72e', '415974e6'], `phone: ${phone}`);
  }
});

test('interface address presentation retains unknown enum numbers without crashing', async () => {
  // A newer wire enum must not make the entire selected interface unreadable.
  const render = await renderer('CurrentAddresses');
  const output = await render({
    value: {
      coverage: { source: 'fixture', observedAt: 100n, complete: true },
      observations: [
        { value: { address: '192.0.2.10', stability: 77, state: 88 }, observedAt: 100n },
      ],
    },
  });
  assert.match(output, /192\.0\.2\.10/);
  assert.match(output, /unknown \(77\)/);
  assert.match(output, /unknown \(88\)/);
  const known = await render({
    value: {
      coverage: { source: 'fixture', observedAt: 100n, complete: true },
      observations: [
        { value: { address: '192.0.2.10', stability: 1, state: 2 }, observedAt: 100n },
      ],
    },
  });
  // The renderer marks every slot of the message as a fragment.
  assert.ok(
    known.includes(
      '<!--[-->stable<!--]--> · <!--[-->deprecated<!--]--> · Observed <!--[--><time datetime="1970-01-01T00:00:00.100Z">',
    ),
    known,
  );
});

test('endpoint presentation handles unknown enums and keeps wildcard semantics', async () => {
  // Future enum variants cannot hide the service's bind or break the detail panel.
  const render = await renderer('HostNetwork');
  const service = { assetId: 'service', incarnation: 'instance' };
  const evidence = {
    coverage: { source: 'fixture', observedAt: 100n },
    services: [{ target: service, name: 'listener' }],
    observations: [
      {
        observedAt: 100n,
        value: {
          oneofKind: 'socket',
          socket: {
            service,
            protocol: 'tcp',
            family: 'IPv4',
            bind: '192.0.2.10',
            port: 443,
            addressStability: 77,
            addressState: 88,
          },
        },
      },
      {
        observedAt: 100n,
        value: {
          oneofKind: 'socket',
          socket: {
            service,
            protocol: 'tcp',
            family: 'IPv4',
            bind: '*',
            port: 8443,
            addressStability: 77,
            addressState: 88,
          },
        },
      },
    ],
  };
  const output = await render({ evidence });
  assert.match(output, /unknown \(77\).*unknown \(88\)/);
  assert.match(output, /all interfaces in this family/);
  assert.match(output, /192\.0\.2\.10:443/);
  assert.match(output, /listener/);
});
