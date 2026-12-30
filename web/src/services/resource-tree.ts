/** What the tree itself has to know about a listed resource. */
export interface TreeEntry {
  /** Exact identity: a replacement under the same name has another key. */
  readonly key: string;
  readonly revision: bigint;
  readonly expandable: boolean;
}

export interface LevelPage<E> {
  readonly entries: readonly E[];
  readonly more: boolean;
  /** Inventory revision that this page was read at. */
  readonly revision: bigint;
}

/**
 * Why a page was refused: its place in the order is `moved`, access to the level is
 * `withdrawn`, or the read `failed` and what is shown stays the last known state.
 */
export type Refusal = 'moved' | 'withdrawn' | 'failed';

export interface TreeSource<E> {
  /** Reads the children of `parent`, or the top level, that follow `after`. */
  read(parent: E | undefined, after: E | undefined, abort: AbortSignal): Promise<LevelPage<E>>;
  judge(error: unknown): Refusal;
}

/** One occurrence in the tree: a shared resource has a node on each path to it. */
export interface TreeNode<E> {
  entry: E;
  page: Page<E>;
  level: Level<E> | undefined;
  /** The same resource is already open above, so opening it here would never end. */
  readonly repeated: boolean;
}

interface Level<E> {
  readonly id: number;
  readonly parent: TreeNode<E> | undefined;
  readonly depth: number;
  readonly pages: Page<E>[];
  /** Rows of this level with everything open below it. */
  size: number;
  /** Open or focused nodes that a changed page no longer lists, longest missing first. */
  readonly held: Map<string, Held<E>>;
  heldRevision: bigint;
}

interface Held<E> {
  readonly node: TreeNode<E>;
  /** Other rows may have pushed it to a later page, so it can still be listed there. */
  readonly displaced: boolean;
}

interface Page<E> {
  readonly id: number;
  readonly level: Level<E>;
  after: E | undefined;
  /** Absent before the first read and after the page was dropped from memory. */
  nodes: TreeNode<E>[] | undefined;
  /** Own entries, or the rows that stand for them while they are not in memory. */
  count: number;
  /** False only for the unread rest of a level, whose length nobody knows. */
  known: boolean;
  size: number;
  revision: bigint;
  used: number;
  error: unknown;
  failedAt: bigint | undefined;
  waitsForPrevious: boolean;
  /** The place already refused once; a second refusal of the same one is a failure. */
  refused: E | undefined;
}

/** A place that is being opened level by level. */
interface Goal<E> {
  readonly path: readonly string[];
  /** The path starts at the top level of this tree, so none of its keys may be passed over. */
  readonly exact: boolean;
  readonly reached: (node: TreeNode<E>) => void;
}

export type TreeRow<E> = { readonly id: string; readonly depth: number } & (
  | {
      readonly kind: 'resource';
      readonly node: TreeNode<E>;
      /** Position among its siblings from 1, and their number or -1 while it is unknown. */
      readonly position: number;
      readonly siblings: number;
    }
  | { readonly kind: 'waiting' | 'empty' }
  | {
      readonly kind: 'failed';
      readonly error: unknown;
      /** Whose contents could not be read; undefined at the top level. */
      readonly parent: TreeNode<E> | undefined;
    }
);

export interface TreeLimits {
  /** Simultaneous reads, so that opening many branches leaves room for the page itself. */
  reads: number;
  /** Pages kept in memory; open branches stay beyond it. */
  pages: number;
  /** Rows read ahead of the visible ones. */
  ahead: number;
}

const LIMITS: TreeLimits = { reads: 4, pages: 40, ahead: 10 };
/** Older than every inventory revision. */
const NEVER = -1n;

/**
 * A lazily read hierarchy shown as one flat list of rows. It reads only pages that
 * `show` brings near the screen, whatever the width and depth of the hierarchy. After a
 * change it reads those pages again and keeps the shown rows until the answer arrives.
 */
