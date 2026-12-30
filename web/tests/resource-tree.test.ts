import assert from 'node:assert/strict';
import test from 'node:test';
import { ResourceTree, type LevelPage, type TreeEntry } from '../src/services/resource-tree.ts';

interface Entry extends TreeEntry {
  name: string;
}
class Refused extends Error {
  readonly refusal: 'moved' | 'withdrawn' | 'failed';
  constructor(refusal: 'moved' | 'withdrawn' | 'failed') {
    super(refusal);
    this.refusal = refusal;
  }
}

const PAGE = 5;

/** An inventory that answers level reads in the order and with the refusals of the server. */
class Inventory {
  revision = 1n;
  readonly levels = new Map<string, Entry[]>();
  readonly asked: string[] = [];
  readonly signals: AbortSignal[] = [];
  outage: 'withdrawn' | 'failed' | undefined;
  /** A level whose reads fail while all others are answered. */
  broken: string | undefined;
  mostAtOnce = 0;
  private answering = 0;
  private waiting: (() => void)[] | undefined;
  private heldLevel: string | undefined;

  constructor(top: string[]) {
    this.fill('', top);
  }
  fill(parent: string, names: string[]) {
    this.levels.set(
      parent,
      names.map((name) => ({ key: name, name, revision: 1n, expandable: true })),
    );
  }
  add(parent: string, name: string, key = name) {
    this.level(parent).push({ key, name, revision: ++this.revision, expandable: true });
  }
  remove(parent: string, key: string) {
    this.levels.set(
      parent,
      this.level(parent).filter((entry) => entry.key !== key),
    );
    this.revision++;
  }
  rename(parent: string, key: string, name: string) {
    const entries = this.level(parent);
    const at = entries.findIndex((entry) => entry.key === key);
    entries[at] = { ...entries[at], name, revision: ++this.revision };
  }
  names(parent = ''): string[] {
    return this.sorted(parent).map((entry) => entry.name);
  }
  /** Holds every answer, or those about one level, back until the returned function is called. */
  hold(level?: string): () => Promise<void> {
    const waiting: (() => void)[] = [];
    this.waiting = waiting;
    this.heldLevel = level;
    return async () => {
      if (this.waiting === waiting) this.waiting = undefined;
      for (const answer of waiting) answer();
      await settled();
    };
  }
  /** Answers new reads at once, while those held back so far still wait. */
  answerNew() {
    this.waiting = undefined;
  }
  judge = (error: unknown) => (error instanceof Refused ? error.refusal : 'failed');
  read = async (
    parent: Entry | undefined,
    after: Entry | undefined,
    abort: AbortSignal,
  ): Promise<LevelPage<Entry>> => {
    this.asked.push(`${parent?.key ?? ''}>${after?.name ?? ''}`);
    this.signals.push(abort);
    this.mostAtOnce = Math.max(this.mostAtOnce, ++this.answering);
    try {
      const page = this.answer(parent, after);
      if (this.waiting && (this.heldLevel ?? parent?.key ?? '') === (parent?.key ?? ''))
        await new Promise<void>((resolve) => this.waiting?.push(resolve));
      else await Promise.resolve();
      if (page instanceof Error) throw page;
      return page;
    } finally {
      this.answering--;
    }
  };
  private answer(parent: Entry | undefined, after: Entry | undefined) {
    if (this.outage) return new Refused(this.outage);
    if (this.broken === parent?.key && parent) return new Refused('failed');
    const entries = this.sorted(parent?.key ?? '');
    const place = after
      ? entries.findIndex((entry) => entry.key === after.key && entry.revision === after.revision)
      : -1;
    if (after && place < 0) return new Refused('moved');
    const rest = entries.slice(place + 1);
    return {
      entries: rest.slice(0, PAGE),
      more: rest.length > PAGE,
      revision: this.revision,
    };
  }
  private level(parent: string) {
    return this.levels.get(parent) ?? [];
  }
  private sorted(parent: string) {
    return [...this.level(parent)].sort((a, b) => order(a.name, b.name) || order(a.key, b.key));
  }
}

const order = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
/** Lets every answer that is not held back arrive, with the reads that follow from it. */
const settled = () => new Promise<void>((resolve) => setImmediate(resolve));
const numbered = (count: number, name = 'edge') =>
  Array.from({ length: count }, (_, index) => `${name}-${String(index).padStart(4, '0')}`);