export class ResourceTree<E extends TreeEntry> {
  /** The node that has the keyboard; its page is not dropped from memory. */
  active: TreeNode<E> | undefined;
  private readonly root: Level<E>;
  private readonly source: TreeSource<E>;
  private readonly changed: () => void;
  private readonly limits: TreeLimits;
  private readonly reads = new Map<Page<E>, AbortController>();
  /** Pages in memory and pages whose last read failed, also those of held branches. */
  private readonly loaded = new Set<Page<E>>();
  private readonly failures = new Set<Page<E>>();
  private goal: Goal<E> | undefined;
  private revision = 0n;
  private from = 0;
  private to = 0;
  private ids = 0;
  private clock = 0;
  private disposed = false;

  constructor(source: TreeSource<E>, changed: () => void, limits: TreeLimits = LIMITS) {
    this.source = source;
    this.changed = changed;
    this.limits = limits;
    this.root = this.level(undefined, 0);
  }

  get size(): number {
    return this.root.size;
  }

  /**
   * A failed read of rows that were known before: they are still shown, or they were dropped
   * from memory and the row that names the failure can be above the screen.
   */
  get failure(): unknown {
    for (const page of this.failures) {
      const known = page.nodes ?? (page.known && page.failedAt !== undefined);
      if (known && this.contains(page)) return page.error;
    }
    return undefined;
  }

  rows(from: number, to: number): TreeRow<E>[] {
    const rows: TreeRow<E>[] = [];
    const siblings = new Map<Level<E>, number>();
    this.walk(this.root, 0, from, to, (page, node, offset, before) => {
      const { level } = page;
      const { depth } = level;
      if (node) {
        let total = siblings.get(level);
        if (total === undefined) siblings.set(level, (total = countEntries(level)));
        const id = `${level.id}/${node.entry.key}`;
        rows.push({
          kind: 'resource',
          id,
          depth,
          node,
          position: before + offset + 1,
          siblings: total,
        });
        return;
      }
      const id = `${level.id}:${page.id}:${offset}`;
      if (page.nodes) rows.push({ kind: 'empty', id, depth });
      else if (page.failedAt !== undefined && offset === 0)
        rows.push({ kind: 'failed', id, depth, error: page.error, parent: level.parent });
      else rows.push({ kind: 'waiting', id, depth });
    });
    return rows;
  }

  /** Names the rows on the screen; what they need is read, nearest first. */
  show(from: number, to: number) {
    this.from = from;
    this.to = to;
    this.pump();
  }

  /** The inventory is now at this revision. Reads in flight finish and are then repeated. */
  refresh(revision: bigint) {
    if (revision <= this.revision) return;
    this.revision = revision;
    this.pump();
  }

  /** Reads the failed pages again; until the answer their rows wait instead of naming the failure. */
  retry() {
    for (const page of this.failures) page.failedAt = undefined;
    this.pump();
    this.changed();
  }

  expand(node: TreeNode<E>) {
    if (node.level || node.repeated || !node.entry.expandable) return;
    node.level = this.level(node, node.page.level.depth + 1);
    this.resize(node.page);
    this.pump();
    this.changed();
  }

  /** Closes a branch, abandons its reads and forgets its pages. */
  collapse(node: TreeNode<E>) {
    if (!node.level) return;
    // The person takes over from a path that is still being opened.
    this.goal = undefined;
    node.level = undefined;
    this.resize(node.page);
    this.release();
    this.pump();
    this.changed();
  }

  /** The row that shows this node, absent while the node is not in the tree. */
  indexOf(node: TreeNode<E>): number | undefined {
    let row = 0;
    for (let current = node; ;) {
      const { page } = current;
      const at = page.nodes?.indexOf(current) ?? -1;
      if (at < 0 || !page.level.pages.includes(page)) return undefined;
      for (const before of page.nodes!) {
        if (before === current) break;
        row += 1 + (before.level?.size ?? 0);
      }
      for (const before of page.level.pages) {
        if (before === page) break;
        row += before.size;
      }
      const { parent } = page.level;
      if (!parent) return page.level === this.root ? row : undefined;
      if (parent.level !== page.level) return undefined;
      row += 1;
      current = parent;
    }
  }