function open(inventory: Inventory, limits = { reads: 4, pages: 6, ahead: 0 }) {
  return new ResourceTree<Entry>(inventory, () => {}, limits);
}
function text(tree: ResourceTree<Entry>, from = 0, to = tree.size): string[] {
  return tree
    .rows(from, to)
    .map(
      (row) => '  '.repeat(row.depth) + (row.kind === 'resource' ? row.node.entry.name : row.kind),
    );
}
function node(tree: ResourceTree<Entry>, name: string) {
  for (const row of tree.rows(0, tree.size))
    if (row.kind === 'resource' && row.node.entry.name === name) return row.node;
  throw Error(`${name} is not shown`);
}
/** Every page that the tree remembers, with those of branches that wait to be listed again. */
function remembered(tree: ResourceTree<Entry>) {
  const levels = [tree['root']];
  const pages = [];
  for (const level of levels)
    for (const page of level.pages) {
      pages.push(page);
      for (const node of page.nodes ?? []) if (node.level) levels.push(node.level);
      if (page !== level.pages[0]) continue;
      for (const { node } of level.held.values()) if (node.level) levels.push(node.level);
    }
  return pages;
}
/** What is remembered can be dropped from memory, and what has failed can be retried. */
function assertTracked(tree: ResourceTree<Entry>, message = 'tracked pages') {
  const pages = remembered(tree);
  const ids = (some: Iterable<{ id: number }>) =>
    [...some].map(({ id }) => id).sort((a, b) => a - b);
  assert.deepEqual(ids(tree['loaded']), ids(pages.filter((page) => page.nodes)), message);
  assert.deepEqual(
    ids(tree['failures']),
    ids(pages.filter((page) => page.error !== undefined)),
    message,
  );
}
/** Scrolls until nothing more appears and returns every row that was seen on the way. */
async function scrolled(tree: ResourceTree<Entry>, height = PAGE): Promise<string[]> {
  const seen: string[] = [];
  for (let from = 0; from < tree.size; from += height) {
    tree.show(from, from + height);
    await settled();
    seen.push(...text(tree, from, from + height));
  }
  return seen;
}

// A shared resource has several rows, and only one of them may be marked as current. Its place
// has to outlive a closed branch, and may be given up only when it is certainly not there.
test('a way names one of several rows of a resource and outlives its branch', async () => {
  const inventory = new Inventory(['gateway', 'prefix']);
  inventory.fill('prefix', ['gateway']);
  const tree = open(inventory);
  tree.show(0, 4);
  await settled();
  assert.equal(tree.occurrences('gateway').length, 1);
  const prefix = node(tree, 'prefix');
  tree.expand(prefix);
  await settled();
  const [first, second] = tree.occurrences('gateway');
  assert.ok(first && second);
  assert.deepEqual(tree.wayTo(first), ['gateway']);
  assert.deepEqual(tree.wayTo(second), ['prefix', 'gateway']);
  assert.equal(tree.locate(['gateway']), first);
  assert.equal(tree.locate(['prefix', 'gateway']), second);

  tree.collapse(prefix);
  assert.equal(tree.locate(['prefix', 'gateway']), 'hidden');
  assert.deepEqual(tree.occurrences('gateway'), [first]);
  tree.expand(prefix);
  assert.equal(tree.locate(['prefix', 'gateway']), 'hidden', 'its level is not read yet');
  await settled();
  assert.equal(typeof tree.locate(['prefix', 'gateway']), 'object');

  inventory.remove('prefix', 'gateway');
  tree.refresh(inventory.revision);
  await settled();
  assert.equal(tree.locate(['prefix', 'gateway']), 'gone');
  assert.equal(tree.locate(['gateway']), first);
});

test('a resource missing from the read pages of a longer level is not gone', async () => {
  const inventory = new Inventory(numbered(PAGE * 3));
  const tree = open(inventory);
  tree.show(0, 1);
  await settled();
  const last = inventory.names().at(-1)!;
  assert.equal(tree.locate([last]), 'hidden');
  await scrolled(tree);
  assert.equal(tree.locate([last]), node(tree, last));
  assert.equal(tree.locate(['nobody']), 'gone');
});

// A wide level must cost what is on the screen, not what the inventory holds.
test('only pages near the screen are read', async () => {
  const inventory = new Inventory(numbered(10_000));
  const tree = open(inventory);
  tree.show(0, 4);
  await settled();
  assert.deepEqual(inventory.asked, ['>']);
  assert.deepEqual(text(tree), [...inventory.names().slice(0, 5), 'waiting']);
  const [first] = tree.rows(0, 1);
  assert.equal(first?.kind === 'resource' && first.siblings, -1);
  tree.show(3, 6);
  await settled();
  assert.deepEqual(inventory.asked, ['>', '>edge-0004']);
  assert.equal(tree.size, 11);
});

test('a level that was read to its end knows its length', async () => {
  const inventory = new Inventory(numbered(12));
  const tree = open(inventory);
  assert.deepEqual(await scrolled(tree), inventory.names());
  const places = tree.rows(0, tree.size).map((row) => row.kind === 'resource' && row);
  assert.deepEqual(
    places.map((row) => row && [row.position, row.siblings]),
    numbered(12).map((_, index) => [index + 1, 12]),
  );
});

// Memory stays bounded while the scrollbar does not jump, and a return must not replay
// the way from the start.
test('a far page dropped from memory is read again from its own place', async () => {
  const inventory = new Inventory(numbered(100));
  const tree = open(inventory);
  await scrolled(tree);
  assert.equal(tree.size, 100);
  const kept = text(tree).filter((name) => name !== 'waiting').length;
  assert.equal(kept, 6 * PAGE);
  inventory.asked.length = 0;
  tree.show(40, 45);
  await settled();
  assert.deepEqual(inventory.asked, ['>edge-0039']);
  assert.deepEqual(text(tree, 40, 45), inventory.names().slice(40, 45));
  assert.equal(tree.size, 100);
});

// Opening one rack, chassis or card says nothing about its neighbours.
test('opening a branch reads and opens nothing else', async () => {
  const inventory = new Inventory(['R06', 'R07', 'R08']);
  inventory.fill('R07', ['core-01', 'edge-07']);
  inventory.fill('core-01', ['LC-05', 'LC-06']);
  inventory.fill('LC-06', ['31', '32']);
  const tree = open(inventory);
  tree.show(0, 20);
  await settled();
  for (const name of ['R07', 'core-01', 'LC-06']) {
    tree.expand(node(tree, name));
    await settled();
  }
  assert.deepEqual(inventory.asked, ['>', 'R07>', 'core-01>', 'LC-06>']);
  const rows = ['R06', 'R07', '  core-01', '    LC-05', '    LC-06', '      31', '      32'];
  assert.deepEqual(text(tree), [...rows, '  edge-07', 'R08']);
  const port = node(tree, '32');
  assert.equal(tree.indexOf(port), 6);
  assert.equal(tree.parentOf(port), node(tree, 'LC-06'));
});

test('an empty branch says so', async () => {
  const inventory = new Inventory(['R07']);
  const tree = open(inventory);
  tree.show(0, 5);
  await settled();
  tree.expand(node(tree, 'R07'));
  assert.deepEqual(text(tree), ['R07', '  waiting']);
  await settled();
  assert.deepEqual(text(tree), ['R07', '  empty']);
});

// A person who closes a branch before it arrives must not see it appear later.
test('closing a branch abandons its reads', async () => {
  const inventory = new Inventory(['R07', 'R08']);
  inventory.fill('R07', ['edge-07']);
  const tree = open(inventory);
  tree.show(0, 5);
  await settled();
  const answer = inventory.hold();
  const rack = node(tree, 'R07');
  tree.expand(rack);
  tree.collapse(rack);
  assert.equal(inventory.signals.at(-1)?.aborted, true);
  await answer();
  assert.deepEqual(text(tree), ['R07', 'R08']);
  tree.expand(rack);
  await settled();
  assert.deepEqual(text(tree), ['R07', '  edge-07', 'R08']);
});

test('many branches opened at once share a few reads', async () => {
  const racks = numbered(PAGE, 'R');
  const inventory = new Inventory(racks);
  for (const rack of racks) inventory.fill(rack, [`host in ${rack}`]);
  const tree = open(inventory, { reads: 2, pages: 20, ahead: 0 });
  tree.show(0, 20);
  await settled();
  for (const rack of racks) tree.expand(node(tree, rack));
  await settled();
  assert.equal(inventory.mostAtOnce, 2);
  assert.deepEqual(
    text(tree),
    racks.flatMap((rack) => [rack, `  host in ${rack}`]),
  );
});

// A shared or circular ownership must not open without end.
test('a resource already open above does not open again', async () => {
  const inventory = new Inventory(['a']);
  inventory.fill('a', ['b']);
  inventory.fill('b', ['a']);
  const tree = open(inventory);
  tree.show(0, 9);
  await settled();
  tree.expand(node(tree, 'a'));
  await settled();
  tree.expand(node(tree, 'b'));
  await settled();
  const [, , again] = tree.rows(0, 3);
  assert.ok(again?.kind === 'resource' && again.node.repeated);
  tree.expand(again.node);
  assert.equal(tree.size, 3);
});

// The screen stays as it was until the answer arrives, and what moved over a page
// boundary is neither lost nor shown twice.
test('a change is shown in place without a blank screen', async () => {
  const inventory = new Inventory(numbered(12));
  inventory.fill('edge-0004', ['disk']);
  const tree = open(inventory);
  await scrolled(tree);
  tree.show(0, 20);
  tree.expand(node(tree, 'edge-0004'));
  await settled();
  const before = text(tree);
  const answer = inventory.hold();
  inventory.add('', 'edge-0001a');
  tree.refresh(inventory.revision);
  assert.deepEqual(text(tree), before);
  await answer();
  const expected = inventory.names();
  expected.splice(expected.indexOf('edge-0004') + 1, 0, '  disk');
  assert.deepEqual(text(tree), expected);
});

// An unread tail can hide a move, but it must not keep every branch ever removed.
test('a changing first page releases old branches without reading the rest', async () => {
  const inventory = new Inventory(numbered(106));
  const tree = open(inventory);
  tree.show(0, PAGE);
  await settled();
  for (const name of numbered(100)) {
    const first = node(tree, name);
    inventory.fill(name, ['port']);
    tree.expand(first);
    await settled();
    inventory.remove('', name);
    tree.refresh(inventory.revision);
    await settled();
  }
  const level = node(tree, 'edge-0100').page.level;
  assert.equal(level.pages.length, 2);
  assert.equal(level.pages[1]?.nodes, undefined);
  assert.ok(level.held.size <= 1, `retained ${level.held.size} missing branches`);
  assert.deepEqual(text(tree, 0, PAGE), inventory.names().slice(0, PAGE));
});

// A row displaced into the still unread page can recover its open branch and focus.
test('an expanded row follows a move into the next page of the same revision', async () => {
  const inventory = new Inventory(numbered(8));
  inventory.fill('edge-0004', ['port']);
  const tree = open(inventory);
  tree.show(0, PAGE);
  await settled();
  const last = node(tree, 'edge-0004');
  tree.active = last;
  tree.expand(last);
  inventory.add('', 'a new first row');
  tree.refresh(inventory.revision);
  await settled();
  assert.equal(tree.indexOf(last), undefined);
  tree.show(PAGE, PAGE + 3);
  await settled();
  assert.equal(tree.indexOf(last), PAGE);
  assert.equal(tree.active, last);
  assert.deepEqual(text(tree, PAGE, PAGE + 2), ['edge-0004', '  port']);
});