  /** The node this one is listed under. */
  parentOf(node: TreeNode<E>): TreeNode<E> | undefined {
    return node.page.level.parent;
  }

  /** The keys on the way to a node, which name its place even after the node itself was dropped. */
  wayTo(node: TreeNode<E>): string[] {
    const way: string[] = [];
    for (let at: TreeNode<E> | undefined = node; at; at = this.parentOf(at))
      way.unshift(at.entry.key);
    return way;
  }

  /**
   * The node at the end of a way. It is `hidden` below a closed branch or on a page that waits
   * to be read, and `gone` only when its whole level is known and does not list it.
   */
  locate(way: readonly string[]): TreeNode<E> | 'hidden' | 'gone' {
    let level: Level<E> | undefined = this.root;
    let node: TreeNode<E> | undefined;
    for (const key of way) {
      if (!level) return 'hidden';
      node = undefined;
      for (const page of level.pages) node ??= page.nodes?.find((it) => it.entry.key === key);
      if (!node) {
        const read = level.pages.every((page) => page.nodes && page.revision >= this.revision);
        return read ? 'gone' : 'hidden';
      }
      level = node.level;
    }
    return node ?? 'gone';
  }

  /** Every node of a resource among the pages in memory. */
  occurrences(key: string): TreeNode<E>[] {
    const found: TreeNode<E>[] = [];
    for (const page of this.loaded)
      if (this.contains(page))
        for (const node of page.nodes ?? []) if (node.entry.key === key) found.push(node);
    return found;
  }

  /** The unbroken run of siblings in memory around this node that are alike. */
  alike(node: TreeNode<E>, like: (entry: E) => boolean): E[] {
    const found: E[] = [];
    for (const step of [-1, 1]) {
      let { page } = node;
      let at = page.nodes?.indexOf(node) ?? -1;
      if (at < 0) return [];
      for (;;) {
        at += step;
        while (page.nodes && !page.nodes[at]) {
          const next = page.level.pages[page.level.pages.indexOf(page) + step];
          if (!next?.nodes) break;
          page = next;
          at = step > 0 ? 0 : next.nodes.length - 1;
        }
        const sibling = page.nodes?.[at];
        if (!sibling || !like(sibling.entry)) break;
        found.push(sibling.entry);
      }
    }
    return found;
  }

  /**
   * Opens the levels on the way to a resource, named by their keys from the outermost.
   * Names above the top level are passed over. It reads at most one page of each level,
   * so in a wide one it may end at an ancestor. The last row reached becomes active.
   */
  reveal(path: readonly string[], reached: (node: TreeNode<E>) => void) {
    this.head({ path, exact: false, reached });
  }

  /**
   * Opens the exact way that `wayTo` gave for a row, and never another row of its resource.
   * While the page of its first key is not in memory, everything stays as it is.
   */
  revealWay(way: readonly string[], reached: (node: TreeNode<E>) => void) {
    this.head({ path: way, exact: true, reached });
  }

  /** The person goes on elsewhere, so the levels still to come must not take them back. */
  abandonReveal() {
    this.goal = undefined;
  }

  private head(goal: Goal<E>) {
    this.goal = goal;
    this.pump();
    this.changed();
  }

  dispose() {
    this.disposed = true;
    for (const abort of this.reads.values()) abort.abort();
    this.reads.clear();
  }

  private level(parent: TreeNode<E> | undefined, depth: number): Level<E> {
    const level: Level<E> = {
      id: ++this.ids,
      parent,
      depth,
      pages: [],
      size: 1,
      held: new Map(),
      heldRevision: NEVER,
    };
    level.pages.push(this.unread(level, undefined));
    return level;
  }

  private unread(level: Level<E>, after: E | undefined): Page<E> {
    return {
      id: ++this.ids,
      level,
      after,
      nodes: undefined,
      count: 1,
      known: false,
      size: 1,
      revision: NEVER,
      used: 0,
      error: undefined,
      failedAt: undefined,
      waitsForPrevious: false,
      refused: undefined,
    };
  }