/** A first page whose last row is open and has just been pushed to the unread next page. */
async function displaced(focus: 'row' | 'port') {
  const inventory = new Inventory(numbered(12));
  inventory.fill('edge-0004', ['port']);
  inventory.fill('edge-0000', []);
  const tree = open(inventory);
  tree.show(0, PAGE);
  await settled();
  const row = node(tree, 'edge-0004');
  tree.expand(row);
  tree.show(0, PAGE + 1);
  await settled();
  const active = focus === 'row' ? row : node(tree, 'port');
  tree.active = active;
  tree.show(0, PAGE);
  inventory.add('', 'a new first row');
  tree.refresh(inventory.revision);
  await settled();
  assert.equal(tree.indexOf(row), undefined);
  return { inventory, tree, row, active, level: row.page.level };
}

// Changes elsewhere raise the revision before the person scrolls to where the row went.
// Losing the row then would close its branch and leave the keyboard without a place.
for (const focus of ['row', 'port'] as const)
  for (const order of ['the next page first', 'the first page again before it'] as const)
    test(`a displaced branch with the focus on its ${focus} outlives other changes, ${order}`, async () => {
      const { inventory, tree, row, active } = await displaced(focus);
      for (let change = 0; change < 3; change++) {
        inventory.add('edge-0000', `elsewhere ${change}`);
        if (order === 'the next page first') tree.show(PAGE, PAGE + 1);
        inventory.asked.length = 0;
        tree.refresh(inventory.revision);
        await settled();
        if (order === 'the next page first') break;
        assert.deepEqual(inventory.asked, ['>']);
      }
      tree.show(PAGE, PAGE + 3);
      await settled();
      assert.deepEqual(text(tree, PAGE, PAGE + 2), ['edge-0004', '  port']);
      assert.equal(tree.indexOf(row), PAGE);
      assert.equal(tree.active, active);
      assert.equal(tree.indexOf(active), focus === 'row' ? PAGE : PAGE + 1);
    });

// A renamed neighbour that stays on the page says nothing about the rows it used to follow.
test('a displaced branch outlives a neighbour that moved to the front', async () => {
  const inventory = new Inventory(numbered(12));
  inventory.fill('edge-0003', ['port']);
  const tree = open(inventory);
  tree.show(0, PAGE);
  await settled();
  const row = node(tree, 'edge-0003');
  tree.expand(row);
  inventory.rename('', 'edge-0004', 'a former last row');
  inventory.add('', 'b new row');
  tree.refresh(inventory.revision);
  await settled();
  inventory.add('edge-0000', 'elsewhere');
  tree.refresh(inventory.revision);
  await settled();
  tree.show(PAGE, PAGE + 3);
  await settled();
  assert.equal(tree.indexOf(row), PAGE);
  assert.deepEqual(text(tree, PAGE, PAGE + 2), ['edge-0003', '  port']);
});

// Whether the last row moved on or was removed is unknown until the rest is read, so the
// number of such rows is limited. The one that has the keyboard is not among those given up.
for (const change of ['displaced', 'replaced'] as const)
  test(`only a few ${change} branches wait for an unread page`, async () => {
    const pages = 6;
    const { inventory, tree, row, level } = await displaced('row');
    for (const name of numbered(100, change === 'displaced' ? 'b' : 'a')) {
      // The first page grows at the front, or its last row gives way to another resource.
      const last = tree.rows(0, tree.size).findLast((it) => it.kind === 'resource');
      assert.ok(last?.kind === 'resource');
      inventory.fill(last.node.entry.key, ['port']);
      tree.expand(last.node);
      if (change === 'replaced') {
        inventory.remove('', last.node.entry.key);
        inventory.add('', last.node.entry.name, `another ${name}`);
      } else inventory.add('', name);
      tree.refresh(inventory.revision);
      await settled();
      assert.ok(level.held.size <= pages + 1, `retained ${level.held.size} branches`);
    }
    assert.equal(level.pages[1]?.nodes, undefined);
    await scrolled(tree);
    assert.equal(tree.active, row);
    assert.equal(tree.indexOf(row), text(tree).indexOf('edge-0004'));
    assert.ok(row.level);
  });

test('a displaced branch is given up once the whole level is read without it', async () => {
  const { inventory, tree, row, level } = await displaced('port');
  inventory.remove('', 'edge-0004');
  inventory.add('', 'edge-0004', 'another device');
  tree.refresh(inventory.revision);
  await settled();
  await scrolled(tree);
  assert.equal(level.held.size, 0);
  assert.equal(tree.indexOf(row), undefined);
  assert.deepEqual(text(tree), inventory.names());
});

test('withdrawn access gives up a displaced branch', async () => {
  const { inventory, tree, row, level } = await displaced('port');
  inventory.outage = 'withdrawn';
  inventory.revision++;
  tree.refresh(inventory.revision);
  await settled();
  assert.equal(level.held.size, 0);
  assertTracked(tree);
  inventory.outage = undefined;
  inventory.revision++;
  tree.refresh(inventory.revision);
  await settled();
  await scrolled(tree);
  assert.equal(tree.indexOf(row), undefined);
  assert.deepEqual(text(tree), inventory.names());
});

// The contents can fail to be read just before their owner is pushed to the next page. A retry
// has to read them, although nothing in the inventory has changed since the failure.
for (const contents of ['unread', 'outdated'] as const)
  for (const moment of ['while it is missing', 'once it is back'] as const)
    test(`${contents} contents of a displaced branch are read by a retry ${moment}`, async () => {
      const inventory = new Inventory(numbered(12));
      inventory.fill('edge-0004', ['port']);
      const tree = open(inventory);
      tree.show(0, PAGE + 1);
      await settled();
      const row = node(tree, 'edge-0004');
      if (contents === 'unread') inventory.broken = 'edge-0004';
      tree.expand(row);
      await settled();
      inventory.broken = 'edge-0004';
      const answer = inventory.hold('');
      inventory.add('', 'a new first row');
      tree.refresh(inventory.revision);
      await settled();
      const outdated = () => tree.failure instanceof Refused;
      assert.equal(outdated(), contents === 'outdated');
      tree.show(0, PAGE);
      await answer();
      assert.equal(tree.indexOf(row), undefined);
      assert.equal(outdated(), false, 'the failure left the tree with its branch');

      if (moment === 'while it is missing') {
        inventory.broken = undefined;
        tree.retry();
      }
      tree.show(PAGE, PAGE + 2);
      await settled();
      assert.equal(tree.indexOf(row), PAGE);
      if (moment === 'once it is back') {
        const shown = contents === 'unread' ? '  failed' : '  port';
        assert.deepEqual(text(tree, PAGE, PAGE + 2), ['edge-0004', shown]);
        assert.equal(outdated(), contents === 'outdated');
        inventory.broken = undefined;
        inventory.asked.length = 0;
        tree.retry();
        await settled();
        assert.deepEqual(inventory.asked, ['edge-0004>']);
      }
      assert.deepEqual(text(tree, PAGE, PAGE + 2), ['edge-0004', '  port']);
      assert.equal(tree.failure, undefined);
      assertTracked(tree);
    });

test('a displaced branch abandons its read and reads again once it is back', async () => {
  const inventory = new Inventory(numbered(12));
  inventory.fill('edge-0004', ['port']);
  const tree = open(inventory);
  tree.show(0, PAGE + 1);
  await settled();
  const row = node(tree, 'edge-0004');
  const answer = inventory.hold('edge-0004');
  tree.expand(row);
  const abandoned = inventory.signals.at(-1);
  tree.show(0, PAGE);
  inventory.add('', 'a new first row');
  tree.refresh(inventory.revision);
  await settled();
  assert.equal(tree.indexOf(row), undefined);
  assert.equal(abandoned?.aborted, true);
  await answer();
  assertTracked(tree);
  inventory.asked.length = 0;
  tree.show(PAGE, PAGE + 2);
  await settled();
  assert.deepEqual(inventory.asked, ['>edge-0003', 'edge-0004>']);
  assert.deepEqual(text(tree, PAGE, PAGE + 2), ['edge-0004', '  port']);
  assertTracked(tree);
});

// Every move takes the pages of the branch along, so they still count among the pages in
// memory, both while the branch is missing and after it has come back.
test('a branch that moves again and again keeps few of its pages', async () => {
  const pages = 6;
  const inventory = new Inventory(numbered(12));
  inventory.fill('edge-0004', numbered(100, 'port'));
  const tree = open(inventory);
  tree.show(0, PAGE);
  await settled();
  const row = node(tree, 'edge-0004');
  tree.expand(row);
  tree.active = row;
  const cached = () => remembered(tree).filter((page) => page.nodes).length;
  for (let move = 0; move < 6; move++) {
    for (const part of [0, 1, 2]) {
      const from = PAGE + (move * 3 + part) * PAGE;
      tree.show(from, from + PAGE);
      await settled();
    }
    assert.ok(cached() <= pages, `${cached()} pages before move ${move}`);
    tree.show(0, PAGE);
    inventory.asked.length = 0;
    inventory.add('', 'a new first row', `new ${move}`);
    tree.refresh(inventory.revision);
    await settled();
    assert.equal(tree.indexOf(row), undefined);
    assert.ok(cached() <= pages, `${cached()} pages while missing at move ${move}`);
    tree.show(PAGE, PAGE + 1);
    await settled();
    assert.equal(tree.indexOf(row), PAGE);
    assert.equal(tree.active, row);
    assert.ok(cached() <= pages, `${cached()} pages after move ${move}`);
    assert.deepEqual(inventory.asked, ['>', '>edge-0003']);
    inventory.remove('', `new ${move}`);
    tree.show(0, PAGE);
    tree.refresh(inventory.revision);
    await settled();
    assert.equal(tree.indexOf(row), PAGE - 1);
  }
  assertTracked(tree);
  tree.collapse(row);
  assertTracked(tree);
  assert.deepEqual(await scrolled(tree), inventory.names());
});