  /**
   * Visits the own rows of every page in the range. `before` counts the siblings on
   * earlier pages. Pages outside the range are passed by their size alone.
   */
  private walk(
    level: Level<E>,
    start: number,
    from: number,
    to: number,
    visit: (page: Page<E>, node: TreeNode<E> | undefined, offset: number, before: number) => void,
  ) {
    let row = start;
    let before = 0;
    for (const page of level.pages) {
      if (row >= to) return;
      const end = row + page.size;
      if (end > from) {
        if (page.nodes?.length) {
          let at = row;
          for (const [offset, node] of page.nodes.entries()) {
            if (at >= to) return;
            if (at >= from) visit(page, node, offset, before);
            at += 1;
            if (!node.level) continue;
            if (at + node.level.size > from) this.walk(node.level, at, from, to, visit);
            at += node.level.size;
          }
        } else {
          for (let at = Math.max(row, from); at < Math.min(end, to); at++)
            visit(page, undefined, at - row, before);
        }
      }
      row = end;
      before += page.count;
    }
  }

  /** Visible pages first, then those just outside, each with the pages it hangs on. */
  private wanted(): Set<Page<E>> {
    const pages = new Set<Page<E>>();
    const add = (visited: Page<E>) => {
      for (let page: Page<E> | undefined = visited; page && !pages.has(page);) {
        pages.add(page);
        page.used = ++this.clock;
        page = page.level.parent?.page;
      }
    };
    const { ahead } = this.limits;
    this.walk(this.root, 0, this.from, this.to, add);
    this.walk(this.root, 0, Math.max(0, this.from - ahead), this.to + ahead, add);
    return pages;
  }

  /** Opens what is known of the way to the goal and returns the page that hides the rest. */
  private approach(): Page<E> | undefined {
    const { goal } = this;
    if (!goal) return undefined;
    let level = this.root;
    let nearest: TreeNode<E> | undefined;
    for (const [at, key] of goal.path.entries()) {
      let node: TreeNode<E> | undefined;
      for (const page of level.pages) node ??= page.nodes?.find((it) => it.entry.key === key);
      if (!node) {
        const first = level.pages[0]!;
        if (!first.nodes && first.failedAt !== this.revision) return first;
        // The tree can start below the outermost place that the server knows.
        if (!nearest && !goal.exact) continue;
        break;
      }
      nearest = node;
      if (at === goal.path.length - 1) break;
      if (!node.level) {
        if (node.repeated || !node.entry.expandable) break;
        node.level = this.level(node, level.depth + 1);
        this.resize(node.page);
      }
      level = node.level;
    }
    this.goal = undefined;
    if (nearest) {
      // The view scrolls after this pump has trimmed the off-screen pages.
      this.active = nearest;
      goal.reached(nearest);
    }
    return undefined;
  }

  private pump() {
    if (this.disposed || this.to <= this.from) return;
    const hidden = this.approach();
    const wanted = this.wanted();
    for (const page of hidden ? new Set([hidden, ...wanted]) : wanted) {
      if (this.reads.size >= this.limits.reads) break;
      let due = page;
      while (due.waitsForPrevious) due = due.level.pages[due.level.pages.indexOf(due) - 1]!;
      if (this.reads.has(due) || due.failedAt === this.revision) continue;
      if (due.nodes && due.revision >= this.revision) continue;
      void this.read(due);
    }
    this.trim(wanted);
  }

  private async read(page: Page<E>) {
    const abort = new AbortController();
    const { after } = page;
    this.reads.set(page, abort);
    try {
      const result = await this.source.read(page.level.parent?.entry, after, abort.signal);
      if (abort.signal.aborted) return;
      this.reads.delete(page);
      // The page before it changed meanwhile: this answer starts at a former place.
      if (samePlace(after, page.after)) this.replace(page, result);
    } catch (error) {
      if (abort.signal.aborted) return;
      this.reads.delete(page);
      if (samePlace(after, page.after)) this.refuse(page, error);
    }
    this.pump();
    this.changed();
  }