test('only what is on the screen is read again after a change', async () => {
  const inventory = new Inventory(numbered(30));
  const tree = open(inventory);
  await scrolled(tree);
  inventory.add('', 'edge-0026a');
  inventory.asked.length = 0;
  tree.show(25, 30);
  tree.refresh(inventory.revision);
  await settled();
  assert.deepEqual(inventory.asked, ['>edge-0024']);
  assert.deepEqual(text(tree, 25, 30), inventory.names().slice(25, 30));
});

// Reading after a renamed row would continue from its new place and skip the rest.
test('a renamed or removed boundary is found again from the page before', async () => {
  for (const change of ['rename', 'remove'] as const) {
    const inventory = new Inventory(numbered(20));
    const tree = open(inventory);
    await scrolled(tree);
    tree.show(10, 15);
    if (change === 'rename') inventory.rename('', 'edge-0009', 'zulu');
    else inventory.remove('', 'edge-0009');
    tree.refresh(inventory.revision);
    await settled();
    await settled();
    assert.deepEqual(await scrolled(tree), inventory.names(), change);
  }
});

// Losing the reread of the page before a removed boundary must not strand the next page.
test('a failed boundary recovery can resume on retry or a new revision', async () => {
  for (const recovery of ['retry', 'revision']) {
    const inventory = new Inventory(numbered(20));
    const tree = open(inventory);
    await scrolled(tree);
    tree.show(10, 15);
    inventory.remove('', 'edge-0009');
    const refused = inventory.hold();
    tree.refresh(inventory.revision);
    inventory.outage = 'failed';
    await refused();
    assert.ok(tree.failure instanceof Refused);
    assert.equal(inventory.asked.at(-1), '>edge-0004');
    inventory.outage = undefined;
    if (recovery === 'retry') tree.retry();
    else {
      inventory.add('', 'zulu');
      tree.refresh(inventory.revision);
    }
    await settled();
    assert.equal(tree.failure, undefined, recovery);
    assert.deepEqual(text(tree, 10, 15), inventory.names().slice(10, 15), recovery);
  }
});

// A read that began before the boundary was refused can still bring the same boundary, even
// at the newest revision that the tree has heard of.
test('a boundary recovery does not rely on a read that began before it', async () => {
  const inventory = new Inventory(numbered(20));
  const tree = open(inventory);
  await scrolled(tree);
  tree.show(5, 10);
  const answer = inventory.hold();
  inventory.add('', 'zulu');
  tree.refresh(inventory.revision);
  inventory.remove('', 'edge-0009');
  inventory.answerNew();
  tree.show(10, 15);
  await settled();
  await answer();
  assert.equal(tree.failure, undefined);
  assert.deepEqual(text(tree, 10, 15), inventory.names().slice(10, 15));
});

// The late answer lists the renamed row at its former place, which the tree must not believe.
test('a late answer does not take a row from a newer page for good', async () => {
  const inventory = new Inventory(numbered(15));
  const tree = open(inventory);
  await scrolled(tree);
  tree.show(10, 15);
  const answer = inventory.hold();
  inventory.add('', 'zulu');
  tree.refresh(inventory.revision);
  inventory.rename('', 'edge-0012', 'a new first name');
  inventory.answerNew();
  tree.show(0, 5);
  tree.refresh(inventory.revision);
  await settled();
  const first = inventory.names().slice(0, 5);
  assert.deepEqual(text(tree, 0, 5), first);
  await answer();
  assert.deepEqual(text(tree, 0, 5), first);
  assert.deepEqual(await scrolled(tree), inventory.names());
});

// Its own row names the failure at the start of the page, which can be above the screen.
test('a page dropped from memory reports a failed read wherever the screen begins', async () => {
  const inventory = new Inventory(numbered(100));
  const tree = open(inventory);
  await scrolled(tree);
  inventory.outage = 'failed';
  tree.show(42, 45);
  await settled();
  assert.ok(tree.failure instanceof Refused);
  inventory.outage = undefined;
  tree.retry();
  assert.equal(tree.failure, undefined, 'it is being read again');
  await settled();
  assert.equal(tree.failure, undefined);
  assert.deepEqual(text(tree, 42, 45), inventory.names().slice(42, 45));
});

// A new device under an old name is another device: its branch was never opened.
test('a replacement does not inherit the open branch', async () => {
  const inventory = new Inventory(['LC-05', 'LC-06']);
  inventory.fill('LC-06', ['31']);
  const tree = open(inventory);
  tree.show(0, 9);
  await settled();
  tree.expand(node(tree, 'LC-06'));
  await settled();
  inventory.remove('', 'LC-06');
  inventory.add('', 'LC-06', 'another card');
  tree.refresh(inventory.revision);
  await settled();
  assert.deepEqual(text(tree), ['LC-05', 'LC-06']);
});

test('withdrawn access removes the branch and asks about its owner', async () => {
  const inventory = new Inventory(['R07', 'R08']);
  inventory.fill('R07', ['edge-07']);
  const tree = open(inventory);
  tree.show(0, 9);
  await settled();
  tree.expand(node(tree, 'R07'));
  await settled();
  const answer = inventory.hold();
  inventory.outage = 'withdrawn';
  inventory.revision++;
  tree.refresh(inventory.revision);
  await answer();
  assert.deepEqual(text(tree), ['failed']);
  inventory.outage = undefined;
  inventory.remove('', 'R07');
  tree.refresh(inventory.revision);
  await settled();
  assert.deepEqual(text(tree), ['R08']);
  assert.equal(tree.failure, undefined);
});

test('a failed refresh keeps the last known rows until a retry', async () => {
  const inventory = new Inventory(['R07']);
  const tree = open(inventory);
  tree.show(0, 9);
  await settled();
  inventory.outage = 'failed';
  inventory.add('', 'R08');
  tree.refresh(inventory.revision);
  await settled();
  assert.deepEqual(text(tree), ['R07']);
  assert.ok(tree.failure instanceof Refused);
  const asked = inventory.asked.length;
  tree.show(0, 9);
  await settled();
  assert.equal(inventory.asked.length, asked, 'a failure is not repeated by scrolling');
  inventory.outage = undefined;
  tree.retry();
  await settled();
  assert.deepEqual(text(tree), ['R07', 'R08']);
  assert.equal(tree.failure, undefined);
});

// Continuous changes must neither stop the updates nor abandon every answer.
test('a change during a read is read after it', async () => {
  const inventory = new Inventory(['R07']);
  const tree = open(inventory);
  const answer = inventory.hold();
  tree.show(0, 9);
  inventory.add('', 'R08');
  tree.refresh(inventory.revision);
  inventory.add('', 'R09');
  tree.refresh(inventory.revision);
  await answer();
  assert.deepEqual(inventory.asked, ['>', '>']);
  assert.equal(inventory.signals[0]?.aborted, false);
  assert.deepEqual(text(tree), ['R07', 'R08', 'R09']);
});

test('the focused row survives its page', async () => {
  const inventory = new Inventory(numbered(100));
  const tree = open(inventory);
  tree.show(0, 5);
  await settled();
  tree.active = node(tree, 'edge-0002');
  await scrolled(tree);
  assert.equal(tree.indexOf(tree.active), 2);
  inventory.add('', 'a new first row');
  tree.refresh(inventory.revision);
  tree.show(0, 5);
  await settled();
  assert.equal(tree.indexOf(tree.active), 3);
});

// A search result leads to its place without opening the neighbours on the way.
test('the way to a known place opens level by level', async () => {
  const inventory = new Inventory(['R06', 'R07']);
  inventory.fill('R06', ['edge-01']);
  inventory.fill('R07', ['core-01', 'edge-07']);
  inventory.fill('core-01', ['LC-05', 'LC-06']);
  const tree = open(inventory);
  tree.show(0, 1);
  const reached: string[] = [];
  // The site is above the working roots, so the tree does not list it.
  tree.reveal(['Prague', 'R07', 'core-01', 'LC-06'], (place) => reached.push(place.entry.name));
  await settled();
  assert.deepEqual(reached, ['LC-06']);
  assert.deepEqual(inventory.asked, ['>', 'R07>', 'core-01>']);
  const rows = ['R06', 'R07', '  core-01', '    LC-05', '    LC-06', '  edge-07'];
  assert.deepEqual(text(tree), rows);
});

// With a full cache, trimming runs before the view can scroll to the revealed port.
test('a search result off screen stays in the tree until the view can reach it', async () => {
  const inventory = new Inventory(numbered(30));
  inventory.fill('edge-0004', ['port']);
  const tree = open(inventory);
  await scrolled(tree);
  tree.show(0, 3);
  const reached: string[] = [];
  tree.reveal(['edge-0004', 'port'], (place) => reached.push(place.entry.name));
  await settled();
  assert.deepEqual(reached, ['port']);
  assert.equal(tree.indexOf(node(tree, 'port')), 5);
});

// Finding the page of a wide level that lists the place would read all pages before it.
test('the way ends at the last ancestor that the first pages list', async () => {
  const inventory = new Inventory(['R07']);
  inventory.fill('R07', numbered(100));
  const tree = open(inventory);
  tree.show(0, 1);
  const reached: string[] = [];
  tree.reveal(['R07', 'edge-0090'], (place) => reached.push(place.entry.name));
  await settled();
  assert.deepEqual(reached, ['R07']);
  assert.deepEqual(inventory.asked, ['>', 'R07>']);
});

test('closing a branch ends the way that is being opened', async () => {
  const inventory = new Inventory(['R07']);
  inventory.fill('R07', ['core-01']);
  const tree = open(inventory);
  tree.show(0, 5);
  await settled();
  const answer = inventory.hold();
  tree.reveal(['R07', 'core-01'], () => assert.fail('the person closed the branch'));
  tree.collapse(node(tree, 'R07'));
  await answer();
  assert.deepEqual(text(tree), ['R07']);
});

// The top level also lists the address itself, so passing over its unread prefix would end there.
test('an exact way below a page dropped from memory leads to no other row', async () => {
  const inventory = new Inventory(['a-gateway', ...numbered(60)]);
  inventory.fill('edge-0010', ['a-gateway']);
  const tree = open(inventory);
  await scrolled(tree);
  tree.show(0, 5);
  await settled();
  const way = ['edge-0010', 'a-gateway'];
  assert.equal(tree.occurrences('a-gateway').length, 1);
  assert.equal(tree.locate(way), 'hidden');
  tree.revealWay(way, (place) => assert.fail(`it went to ${tree.wayTo(place).join(' / ')}`));
  await settled();
  assert.equal(tree.active, undefined);
});