  private refuse(page: Page<E>, error: unknown) {
    const { level } = page;
    const { pages, parent } = level;
    const index = pages.indexOf(page);
    const refusal = this.source.judge(error);
    if (refusal === 'moved' && index > 0 && !samePlace(page.refused, page.after)) {
      page.refused = page.after;
      const previous = pages[index - 1]!;
      previous.revision = NEVER;
      previous.failedAt = undefined;
      // An answer already on its way can be older than the change and name the same place again.
      this.reads.get(previous)?.abort();
      this.reads.delete(previous);
      page.waitsForPrevious = true;
      return;
    }
    if (refusal === 'withdrawn') {
      // Nothing of this level may stay on the screen, and its owner may be gone too.
      for (const dropped of pages.slice(1)) this.drop(dropped);
      const first = pages[0]!;
      this.forget(first);
      level.held.clear();
      this.fail(first, error);
      if (parent) parent.page.revision = NEVER;
      this.release();
      return;
    }
    this.fail(page, error);
    const next = pages[index + 1];
    if (next?.waitsForPrevious) this.fail(next, error);
  }

  private fail(page: Page<E>, error: unknown) {
    page.error = error;
    page.failedAt = this.revision;
    page.waitsForPrevious = false;
    // A retry or a newer revision gets a fresh attempt to recover this boundary.
    page.refused = undefined;
    this.failures.add(page);
  }

  private replace(page: Page<E>, result: LevelPage<E>) {
    const { level } = page;
    const { pages, held } = level;
    const { entries } = result;
    if (result.revision > this.revision) this.revision = result.revision;
    if (level.heldRevision !== result.revision) {
      this.giveUp(level);
      level.heldRevision = result.revision;
    }
    const listed = new Map(entries.map((entry) => [entry.key, entry.revision]));
    // Rows keep their order, so what stood before an unchanged row was not displaced by others.
    const settled =
      page.nodes?.findLastIndex(({ entry }) => listed.get(entry.key) === entry.revision) ?? -1;
    // A row can come from any page of the level: keep its branch and its focus.
    for (const other of pages) {
      if (!other.nodes) continue;
      const leaves = (node: TreeNode<E>) => other === page || listed.has(node.entry.key);
      if (other !== page && !other.nodes.some(leaves)) continue;
      for (const [at, node] of other.nodes.entries())
        if (leaves(node) && (node.level || node === this.active || listed.has(node.entry.key)))
          held.set(node.entry.key, { node, displaced: at > settled });
      if (other === page) continue;
      other.nodes = other.nodes.filter((node) => !leaves(node));
      other.count = other.nodes.length;
      // The newer page knew better where the row is, so it has to be read again.
      if (other.revision > result.revision) other.revision = NEVER;
      if (other.count) this.resize(other);
      else this.forget(other);
    }
    page.nodes = entries.map((entry) => {
      const node = held.get(entry.key)?.node;
      if (!node) return this.node(entry, page);
      held.delete(entry.key);
      node.entry = entry;
      node.page = page;
      return node;
    });
    page.count = entries.length;
    page.known = true;
    page.revision = result.revision;
    page.error = undefined;
    page.failedAt = undefined;
    page.waitsForPrevious = false;
    page.refused = undefined;
    this.failures.delete(page);
    this.loaded.add(page);
    this.joinRest(page, result.more);
    this.resize(page);
    this.resize(pages[0]!);
    if (pages.every((other) => other.nodes && other.revision >= this.revision)) held.clear();
    this.release();
  }

  /**
   * Forgets the missing nodes of earlier revisions that need not wait for the unread pages.
   * The way to the focus always waits. Of the others only displaced ones do, and no more of
   * them than pages are kept: unread pages may never be read, and removed rows look the same.
   */
  private giveUp({ held }: Level<E>) {
    if (!held.size) return;
    const focused = new Set<TreeNode<E>>();
    for (let node = this.active; node; node = node.page.level.parent) focused.add(node);
    for (const [key, { node, displaced }] of held)
      if (!focused.has(node) && !(displaced && node.level)) held.delete(key);
    for (const [key, { node }] of held) {
      if (held.size <= this.limits.pages) return;
      if (!focused.has(node)) held.delete(key);
    }
  }