// A dependency can lead back to a resource above it, whose inner row has the same key.
test('an exact way to a repeated resource does not end at its first row', async () => {
  const inventory = new Inventory(['api']);
  inventory.fill('api', ['queue']);
  inventory.fill('queue', ['api']);
  const tree = open(inventory);
  tree.show(0, 1);
  const way = ['api', 'queue', 'api'];
  const reached: string[][] = [];
  tree.revealWay(way, (place) => reached.push(tree.wayTo(place)));
  await settled();
  assert.deepEqual(reached, [way]);
});

test('a way that the person has left does not take them back when its level arrives', async () => {
  const inventory = new Inventory(['R07', 'R08']);
  inventory.fill('R07', ['core-01']);
  const tree = open(inventory);
  tree.show(0, 5);
  await settled();
  const answer = inventory.hold();
  tree.reveal(['R07', 'core-01'], () => assert.fail('the person has gone on elsewhere'));
  const chosen = node(tree, 'R08');
  tree.abandonReveal();
  tree.active = chosen;
  await answer();
  assert.equal(tree.active, chosen);
  assert.deepEqual(text(tree), ['R07', '  core-01', 'R08']);
});

// Equal names are told apart by comparing neighbours, which can be on different pages.
test('equal names are found across a page boundary', async () => {
  const inventory = new Inventory(['a', 'b', 'c', 'zulu']);
  for (const key of ['1', '2', '3', '4']) inventory.add('', 'edge-07', key);
  const tree = open(inventory);
  await scrolled(tree);
  const twins = (key: string) => {
    for (const row of tree.rows(0, tree.size))
      if (row.kind === 'resource' && row.node.entry.key === key)
        return tree
          .alike(row.node, (entry) => entry.name === row.node.entry.name)
          .map((entry) => entry.key)
          .sort();
    throw Error(`${key} is not shown`);
  };
  assert.deepEqual(twins('1'), ['2', '3', '4']);
  assert.deepEqual(twins('3'), ['1', '2', '4']);
  assert.deepEqual(twins('c'), []);
});

test('nothing is read or reported after disposal', async () => {
  const inventory = new Inventory(['R07']);
  let changes = 0;
  const tree = new ResourceTree<Entry>(inventory, () => changes++);
  const answer = inventory.hold();
  tree.show(0, 5);
  tree.dispose();
  await answer();
  tree.refresh(9n);
  assert.equal(changes, 0);
  assert.equal(inventory.asked.length, 1);
});

// Whatever sequence of changes, scrolling, opening and closing came before, reading the
// tree from the top shows exactly the inventory: nothing twice, nothing missing.
test('any history ends with the exact inventory', async () => {
  for (let seed = 1; seed <= 60; seed++) {
    let state = seed;
    const random = (limit: number) => {
      state = (state * 48271) % 2147483647;
      return state % limit;
    };
    const top = numbered(random(30));
    const inventory = new Inventory(top);
    for (const parent of top.slice(0, 6)) inventory.fill(parent, numbered(random(14), parent));
    const tree = open(inventory, { reads: 1 + random(4), pages: 2 + random(4), ahead: random(8) });
    tree.show(0, 6);
    for (let step = 0; step < 60; step++) {
      const parent = random(2) ? '' : (top[random(6)] ?? '');
      const entries = inventory.levels.get(parent) ?? [];
      const some = entries[random(entries.length || 1)];
      const from = random(tree.size);
      const [row] = tree.rows(from, from + 1);
      switch (random(8)) {
        case 0:
          inventory.add(parent, `edge-${String(random(30)).padStart(4, '0')}+`, `new ${step}`);
          break;
        case 1:
          if (some) inventory.remove(parent, some.key);
          break;
        case 2:
          if (some) inventory.rename(parent, some.key, `edge-${String(random(99))}`);
          break;
        case 3:
          tree.show(from, from + 1 + random(9));
          break;
        case 4:
          if (row?.kind === 'resource') tree.expand(row.node);
          break;
        case 5:
          if (row?.kind === 'resource') tree.collapse(row.node);
          break;
        case 6:
          tree.refresh(inventory.revision);
          break;
        default:
          await settled();
      }
      assertTracked(tree, `seed ${seed} step ${step}`);
    }
    tree.refresh(inventory.revision);
    // Changed pages are read as they come on the screen, so one pass brings all up to date.
    await scrolled(tree);
    const opened = new Set<string>();
    const seen: string[] = [];
    for (let from = 0; from < tree.size; from++) {
      tree.show(from, from + 1);
      await settled();
      const [row] = tree.rows(from, from + 1);
      if (row?.kind === 'resource' && row.node.level) opened.add(row.node.entry.key);
      if (row?.kind === 'resource') seen.push(`${row.depth} ${row.node.entry.key}`);
      else assert.equal(row?.kind, 'empty', `seed ${seed} row ${from}`);
    }
    const expected = (parent: string, depth: number): string[] =>
      [...(inventory.levels.get(parent) ?? [])]
        .sort((a, b) => order(a.name, b.name) || order(a.key, b.key))
        .flatMap((entry) => [
          `${depth} ${entry.key}`,
          ...(opened.has(entry.key) ? expected(entry.key, depth + 1) : []),
        ]);
    assert.deepEqual(seen, expected('', 0), `seed ${seed}`);
  }
});