  /** Joins the rest of the level to the new last row of this page. */
  private joinRest(page: Page<E>, more: boolean) {
    const { level } = page;
    const { pages } = level;
    const index = pages.indexOf(page);
    const last = page.nodes?.at(-1)?.entry;
    if (!more || !last) {
      for (const dropped of pages.slice(index + 1)) this.drop(dropped);
      if (!last && index > 0) this.drop(page);
      return;
    }
    const next = pages[index + 1];
    if (!next) {
      pages.push(this.unread(level, last));
      level.size += 1;
      this.grow(level.parent, 1);
      return;
    }
    if (next.after?.key !== last.key) next.revision = NEVER;
    next.after = last;
    next.waitsForPrevious = false;
  }

  private node(entry: E, page: Page<E>): TreeNode<E> {
    let above = page.level.parent;
    while (above && above.entry.key !== entry.key) above = above.page.level.parent;
    return { entry, page, level: undefined, repeated: above !== undefined };
  }

  /** Returns a page to the unread state. */
  private forget(page: Page<E>) {
    page.nodes = undefined;
    page.count = 1;
    page.known = false;
    page.revision = NEVER;
    this.loaded.delete(page);
    this.resize(page);
  }

  private drop(page: Page<E>) {
    const { level } = page;
    const at = level.pages.indexOf(page);
    level.pages.splice(at, 1);
    level.size -= page.size;
    this.grow(level.parent, -page.size);
    page.size = 0;
  }

  private resize(page: Page<E>) {
    if (!page.level.pages.includes(page)) return;
    let size = page.count;
    if (page.nodes) {
      for (const node of page.nodes) size += node.level?.size ?? 0;
      // An empty level says so in a row of its own.
      if (!page.nodes.length && page.level.pages.length === 1) size = 1;
    }
    const change = size - page.size;
    if (!change) return;
    page.size = size;
    page.level.size += change;
    this.grow(page.level.parent, change);
  }

  private grow(parent: TreeNode<E> | undefined, change: number) {
    for (let node = parent; node; node = node.page.level.parent) {
      node.page.size += change;
      node.page.level.size += change;
    }
  }

  /**
   * Abandons the reads of everything that is no longer part of the tree. The pages of a held
   * branch stay on record: they take memory, and their failures come back with the branch.
   */
  private release() {
    for (const [page, abort] of this.reads) {
      if (this.contains(page)) continue;
      abort.abort();
      this.reads.delete(page);
    }
    for (const pages of [this.loaded, this.failures])
      for (const page of pages) if (!this.contains(page, true)) pages.delete(page);
  }

  /** Whether a page is in the tree, or at least in a branch that waits to be listed again. */
  private contains(page: Page<E>, orHeld = false): boolean {
    let { level } = page;
    if (!level.pages.includes(page)) return false;
    for (;;) {
      const { parent } = level;
      if (!parent) return level === this.root;
      if (parent.level !== level) return false;
      const { level: owner, nodes } = parent.page;
      const listed = nodes?.includes(parent) && owner.pages.includes(parent.page);
      if (!listed && !(orHeld && owner.held.get(parent.entry.key)?.node === parent)) return false;
      level = owner;
    }
  }

  /** Drops the longest unseen pages, which keep their place and their number of rows. */
  private trim(wanted: ReadonlySet<Page<E>>) {
    let excess = this.loaded.size - this.limits.pages;
    if (excess <= 0) return;
    for (const page of [...this.loaded].sort((a, b) => a.used - b.used)) {
      if (excess <= 0) return;
      const { nodes } = page;
      if (!nodes?.length || wanted.has(page) || this.reads.has(page)) continue;
      if (nodes.some((node) => node.level || node === this.active)) continue;
      page.nodes = undefined;
      this.loaded.delete(page);
      excess--;
    }
  }
}

function samePlace(a: TreeEntry | undefined, b: TreeEntry | undefined): boolean {
  return a?.key === b?.key && a?.revision === b?.revision;
}

function countEntries<E>(level: Level<E>): number {
  if (!level.pages.at(-1)?.known) return -1;
  let count = 0;
  for (const page of level.pages) count += page.count;
  return count;
}
