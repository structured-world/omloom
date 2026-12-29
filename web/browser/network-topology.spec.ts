import { test, expect, type Locator, type Request } from '@playwright/test';
import { choose, openOptions } from './choose.ts';
import { withFieldHost } from './field-host.ts';
import type { AssetKind, AssetRef, SavedView } from './messages.ts';
import { sentRequest, textField, textOf, workspaceClient } from './workspace-client.ts';

interface HeldSavedView {
  ready: boolean;
  consumed: boolean;
  release: () => void;
  restore: () => void;
}

for (const width of [1440, 390])
  test(`expand and locate a recorded neighborhood at ${width}px`, async ({ page }) => {
    await withFieldHost(async (url) => {
      const { m, rpc, revision, create } = workspaceClient(url);
      const host = await create(m.AssetKind.DEVICE, 'Host');
      const port = await create(m.AssetKind.PORT, 'Root port', host);
      const iface = await create(m.AssetKind.INTERFACE, 'Differently named peer', port);
      const segment = await create(m.AssetKind.L2_DOMAIN, 'Remote segment');
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: port, to: iface, kind: m.RelationKind.CARRIES },
        }),
      });
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: iface, to: segment, kind: m.RelationKind.ON },
        }),
      });
      const before = await revision();
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${url}/#/?view=1&search=Root%20port`);
      const graph = page.getByRole('region', { name: 'Current network topology' });
      const root = graph.getByRole('button', { name: 'Root port, port', exact: true });
      await expect(root).toBeVisible();
      await expect(
        graph.getByRole('button', { name: 'Differently named peer, interface', exact: true }),
      ).toHaveCount(0);
      await root.click();
      await page.getByRole('button', { name: 'Explore recorded connections' }).click();
      const peer = graph.getByRole('button', {
        name: 'Differently named peer, interface',
        exact: true,
      });
      await expect(peer).toBeVisible();
      const position = await root.evaluate((node) => [node.style.left, node.style.top]);
      await graph.getByText('Recorded neighborhood links', { exact: true }).click();
      const carries = graph.getByRole('button', {
        name: /Show on map · Root port · carries · Differently named peer/,
      });
      await carries.click();
      await expect(graph.locator('svg path.highlighted')).toHaveCount(1);
      await expect(graph.locator('.network-topology-node.link-end')).toHaveCount(2);
      // Both endpoints stay marked, but only the keyboard target has a focus ring.
      await page.keyboard.press('Tab');
      await root.focus();
      await expect(root).toHaveCSS('outline-style', 'solid');
      await expect(root).toHaveCSS('outline-width', '3px');
      if (width === 1440) {
        // On desktop the diagram returns before the inventory clears the inspected
        // selection. Keyboard focus must remain distinct on that selected endpoint.
        await peer.click();
        const close = page.getByRole('button', { name: 'Close resource details' });
        await expect(close).toBeVisible();
        const held = Promise.withResolvers<void>();
        await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
          const { command } = sentRequest(route);
          if (command.oneofKind === 'query' && !command.query.focus) await held.promise;
          await route.continue();
        });
        try {
          await close.click();
          await expect(peer).toHaveAttribute('aria-current', 'true');
          await expect(peer).toBeVisible();
          await page.keyboard.press('Tab');
          await root.focus();
          await expect(peer).toHaveCSS('outline-style', 'none');
          const selection = await peer.evaluate((node) => getComputedStyle(node).boxShadow);
          expect(selection).toContain('0px 0px 0px 2px');
          await peer.focus();
          await expect(peer).toHaveCSS('box-shadow', selection);
          await expect(peer).toHaveCSS('outline-width', '3px');
          await expect(peer).toHaveCSS('outline-offset', '3px');
          // A retained selection during loading must never become a detail parent.
          await root.click();
        } finally {
          held.resolve();
          await page.unrouteAll({ behavior: 'wait' });
        }
        const details = page.getByRole('region', { name: 'Resource details' });
        await expect(
          details.getByRole('heading', { name: 'Root port', exact: true }),
        ).toBeVisible();
        await close.click();
        await expect(details).toBeHidden();
        await expect(peer).toBeVisible();
        await expect(peer).not.toHaveAttribute('aria-current', 'true');
      }
      await graph.getByRole('button', { name: 'Show Differently named peer', exact: true }).click();
      await graph.getByRole('button', { name: 'Clear highlight', exact: true }).press('Enter');
      await expect(carries).toBeFocused();
      await expect(graph.locator('svg path.highlighted')).toHaveCount(0);
      await choose(
        graph.getByRole('combobox', { name: 'Expansion subject' }),
        'Differently named peer',
      );
      await graph.getByRole('button', { name: 'Expand', exact: true }).click();
      const remote = graph.getByRole('button', { name: 'Remote segment, l2 domain', exact: true });
      await expect(remote).toBeVisible();
      await graph.getByRole('button', { name: 'Collapse', exact: true }).click();
      await expect(remote).toHaveCount(0);
      await expect(peer).toBeVisible();
      expect(await root.evaluate((node) => [node.style.left, node.style.top])).toEqual(position);
      await peer.click();
      await page
        .getByRole('region', { name: 'Resource details' })
        .getByRole('button', { name: 'Close resource details' })
        .click();
      await expect(peer).toBeVisible();
      expect(await root.evaluate((node) => [node.style.left, node.style.top])).toEqual(position);
      await page.getByRole('button', { name: 'Table', exact: true }).click();
      await expect(
        graph
          .getByRole('list', { name: 'Neighborhood resources' })
          .getByRole('button', { name: 'Differently named peer', exact: true }),
      ).toBeVisible();
      await expect(carries).toBeVisible();
      // Locating either endpoint from the table must bring back the diagram.
      await carries.click();
      await expect(root).toBeInViewport();
      await page.getByRole('button', { name: 'Table', exact: true }).click();
      await graph.getByRole('button', { name: 'Show Differently named peer', exact: true }).click();
      await expect(peer).toBeInViewport();
      await graph.getByRole('button', { name: 'Clear highlight', exact: true }).click();
      await expect(peer).toBeVisible();
      expect(await root.evaluate((node) => [node.style.left, node.style.top])).toEqual(position);
      await choose(graph.getByRole('combobox', { name: 'Expansion subject' }), 'Root port');
      await choose(graph.getByRole('combobox', { name: 'Relationship type' }), 'carries');
      await graph.getByRole('button', { name: 'Expand', exact: true }).click();
      await expect(graph.locator('svg path')).toHaveCount(1);
      await expect(peer).toBeVisible();
      await carries.click();
      await choose(graph.getByRole('combobox', { name: 'Relationship direction' }), 'Incoming');
      await graph.getByRole('button', { name: 'Expand', exact: true }).click();
      await expect(graph.locator('svg path')).toHaveCount(0);
      await expect(graph.getByText('This link is no longer shown in this view.')).toBeVisible();
      await expect(graph.locator('.network-topology-node.link-end')).toHaveCount(0);
      await expect(root).toBeVisible();
      await graph.getByRole('button', { name: /Root port.*incoming.*Clear filter/ }).click();
      await expect(carries).toBeVisible();
      expect(await revision()).toBe(before);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
    });
  });

for (const width of [1440, 390])
  test(`known topology supports inspect, arrange and table at ${width}px`, async ({ page }) => {
    // The diagram reads recorded links, and local presentation edits only write on explicit save.
    await withFieldHost(async (url) => {
      const { m, rpc, revision } = workspaceClient(url);
      await rpc({
        oneofKind: 'address',
        address: m.Address.create({ address: '192.0.2.9/24', createPrefix: true }),
      });
      const before = await revision();
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${url}/#/?view=1`);
      const graph = page.getByRole('region', { name: 'Current network topology' });
      const node = graph.getByRole('button', { name: '192.0.2.9, address reference', exact: true });
      await expect(node).toBeVisible();
      await expect(node).toHaveAccessibleName('192.0.2.9, address reference');
      await expect(graph.locator('svg path')).toHaveCount(1);
      await graph.getByRole('button', { name: 'Fit', exact: true }).click();
      await node.focus();
      await node.press('Enter');
      const detail = page.getByRole('region', { name: 'Resource details' });
      await expect(detail.getByRole('heading', { name: '192.0.2.9', exact: true })).toBeFocused();
      await detail.getByRole('button', { name: 'Close resource details' }).click();
      await expect(node).toBeFocused();
      await graph.getByRole('button', { name: 'Arrange', exact: true }).click();
      const left = await node.evaluate((el) => el.style.left);
      await node.press('ArrowRight');
      await expect.poll(() => node.evaluate((el) => el.style.left)).not.toBe(left);
      expect(await revision()).toBe(before);
      await graph.getByRole('button', { name: 'Done arranging' }).click();
      await page.getByRole('button', { name: 'Save view', exact: true }).click();
      const dialog = page.getByRole('dialog', { name: 'Save workspace view' });
      await dialog.getByLabel('Name', { exact: true }).fill('Arranged network');
      await dialog.getByRole('button', { name: 'Save personal view' }).click();
      await expect(dialog).toBeHidden();
      await page.reload();
      await page.getByRole('button', { name: '◦ Arranged network', exact: true }).click();
      await expect(page).toHaveURL(/(?:\?|&)saved=/);
      await expect(node).toHaveCSS('left', `${parseInt(left) + 16}px`);
      await page.reload();
      await expect(node).toHaveCSS('left', `${parseInt(left) + 16}px`);
      await page.getByRole('button', { name: 'Table', exact: true }).click();
      await expect(graph).toHaveCount(0);
      await expect(
        page
          .getByRole(width === 390 ? 'listitem' : 'table')
          .getByRole('button', { name: '192.0.2.9', exact: true }),
      ).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
    });
  });

test('network history restores the positions of the selected view', async ({ page }) => {
  // Back and Forward restore the matching saved layout without an explicit sidebar click.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const target = (
      await rpc({ oneofKind: 'address', address: m.Address.create({ address: '192.0.2.12' }) })
    ).mutation.targets[0];
    for (const [name, x] of [
      ['Map A', 96],
      ['Map B', -224],
    ] as const) {
      await rpc({
        oneofKind: 'saveView',
        saveView: m.SaveView.create({
          view: {
            name,
            query: m.Query.create({
              view: m.View.NETWORK,
              limit: 25,
              network: { layout: { pins: [{ target, x, y: 64 }] } },
            }),
          },
        }),
      });
    }
    await page.goto(`${url}/#/?view=1`);
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const node = graph.getByRole('button', { name: '192.0.2.12, address reference', exact: true });
    await page.getByRole('button', { name: '◦ Map A', exact: true }).click();
    await expect(page).toHaveURL(/saved=/);
    await expect(node).toBeVisible();
    await expect(node).toHaveCSS('left', '96px');
    await page.getByRole('button', { name: '◦ Map B', exact: true }).click();
    await expect(node).toHaveCSS('left', '-224px');
    await page.goBack();
    await expect(node).toHaveCSS('left', '96px');
    await page.goForward();
    await expect(node).toHaveCSS('left', '-224px');
    await node.click();
    const detail = page.getByRole('region', { name: 'Resource details' });
    await expect(detail.getByRole('heading', { name: '192.0.2.12', exact: true })).toBeVisible();
    await detail.getByRole('button', { name: 'Close resource details' }).click();
    await graph.getByRole('button', { name: 'Arrange', exact: true }).click();
    await node.press('ArrowRight');
    await expect(node).toHaveCSS('left', '-208px');
  });
});

test('dragging the first network card preserves pointer displacement across the origin', async ({
  page,
}) => {
  // Multiple pointer updates must not amplify a move beyond the left or top edge.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    await rpc({ oneofKind: 'address', address: m.Address.create({ address: '192.0.2.13' }) });
    await page.goto(`${url}/#/?view=1`);
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const node = graph.getByRole('button', { name: '192.0.2.13, address reference', exact: true });
    await graph.getByRole('button', { name: 'Arrange', exact: true }).click();
    const start = await node.evaluate((el) => ({
      x: parseInt(el.style.left),
      y: parseInt(el.style.top),
    }));
    const box = (await node.boundingBox())!;
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    await page.mouse.move(x, y);
    await page.mouse.down();
    for (const delta of [24, 36, 48]) {
      await page.mouse.move(x - delta, y - delta);
      await expect(node).toHaveCSS('left', `${start.x - delta}px`);
      await expect(node).toHaveCSS('top', `${start.y - delta}px`);
    }
    await page.mouse.up();
    await expect(node).toHaveCSS('left', `${start.x - 48}px`);
    await expect(node).toHaveCSS('top', `${start.y - 48}px`);
  });
});

test('an earlier network view response cannot win after a second selection', async ({ page }) => {
  // Serve the older request first, while the newer selection is still waiting.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    for (const name of ['Old selection', 'New selection']) {
      await rpc({
        oneofKind: 'saveView',
        saveView: m.SaveView.create({
          view: { name, query: m.Query.create({ view: m.View.NETWORK, search: name, limit: 25 }) },
        }),
      });
    }
    await page.goto(`${url}/#/?view=1`);
    const first = page.getByRole('button', { name: '◦ Old selection', exact: true });
    const second = page.getByRole('button', { name: '◦ New selection', exact: true });
    await expect(second).toBeVisible();
    const release = [Promise.withResolvers<void>(), Promise.withResolvers<void>()];
    const arrived = [Promise.withResolvers<void>(), Promise.withResolvers<void>()];
    let count = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const command = sentRequest(route).command;
      if (command.oneofKind !== 'views' || count === 2) return route.continue();
      const index = count++;
      arrived[index].resolve();
      await release[index].promise;
      await route.continue();
    });
    try {
      await first.click();
      await arrived[0].promise;
      await second.click();
      await arrived[1].promise;
      const returned = page.waitForResponse(
        (response) =>
          response.url().endsWith('/omloom.workspace.v1.Workspace/Call') &&
          sentRequest(response.request()).command.oneofKind === 'views',
      );
      release[0].resolve();
      await returned;
      release[1].resolve();
      await expect(page).toHaveURL(/search=New\+selection/);
    } finally {
      for (const gate of release) gate.resolve();
    }
  });
});

test('returning to a route does not revive a pending saved view selection', async ({ page }) => {
  // Hold the complete HTTP response before delivery to the app, across a round trip in history.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    await rpc({
      oneofKind: 'saveView',
      saveView: m.SaveView.create({
        view: { name: 'Pending map', query: m.Query.create({ view: m.View.NETWORK, limit: 25 }) },
      }),
    });
    await page.goto(`${url}/#/?view=1`);
    const pending = page.getByRole('button', { name: '◦ Pending map', exact: true });
    await expect(pending).toBeVisible();
    await page.exposeFunction(
      'isSavedViewsRequest',
      (body: number[]) =>
        m.Request.fromBinary(Uint8Array.from(body).subarray(5)).command.oneofKind === 'views',
    );
    const held = await page.evaluateHandle(() => {
      const { isSavedViewsRequest } = globalThis as unknown as {
        isSavedViewsRequest: (body: number[]) => Promise<boolean>;
      };
      const nativeFetch = window.fetch.bind(window);
      const gate = Promise.withResolvers<void>();
      const reply: HeldSavedView = {
        ready: false,
        consumed: false,
        release: gate.resolve,
        restore: () => {
          window.fetch = nativeFetch;
        },
      };
      window.fetch = async (input, init) => {
        const response = await nativeFetch(input, init);
        if (
          reply.ready ||
          !response.url.endsWith('/omloom.workspace.v1.Workspace/Call') ||
          !(init?.body instanceof Uint8Array) ||
          !(await isSavedViewsRequest(Array.from(init.body)))
        )
          return response;
        const bytes = new Uint8Array(await response.arrayBuffer());
        reply.ready = true;
        await gate.promise;
        let sent = false;
        const body = new ReadableStream(
          {
            pull(controller) {
              if (!sent) {
                sent = true;
                controller.enqueue(bytes);
              } else {
                controller.close();
                reply.consumed = true;
              }
            },
          },
          { highWaterMark: 0 },
        );
        return new Response(body, { status: response.status, headers: response.headers });
      };
      return reply;
    });
    try {
      await pending.click();
      await expect.poll(() => held.evaluate((reply) => reply.ready)).toBe(true);
      await page.getByRole('button', { name: 'Table', exact: true }).click();
      await expect(page).toHaveURL(/networkTable=1/);
      await page.goBack();
      await expect(page).toHaveURL(/view=1$/);
      await held.evaluate((reply) => reply.release());
      await expect.poll(() => held.evaluate((reply) => reply.consumed)).toBe(true);
      await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(resolve)));
      await expect(page).toHaveURL(/view=1$/);
    } finally {
      await held.evaluate((reply) => {
        reply.release();
        reply.restore();
      });
    }
  });
});

test('network navigator expands a software product to its releases', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const product = await create(m.AssetKind.SOFTWARE_PRODUCT, 'Gateway software');
    const release = await create(m.AssetKind.SOFTWARE_RELEASE, 'Gateway release');
    await rpc({
      oneofKind: 'relation',
      relation: m.Relationship.create({
        relation: { from: release, to: product, kind: m.RelationKind.RELEASE_OF },
      }),
    });
    await page.goto(`${url}/#/?view=1`);
    await page.getByText('Resource navigator', { exact: true }).click();
    const navigator = page.getByRole('navigation', { name: 'Network resources' });
    await navigator.getByRole('button', { name: 'Expand Gateway software', exact: true }).click();
    await expect(
      navigator.getByRole('button', { name: 'Gateway release', exact: true }),
    ).toBeVisible();
  });
});

test('selecting a network segment opens its recorded participants', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const vm = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.VIRTUAL_MACHINE,
          changes: [
            { name: 'name', value: { oneofKind: 'text', text: 'VM without a known interface' } },
          ],
        }),
      })
    ).mutation.targets[0];
    await rpc({
      oneofKind: 'segment',
      segment: m.Segment.create({
        name: 'Application network',
        participants: [{ subject: vm }],
      }),
    });
    await page.goto(`${url}/#/?view=1`);
    await page.getByText('Resource navigator', { exact: true }).click();
    await page
      .getByRole('navigation', { name: 'Network resources' })
      .getByRole('button', { name: 'Application network', exact: true })
      .click();
    const panel = page.getByRole('region', { name: 'L2 participation' });
    await panel.getByRole('button', { name: 'Show memberships' }).click();
    await expect(
      panel.getByRole('button', { name: 'VM without a known interface', exact: true }),
    ).toBeVisible();
    await expect(panel.getByText('interface unknown', { exact: false })).toBeVisible();
  });
});

for (const width of [1440, 390])
  test(`network navigator opens a nested device branch at ${width}px`, async ({ page }) => {
    // Owners are navigable independently from the network kinds in the diagram.
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const site = await create(m.AssetKind.SITE, 'Main site');
      const host = await create(m.AssetKind.DEVICE, 'Core switch', site);
      await create(m.AssetKind.INTERFACE, 'Uplink', host);
      const peer = await create(m.AssetKind.DEVICE, 'Peer switch', site);
      await create(m.AssetKind.INTERFACE, 'Peer uplink', peer);
      await create(m.AssetKind.L2_DOMAIN, 'Unrelated segment');
      await page.setViewportSize({ width, height: 850 });
      await page.goto(`${url}/#/?view=1`);
      const graph = page.getByRole('region', { name: 'Current network topology' });
      await expect(
        graph.getByRole('button', { name: 'Uplink, interface', exact: true }),
      ).toBeVisible();
      await page.getByText('Resource navigator', { exact: true }).click();
      const navigator = page.getByRole('navigation', { name: 'Network resources' });
      await navigator.getByRole('button', { name: 'Main site', exact: true }).click();
      await expect(page.locator('[aria-label="Selected network scope"]')).toContainText(
        'Main site',
      );
      await expect(
        graph.getByRole('button', { name: 'Uplink, interface', exact: true }),
      ).toBeVisible();
      await expect(
        graph.getByRole('button', { name: 'Peer uplink, interface', exact: true }),
      ).toBeVisible();
      await expect(
        graph.getByRole('button', { name: 'Unrelated segment, l2 domain', exact: true }),
      ).toHaveCount(0);
      await navigator.getByRole('button', { name: 'Expand Main site', exact: true }).click();
      await expect(navigator.getByRole('button', { name: 'Uplink', exact: true })).toHaveCount(0);
      await navigator.getByRole('button', { name: 'Expand Core switch', exact: true }).click();
      await expect(navigator.getByRole('button', { name: 'Uplink', exact: true })).toBeVisible();
      await navigator.getByRole('button', { name: 'Expand Peer switch', exact: true }).click();
      await expect(
        navigator.getByRole('button', { name: 'Peer uplink', exact: true }),
      ).toBeVisible();
      await expect(navigator.getByRole('button', { name: 'Uplink', exact: true })).toBeVisible();
      await navigator.getByRole('button', { name: 'Core switch', exact: true }).click();
      await expect(
        graph.getByRole('button', { name: 'Uplink, interface', exact: true }),
      ).toBeVisible();
      await expect(
        graph.getByRole('button', { name: 'Peer uplink, interface', exact: true }),
      ).toHaveCount(0);
      await expect(
        graph.getByRole('button', { name: 'Unrelated segment, l2 domain', exact: true }),
      ).toHaveCount(0);
      await page.getByRole('button', { name: 'Table', exact: true }).click();
      await expect(
        page
          .getByRole('region', { name: 'Inventory', exact: true })
          .locator('tbody, .q-item')
          .getByRole('button', { name: 'Uplink', exact: true }),
      ).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
    });
  });

test('saving a resource refreshes its expanded navigator level', async ({ page }) => {
  // A rename should update the open branch without a collapse or page reload.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const site = await create(m.AssetKind.SITE, 'Main site');
    const host = await create(m.AssetKind.DEVICE, 'Core switch', site);
    await create(m.AssetKind.INTERFACE, 'Old uplink', host);
    await page.goto(`${url}/#/?view=1`);
    await page.getByText('Resource navigator', { exact: true }).click();
    const navigator = page.getByRole('navigation', { name: 'Network resources' });
    await navigator.getByRole('button', { name: 'Expand Main site', exact: true }).click();
    await navigator.getByRole('button', { name: 'Expand Core switch', exact: true }).click();
    await page
      .getByRole('region', { name: 'Current network topology' })
      .getByRole('button', { name: 'Old uplink, interface', exact: true })
      .click();
    const detail = page.getByRole('region', { name: 'Resource details' });
    await detail.getByRole('button', { name: 'Edit resource', exact: true }).click();
    const editor = page.getByRole('dialog');
    await choose(editor.getByLabel('Name change', { exact: true }), 'Set');
    await editor.getByLabel('Name', { exact: true }).fill('Renamed uplink');
    await editor.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(
      detail.getByRole('heading', { name: 'Renamed uplink', exact: true }),
    ).toBeVisible();
    await expect(
      navigator.getByRole('button', { name: 'Renamed uplink', exact: true }),
    ).toBeVisible();
    await expect(navigator.getByRole('button', { name: 'Old uplink', exact: true })).toHaveCount(0);
  });
});

test('inventory refresh reloads site options', async ({ page }) => {
  // The initial read must have completed before the new site exists.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    await create(m.AssetKind.SITE, 'Initial site');
    await page.goto(`${url}/#/?view=1`);
    const picker = page.getByRole('combobox', { name: 'Site', exact: true });
    const before = await openOptions(picker);
    await expect(before.getByRole('option', { name: 'Initial site', exact: true })).toHaveCount(1);
    await expect(before.getByRole('option', { name: 'New site', exact: true })).toHaveCount(0);
    await page.keyboard.press('Escape');
    await create(m.AssetKind.SITE, 'New site');
    await page.getByRole('button', { name: 'Refresh', exact: true }).click();
    const after = await openOptions(picker);
    await expect(after.getByRole('option', { name: 'New site', exact: true })).toHaveCount(1);
  });
});

test('Network table can compare nested interfaces and inspect a recorded segment', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const site = await create(m.AssetKind.SITE, 'Main site');
    const host = await create(m.AssetKind.DEVICE, 'Switch', site);
    const first = await create(m.AssetKind.INTERFACE, 'First uplink', host);
    await create(m.AssetKind.INTERFACE, 'Second uplink', host);
    const segment = await create(m.AssetKind.L2_DOMAIN, 'Recorded segment');
    await rpc({
      oneofKind: 'relation',
      relation: m.Relationship.create({
        relation: {
          from: first,
          to: segment,
          kind: m.RelationKind.ON,
        },
      }),
    });
    await page.goto(`${url}/#/?view=1&networkTable=1`);
    await page.getByText('Resource navigator', { exact: true }).click();
    await page
      .getByRole('navigation', { name: 'Network resources' })
      .getByRole('button', { name: 'Main site', exact: true })
      .click();
    await page.getByRole('checkbox', { name: 'Select First uplink' }).check();
    await page.getByRole('checkbox', { name: 'Select Second uplink' }).check();
    await page.getByRole('button', { name: 'Compare identity', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Compare identity' });
    await expect.soft(dialog.getByRole('heading', { name: 'First uplink' })).toBeVisible();
    await expect.soft(dialog.getByRole('heading', { name: 'Second uplink' })).toBeVisible();
    await dialog.getByRole('button', { name: 'Close dialog', exact: true }).click();
    await page
      .getByRole('table')
      .getByRole('button', { name: 'First uplink', exact: true })
      .click();
    await expect(
      page
        .getByRole('region', { name: 'Resource details' })
        .getByRole('button', { name: 'on · Recorded segment' }),
    ).toBeVisible();
  });
});

test('history checks whether a saved map still exists', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const target = (
      await rpc({ oneofKind: 'address', address: m.Address.create({ address: '192.0.2.20' }) })
    ).mutation.targets[0];
    const view = (
      await rpc({
        oneofKind: 'saveView',
        saveView: m.SaveView.create({
          view: {
            name: 'Removed map',
            query: m.Query.create({
              view: m.View.NETWORK,
              limit: 25,
              network: { layout: { pins: [{ target, x: 128, y: 64 }] } },
            }),
          },
        }),
      })
    ).views.items[0];
    await page.goto(`${url}/#/?view=1`);
    await page.getByRole('button', { name: '◦ Removed map', exact: true }).click();
    const node = page
      .getByRole('region', { name: 'Current network topology' })
      .getByRole('button', { name: '192.0.2.20, address reference', exact: true });
    await expect(node).toHaveCSS('left', '128px');
    await page.getByRole('button', { name: 'Hardware', exact: true }).click();
    await rpc({ oneofKind: 'saveView', saveView: m.SaveView.create({ view, remove: true }) });
    await page.goBack();
    await expect(
      page.getByRole('alert').filter({ hasText: 'This saved view is no longer available.' }),
    ).toBeVisible();
    await expect(node).toHaveCSS('left', '32px');
  });
});

test('back from the table rechecks the same saved map', async ({ page }) => {
  // Back reloads untouched positions and preserves edits to the same map.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const target = (
      await rpc({ oneofKind: 'address', address: m.Address.create({ address: '192.0.2.21' }) })
    ).mutation.targets[0];
    const edited = (
      await rpc({ oneofKind: 'address', address: m.Address.create({ address: '192.0.2.24' }) })
    ).mutation.targets[0];
    const view = (
      await rpc({
        oneofKind: 'saveView',
        saveView: m.SaveView.create({
          view: {
            name: 'Shared layout',
            query: m.Query.create({
              view: m.View.NETWORK,
              limit: 25,
              network: {
                layout: {
                  pins: [
                    { target, x: 128, y: 64 },
                    { target: edited, x: 128, y: 160 },
                  ],
                },
              },
            }),
          },
        }),
      })
    ).views.items[0];
    await page.goto(`${url}/#/?view=1`);
    await page.getByRole('button', { name: '◦ Shared layout', exact: true }).click();
    const node = page.getByRole('button', { name: '192.0.2.21, address reference', exact: true });
    await expect(node).toHaveCSS('left', '128px');
    const moved = page.getByRole('button', { name: '192.0.2.24, address reference', exact: true });
    await page.getByRole('button', { name: 'Arrange', exact: true }).click();
    await moved.press('ArrowRight');
    await expect(moved).toHaveCSS('left', '144px');
    await page.getByRole('button', { name: 'Done arranging' }).click();
    await page.getByRole('button', { name: 'Table', exact: true }).click();
    await expect(page.getByRole('table')).toBeVisible();
    view.query.network.layout.pins[0].x = 224;
    await rpc({ oneofKind: 'saveView', saveView: m.SaveView.create({ view }) });
    await page.goBack();
    await expect(node).toHaveCSS('left', '224px');
    await expect(moved).toHaveCSS('left', '144px');
  });
});

test('late saved layout preserves a manual move and restores untouched cards', async ({ page }) => {
  // A real saved-view response arrives after arranging one card on the newly loaded map.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const addresses = ['192.0.2.22', '192.0.2.23'];
    const pins = [];
    for (const address of addresses) {
      const target = (await rpc({ oneofKind: 'address', address: m.Address.create({ address }) }))
        .mutation.targets[0];
      pins.push({ target, x: 512, y: 64 + 100 * pins.length });
    }
    await rpc({
      oneofKind: 'saveView',
      saveView: m.SaveView.create({
        view: {
          name: 'Delayed layout',
          query: m.Query.create({ view: m.View.NETWORK, limit: 25, network: { layout: { pins } } }),
        },
      }),
    });
    await page.goto(`${url}/#/?view=1`);
    await page.getByRole('button', { name: '◦ Delayed layout', exact: true }).click();
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const [moved, untouched] = addresses.map((address) =>
      graph.getByRole('button', { name: `${address}, address reference`, exact: true }),
    );
    await expect(untouched).toHaveCSS('left', '512px');
    await page.getByRole('button', { name: 'Hardware', exact: true }).click();
    const ready = Promise.withResolvers<void>();
    const release = Promise.withResolvers<void>();
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const data = route.request().postDataBuffer();
      if (!data || m.Request.fromBinary(data.subarray(5)).command.oneofKind !== 'views')
        return route.continue();
      const response = await route.fetch();
      ready.resolve();
      await release.promise;
      await route.fulfill({ response });
    });
    try {
      await page.goBack();
      await ready.promise;
      await graph.getByRole('button', { name: 'Arrange', exact: true }).click();
      await moved.press('ArrowRight');
      const position = await moved.evaluate((node) => node.style.left);
      expect(position).not.toBe('512px');
      release.resolve();
      await expect(untouched).toHaveCSS('left', '512px');
      await expect(moved).toHaveCSS('left', position);
    } finally {
      release.resolve();
    }
  });
});

test('a delayed full layout keeps every saved pin when a new move does not fit', async ({
  page,
}) => {
  // The newest saved definition consumes the final slot while a local move is pending.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const address = async (value: string) =>
      (
        await rpc({
          oneofKind: 'address',
          address: m.Address.create({ address: value }),
        })
      ).mutation.targets[0];
    await address('192.0.2.10');
    const pins = [];
    for (let i = 100; i < 164; i++) {
      pins.push({ target: await address(`192.0.2.${i}`), x: 512, y: 64 });
    }
    const write = (view: Partial<SavedView>) =>
      rpc({
        oneofKind: 'saveView',
        saveView: m.SaveView.create({ view: m.SavedView.create(view) }),
      });
    const view = (
      await write({
        name: 'Full layout',
        query: m.Query.create({
          view: m.View.NETWORK,
          limit: 25,
          network: { layout: { pins: pins.slice(0, 63) } },
        }),
      })
    ).views.items[0];
    await page.goto(`${url}/#/?view=1`);
    await page.getByRole('button', { name: '◦ Full layout', exact: true }).click();
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const moved = graph.getByRole('button', { name: '192.0.2.10, address reference', exact: true });
    const savedCard = graph.getByRole('button', {
      name: '192.0.2.100, address reference',
      exact: true,
    });
    await expect(savedCard).toHaveCSS('left', '512px');
    await page.getByRole('button', { name: 'Table', exact: true }).click();
    await expect(page.getByRole('table')).toBeVisible();
    pins[0].x = 528;
    view.query.network.layout.pins = pins;
    await write(view);
    const ready = Promise.withResolvers<void>();
    const release = Promise.withResolvers<void>();
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const data = route.request().postDataBuffer();
      if (!data || m.Request.fromBinary(data.subarray(5)).command.oneofKind !== 'views')
        return route.continue();
      const response = await route.fetch();
      ready.resolve();
      await release.promise;
      await route.fulfill({ response });
    });
    try {
      await page.goBack();
      await ready.promise;
      await graph.getByRole('button', { name: 'Arrange', exact: true }).click();
      const original = await moved.evaluate((node) => node.style.left);
      await moved.press('ArrowRight');
      await expect(moved).not.toHaveCSS('left', original);
      await graph.getByRole('button', { name: 'Done arranging', exact: true }).click();
      const save = page.getByRole('button', { name: 'Save view', exact: true });
      await save.click();
      const dialog = page.getByRole('dialog', { name: 'Save workspace view' });
      const submit = dialog.getByRole('button', { name: 'Save personal view' });
      await expect(submit).toBeDisabled();
      release.resolve();
      await expect(submit).toBeEnabled();
      await dialog.getByRole('button', { name: 'Close dialog' }).click();
      await expect(savedCard).toHaveCSS('left', '528px');
      await expect(moved).toHaveCSS('left', original);
      await expect(page.getByRole('status')).toContainText('saved positions were kept');
      await save.click();
      await submit.click();
      await expect(dialog).toBeHidden();
      const result = await rpc({ oneofKind: 'views', views: {} });
      expect(
        result.views.items.find((item) => item.id === view.id)?.query.network.layout.pins,
      ).toEqual(pins);
    } finally {
      release.resolve();
    }
  });
});

test('a prepare failure leaves the loaded map visible', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    await rpc({ oneofKind: 'address', address: m.Address.create({ address: '192.0.2.19' }) });
    await page.route('**/omloom.workspace.v1.Workspace/Call', (route) => {
      const { command } = sentRequest(route);
      return command.oneofKind === 'prepare' ? route.abort() : route.continue();
    });
    await page.goto(`${url}/#/?view=1`);
    await expect(page.getByRole('button', { name: 'Reload selection' })).toBeVisible();
    await expect(page.getByRole('region', { name: 'Current network topology' })).toBeVisible();
  });
});

test('a late site-picker failure leaves the topology usable', async ({ page }) => {
  // A separate option lookup can fail after the inventory has already rendered.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        kind: m.AssetKind.SITE,
        changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Edge site' } }],
      }),
    });
    await rpc({ oneofKind: 'address', address: m.Address.create({ address: '192.0.2.18' }) });
    const delayed = Promise.withResolvers<void>();
    let failSite = true;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const command = sentRequest(route).command;
      if (
        failSite &&
        command.oneofKind === 'query' &&
        command.query.kinds[0] === m.AssetKind.SITE
      ) {
        failSite = false;
        await delayed.promise;
        return route.abort();
      }
      return route.continue();
    });
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const node = graph.getByRole('button', { name: '192.0.2.18, address reference', exact: true });
    try {
      await page.goto(`${url}/#/?view=1`);
      await expect(node).toBeVisible();
    } finally {
      delayed.resolve();
    }
    await expect(node).toBeVisible();
    await page.getByRole('button', { name: 'Retry sites' }).click();
    const sites = await openOptions(page.getByRole('combobox', { name: 'Site', exact: true }));
    await expect(sites.getByRole('option', { name: 'Edge site', exact: true })).toHaveCount(1);
    await expect(node).toBeVisible();
  });
});

test('fit contains a widely arranged topology on a phone', async ({ page }) => {
  // A pinned card keeps the same canvas coordinates when another card leaves the page.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const target = (
      await rpc({ oneofKind: 'address', address: m.Address.create({ address: '192.0.2.22' }) })
    ).mutation.targets[0];
    await rpc({ oneofKind: 'address', address: m.Address.create({ address: '192.0.2.1' }) });
    await rpc({
      oneofKind: 'saveView',
      saveView: m.SaveView.create({
        view: {
          name: 'Wide map',
          query: m.Query.create({
            view: m.View.NETWORK,
            sort: 'name',
            limit: 25,
            network: { layout: { pins: [{ target, x: 3800, y: 64 }] } },
          }),
        },
      }),
    });
    await page.setViewportSize({ width: 390, height: 850 });
    await page.goto(`${url}/#/?view=1`);
    await page.getByRole('button', { name: '◦ Wide map', exact: true }).click();
    await expect(page).toHaveURL(/saved=/);
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const node = graph.getByRole('button', { name: '192.0.2.22, address reference', exact: true });
    const scroll = graph.locator('.network-topology-scroll');
    await expect(node).toHaveCSS('left', '3800px');
    const search = page.getByRole('textbox', { name: 'Search inventory' });
    await search.fill('192.0.2.22');
    await search.press('Enter');
    await expect(
      graph.getByRole('button', { name: '192.0.2.1, address reference', exact: true }),
    ).toHaveCount(0);
    await expect(node).toHaveCSS('left', '3800px');
    await graph.getByRole('button', { name: 'Fit', exact: true }).click();
    expect(await scroll.evaluate((el) => el.scrollWidth)).toBe(
      await scroll.evaluate((el) => el.clientWidth),
    );
  });
});

test('site and project intersect and obsolete scope requests cannot restore nodes', async ({
  page,
}) => {
  // The selected saved roots are independent of location, even on an empty intersection.
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const north = await create(m.AssetKind.SITE, 'North site');
    const south = await create(m.AssetKind.SITE, 'South site');
    const northHost = await create(m.AssetKind.DEVICE, 'North host', north);
    const southHost = await create(m.AssetKind.DEVICE, 'South host', south);
    const northPort = await create(m.AssetKind.INTERFACE, 'North uplink', northHost);
    await create(m.AssetKind.INTERFACE, 'South uplink', southHost);
    const boundary = await create(m.AssetKind.L2_DOMAIN, 'External segment');
    await rpc({
      oneofKind: 'relation',
      relation: m.Relationship.create({
        relation: { from: northPort, to: boundary, kind: m.RelationKind.ON },
      }),
    });
    const project = (
      await rpc({
        oneofKind: 'saveView',
        saveView: m.SaveView.create({
          view: {
            name: 'North project',
            query: m.Query.create({ view: m.View.NETWORK, roots: [northHost], limit: 25 }),
          },
        }),
      })
    ).views.items[0];
    await page.setViewportSize({ width: 390, height: 850 });
    await page.goto(`${url}/#/?view=1`);
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const site = page.getByRole('combobox', { name: 'Site', exact: true });
    const projectPicker = page.getByRole('combobox', { name: 'Project / selection', exact: true });
    const northNode = graph.getByRole('button', { name: 'North uplink, interface', exact: true });
    const southNode = graph.getByRole('button', { name: 'South uplink, interface', exact: true });
    await choose(projectPicker, 'North project');
    await expect(page).toHaveURL(new RegExp(`project=${project.id}`));
    await expect(northNode).toBeVisible();
    await northNode.click();
    await page.getByRole('button', { name: 'Explore recorded connections' }).click();
    await graph.getByRole('button', { name: 'Open External segment in its context' }).click();
    const externalDetail = page.getByRole('region', { name: 'Resource details' });
    await expect(
      externalDetail.getByRole('heading', { name: 'External segment', exact: true }),
    ).toBeVisible();
    await externalDetail.getByRole('button', { name: 'Close resource details' }).click();
    await expect(
      graph.getByRole('button', { name: 'Open External segment in its context' }),
    ).toBeVisible();
    await expect(projectPicker).toHaveValue('North project');
    await expect(page).toHaveURL(new RegExp(`project=${project.id}`));
    await graph.getByRole('button', { name: 'Return to network' }).click();
    await expect(northNode).toBeVisible();

    const sendSouth = Promise.withResolvers<void>();
    const isSouth = (request: Request) => {
      if (!request.url().endsWith('/omloom.workspace.v1.Workspace/Call')) return false;
      const { command } = sentRequest(request);
      return (
        command.oneofKind === 'query' && command.query.network?.sites[0]?.assetId === south.assetId
      );
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      if (!isSouth(route.request())) return route.continue();
      const pending = route.fetch();
      await sendSouth.promise;
      try {
        await route.fulfill({ response: await pending });
      } catch (error) {
        if (!String(error).includes('Request is already handled')) throw error;
      }
    });
    const waitForSouth = page.waitForRequest(isSouth);
    try {
      await choose(site, 'South site');
      await waitForSouth;
      await choose(site, 'All permitted locations');
      await expect(northNode).toBeVisible();
    } finally {
      sendSouth.resolve();
    }
    await page.unrouteAll({ behavior: 'wait' });
    await expect(northNode).toBeVisible();
    await expect(southNode).toHaveCount(0);
    await choose(site, 'South site');
    await expect(
      page.getByRole('heading', { name: 'No resources match this selection' }),
    ).toBeVisible();
    await expect(southNode).toHaveCount(0);
    const recovery = page.getByRole('region', { name: 'Recover empty network selection' });
    await expect(recovery).toBeVisible();
    await recovery.getByRole('button', { name: 'Check filters' }).click();
    await expect(recovery.getByText('Matching resources available', { exact: false })).toHaveCount(
      2,
    );
    // A same-route refresh must retire hints from an older inventory revision.
    await create(m.AssetKind.DEVICE, 'Another host');
    await page.getByRole('button', { name: 'More', exact: true }).click();
    await page.getByRole('button', { name: 'Refresh inventory' }).click();
    await expect(recovery).toBeVisible();
    await expect(recovery.getByText('Matching resources available')).toHaveCount(0);
    await recovery.getByRole('button', { name: /Remove site/ }).click();
    await expect(northNode).toBeVisible();
    await page.getByRole('button', { name: 'Undo', exact: true }).click();
    await expect(recovery).toBeVisible();
    await page.getByRole('button', { name: 'Table', exact: true }).click();
    await expect(recovery).toBeVisible();
    await recovery.getByRole('button', { name: /Remove project/ }).click();
    await expect(
      page.getByRole('listitem').getByRole('button', { name: 'South uplink', exact: true }),
    ).toBeVisible();
    await page.getByRole('button', { name: 'Topology', exact: true }).click();
    await expect(southNode).toBeVisible();
    await expect(northNode).toHaveCount(0);
  });
});

// A retained root must not suppress guidance in a different inventory view.
test('leaving a neighborhood restores empty results', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const [root] = (
      await rpc({ oneofKind: 'address', address: m.Address.create({ address: '192.0.2.9' }) })
    ).mutation.targets;
    await page.goto(
      `${url}/#/?view=1&search=absent&networkRoot=${root.assetId}&networkRootInc=${root.incarnation}`,
    );
    await expect(page.locator('.network-topology-node')).toHaveCount(1);
    const empty = page.getByRole('heading', { name: 'No resources match this selection' });
    await expect(empty).toHaveCount(0);
    await page.getByRole('navigation', { name: 'Views' }).getByText('Software & services').click();
    await expect(empty).toBeVisible();
  });
});

// The first graph response may already be obsolete when the inventory finishes.
test('a late neighborhood cannot replace a newer inventory revision', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const address = (value: string) =>
      rpc({ oneofKind: 'address', address: m.Address.create({ address: value }) });
    const [root] = (await address('192.0.2.9')).mutation.targets;
    const updated = Promise.withResolvers<void>();
    const held = Promise.withResolvers<void>();
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (command.oneofKind === 'query' && command.query.view === m.View.NETWORK)
        await updated.promise;
      if (command.oneofKind !== 'networkNeighborhood') return route.continue();
      const response = await route.fetch();
      await address('192.0.2.10');
      updated.resolve();
      await held.promise;
      await route.fulfill({ response });
    });
    try {
      await page.goto(
        `${url}/#/?view=1&networkRoot=${root.assetId}&networkRootInc=${root.incarnation}`,
      );
      await expect(page.locator('.table-meta')).toContainText('2 resources');
    } finally {
      updated.resolve();
      held.resolve();
      await page.unrouteAll({ behavior: 'wait' });
    }
    await expect(page.getByText('Inventory changed. Refresh the neighborhood.')).toBeVisible();
    await expect(page.locator('.network-topology-node')).toHaveCount(0);
    await page.getByRole('button', { name: 'Refresh neighborhood' }).click();
    await expect(page.locator('.network-topology-node')).toHaveCount(1);
  });
});

// An expired inventory continuation must not prevent an independent exact read.
test('a neighborhood survives a refused inventory page', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const [root] = (
      await rpc({
        oneofKind: 'address',
        address: m.Address.create({ address: '192.0.2.9/24', createPrefix: true }),
      })
    ).mutation.targets;
    await page.goto(
      `${url}/#/?view=1&cursor=expired&networkRoot=${root.assetId}&networkRootInc=${root.incarnation}`,
    );
    await expect(page.getByRole('alert').first()).toBeVisible();
    await expect(page.locator('.network-topology-node')).toHaveCount(2);
    const prefix = page.getByRole('button', { name: '192.0.2.0/24, prefix', exact: true });
    await expect(prefix).toBeVisible();
    await page.getByRole('button', { name: 'Refresh neighborhood' }).click();
    await expect(page.locator('.network-topology-node')).toHaveCount(2);
    await expect(prefix).toBeVisible();
  });
});

for (const failure of ['denied', 'unavailable'])
  test(`a ${failure} retained card is removed with a visible explanation`, async ({ page }) => {
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const host = await create(m.AssetKind.DEVICE, 'Retained host');
      const port = await create(m.AssetKind.PORT, 'Retained port', host);
      const iface = await create(m.AssetKind.INTERFACE, 'Retained interface', port);
      await page.setViewportSize({ width: 1440, height: 900 });
      await page.goto(
        `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
      );
      const graph = page.getByRole('region', { name: 'Current network topology' });
      const root = graph.getByRole('button', { name: 'Retained host, device', exact: true });
      const peer = graph.getByRole('button', {
        name: 'Retained interface, interface',
        exact: true,
      });
      const subject = graph.getByRole('combobox', { name: 'Expansion subject' });
      await choose(subject, 'Retained port');
      await graph.getByRole('button', { name: 'Expand', exact: true }).click();
      await peer.click();
      await page.getByRole('button', { name: 'Close resource details' }).click();
      await choose(subject, 'Retained port');
      await graph.getByRole('button', { name: 'Collapse', exact: true }).click();
      await expect(peer).toBeVisible();
      const other = await create(m.AssetKind.DEVICE, 'Unrelated scope');
      // Exercise the server's scoped-read rejection for the retained card only.
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const request = sentRequest(route);
        if (
          request.command.oneofKind !== 'networkNeighborhood' ||
          request.command.networkNeighborhood.root?.assetId !== iface.assetId
        )
          return route.continue();
        if (failure === 'unavailable')
          return route.fulfill({ status: 503, body: 'Temporary service failure' });
        request.working!.focus = other;
        const bytes = m.Request.toBinary(request);
        const frame = Buffer.alloc(bytes.length + 5);
        frame.writeUInt32BE(bytes.length, 1);
        frame.set(bytes, 5);
        await route.continue({ postData: frame });
      });
      await page.getByRole('banner').getByRole('button', { name: 'Refresh', exact: true }).click();
      await expect(peer).toHaveCount(0);
      await expect(root).toBeVisible();
      await expect(
        graph.getByRole('status').filter({
          hasText:
            failure === 'denied'
              ? 'This request is unavailable or outside your current permissions.'
              : /503|unavailable|Temporary service failure/i,
        }),
      ).toBeVisible();
      if (failure === 'unavailable') {
        // Selecting another card must not cancel the retry of the missing one.
        await root.click();
        await page.getByRole('button', { name: 'Close resource details' }).click();
        await expect(root).toBeVisible();
        await page.unrouteAll({ behavior: 'wait' });
        await graph.getByRole('button', { name: 'Refresh neighborhood' }).click();
        await expect(peer).toBeVisible();
      }
    });
  });

for (const retry of [
  'normal',
  'unavailable',
  'new revision',
  'idle revision',
  'root only',
  'cancel replay',
  'superseded',
  'edited',
  'slow branch',
  'second conflict',
  'partial branch',
  'partial selection',
])
  test(`a conflict replay preserves queries and positions (${retry})`, async ({ page }) => {
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const host = await create(m.AssetKind.DEVICE, 'Replay host');
      const port = await create(m.AssetKind.PORT, 'Replay port', host);
      await create(m.AssetKind.INTERFACE, 'Replay interface', port);
      const second = await create(m.AssetKind.PORT, 'Second replay port', host);
      await create(m.AssetKind.INTERFACE, 'Second replay interface', second);
      // A live update would finish the interrupted recovery on its own. These cases
      // cover a person who recovers it while no update arrives.
      await page
        .context()
        .route('**/omloom.workspace.v1.Workspace/Watch', (route) => route.abort());
      await page.goto(
        `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
      );
      const graph = page.getByRole('region', { name: 'Current network topology' });
      const peer = graph.getByRole('button', { name: 'Replay interface, interface', exact: true });
      const secondPeer = graph.getByRole('button', {
        name: 'Second replay interface, interface',
        exact: true,
      });
      await choose(
        graph.getByRole('combobox', { name: 'Expansion subject' }),
        'Second replay port',
      );
      await graph.getByRole('button', { name: 'Expand', exact: true }).click();
      await expect(secondPeer).toBeVisible();
      await choose(graph.getByRole('combobox', { name: 'Expansion subject' }), 'Replay port');
      await graph.getByRole('button', { name: 'Expand', exact: true }).click();
      await expect(peer).toBeVisible();
      const positions = await Promise.all(
        [peer, secondPeer].map((card) =>
          card.evaluate((node) => [node.style.left, node.style.top]),
        ),
      );
      await create(m.AssetKind.DEVICE, 'First inventory change');
      let updated = false;
      const held = Promise.withResolvers<void>();
      const rootStarted = Promise.withResolvers<void>();
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const { command } = sentRequest(route);
        if (
          !updated &&
          command.oneofKind === 'networkNeighborhood' &&
          command.networkNeighborhood.root?.assetId === port.assetId
        ) {
          updated = true;
          if (retry === 'slow branch') {
            rootStarted.resolve();
            await held.promise;
          } else await create(m.AssetKind.PORT, 'Concurrent inventory change', host);
        } else if (
          updated &&
          retry === 'second conflict' &&
          command.oneofKind === 'networkNeighborhood' &&
          command.networkNeighborhood.root?.assetId === host.assetId
        ) {
          // Force a real revision refusal on the recovery read.
          const request = sentRequest(route);
          request.working!.expected = 1n;
          const bytes = m.Request.toBinary(request);
          const frame = Buffer.alloc(bytes.length + 5);
          frame.writeUInt32BE(bytes.length, 1);
          frame.set(bytes, 5);
          return route.continue({ postData: frame });
        } else if (
          updated &&
          retry === 'superseded' &&
          command.oneofKind === 'networkNeighborhood' &&
          command.networkNeighborhood.root?.assetId === host.assetId
        ) {
          rootStarted.resolve();
          await held.promise;
        }
        await route.continue();
      });
      await page.getByRole('banner').getByRole('button', { name: 'Refresh', exact: true }).click();
      if (retry === 'slow branch') {
        try {
          await rootStarted.promise;
          await expect(
            graph.getByRole('button', { name: 'Replay host, device', exact: true }),
          ).toBeVisible();
          await expect(peer).toHaveCount(0);
        } finally {
          held.resolve();
          await page.unrouteAll({ behavior: 'wait' });
        }
        await expect(peer).toBeVisible();
        await expect(secondPeer).toBeVisible();
        return;
      }
      if (retry === 'second conflict') {
        await expect(
          graph.getByRole('status').filter({ hasText: /changed|revision|expired/i }),
        ).toBeVisible();
        await expect(graph.locator('.network-topology-node')).toHaveCount(0);
        await page.unrouteAll({ behavior: 'wait' });
        await graph.getByRole('button', { name: 'Refresh neighborhood' }).click();
        await expect(peer).toBeVisible();
        await expect(secondPeer).toBeVisible();
        expect(
          await Promise.all(
            [peer, secondPeer].map((card) =>
              card.evaluate((node) => [node.style.left, node.style.top]),
            ),
          ),
        ).toEqual(positions);
        return;
      }
      if (retry === 'superseded') {
        // Supersede the interrupted root read while its replacement is still pending.
        try {
          await rootStarted.promise;
          await expect(graph.getByText('Loading recorded connections…')).toBeVisible();
          await graph.getByRole('button', { name: 'Refresh neighborhood' }).click();
          await expect(graph.getByText('Loading recorded connections…')).toBeVisible();
          await expect(graph.getByText(/restore the previous expansions/)).toHaveCount(0);
        } finally {
          held.resolve();
          await page.unrouteAll({ behavior: 'wait' });
        }
        await expect(peer).toBeVisible();
        await expect(graph.getByText(/restore the previous expansions/)).toHaveCount(0);
        return;
      }
      // The conflict must discard both staged branches and fetch the new root
      // without waiting for another inventory refresh or a manual retry.
      await expect(
        graph.getByRole('button', { name: 'Concurrent inventory change, port', exact: true }),
      ).toBeVisible();
      await expect(graph.locator('.network-topology-node')).toHaveCount(4);
      await expect(peer).toHaveCount(0);
      await expect(secondPeer).toHaveCount(0);
      await expect(
        graph.getByRole('status').filter({ hasText: /changed|revision|expired/i }),
      ).toBeVisible();
      await page.unrouteAll({ behavior: 'wait' });
      if (retry === 'edited') {
        // A new expansion supersedes the earlier interrupted choices.
        await choose(graph.getByRole('combobox', { name: 'Expansion subject' }), 'Replay port');
        await graph.getByRole('button', { name: 'Expand', exact: true }).click();
        await expect(peer).toBeVisible();
        await create(m.AssetKind.PORT, 'Later port', host);
        await page
          .getByRole('banner')
          .getByRole('button', { name: 'Refresh', exact: true })
          .click();
        await expect(
          graph.getByRole('button', { name: 'Later port, port', exact: true }),
        ).toBeVisible();
        await expect(peer).toBeVisible();
        await expect(secondPeer).toHaveCount(0);
        return;
      }
      if (retry === 'cancel replay') {
        // Hold an optional response until the root-only scene is usable.
        const held = Promise.withResolvers<void>();
        const received = Promise.withResolvers<void>();
        await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
          const { command } = sentRequest(route);
          if (
            command.oneofKind !== 'networkNeighborhood' ||
            command.networkNeighborhood.root?.assetId !== port.assetId
          )
            return route.continue();
          const response = await route.fetch();
          received.resolve();
          await held.promise;
          await route.fulfill({ response });
        });
        try {
          await graph.getByRole('button', { name: 'Refresh neighborhood' }).click();
          await received.promise;
          await graph.getByRole('button', { name: 'Start from root', exact: true }).click();
          await expect(
            graph.getByRole('button', { name: 'Replay host, device', exact: true }),
          ).toBeVisible();
        } finally {
          held.resolve();
          await page.unrouteAll({ behavior: 'wait' });
        }
        await expect(graph.locator('.network-topology-node')).toHaveCount(4);
        await expect(peer).toHaveCount(0);
        return;
      }
      if (retry === 'root only') {
        await graph.getByRole('button', { name: 'Start from root', exact: true }).click();
        await expect(
          graph.getByRole('button', { name: 'Replay host, device', exact: true }),
        ).toBeVisible();
        await expect(graph.locator('.network-topology-node')).toHaveCount(4);
        await expect(peer).toHaveCount(0);
        return;
      }
      if (retry === 'idle revision') {
        await create(m.AssetKind.DEVICE, 'Change after interrupted replay');
        await page
          .getByRole('banner')
          .getByRole('button', { name: 'Refresh', exact: true })
          .click();
      }
      if (retry === 'unavailable') {
        await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
          const { command } = sentRequest(route);
          if (command.oneofKind === 'networkNeighborhood')
            return route.fulfill({ status: 503, body: 'Temporary service failure' });
          await route.continue();
        });
        await graph.getByRole('button', { name: 'Refresh neighborhood' }).click();
        await expect(graph.getByRole('status').filter({ hasText: /unavailable/i })).toBeVisible();
        await expect(graph.locator('.network-topology-node')).toHaveCount(0);
        await page.unrouteAll({ behavior: 'wait' });
      }
      const refresh = graph.getByRole('button', { name: 'Refresh neighborhood' });
      if (retry === 'partial branch' || retry === 'partial selection') {
        // One branch stays unavailable while the other one recovers. The next
        // refresh must retry the missing branch without dropping the recovered one.
        let unavailable = port;
        await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
          const { command } = sentRequest(route);
          const query =
            command.oneofKind === 'networkNeighborhood' ? command.networkNeighborhood : undefined;
          if (query?.root?.assetId === unavailable.assetId)
            return route.fulfill({ status: 503, body: 'Temporary service failure' });
          await route.continue();
        });
        await refresh.click();
        await expect(secondPeer).toBeVisible();
        await expect(peer).toHaveCount(0);
        await expect(graph.getByRole('status').filter({ hasText: /unavailable/i })).toBeVisible();
        if (retry === 'partial selection') {
          // Returning from the inspector resumes the replay. A card selected after
          // the interruption stays visible even if its own branch now fails.
          await secondPeer.click();
          await expect(page.getByRole('region', { name: 'Resource details' })).toBeVisible();
          unavailable = second;
          await page.getByRole('button', { name: 'Close resource details' }).click();
          await expect(peer).toBeVisible();
          await expect(secondPeer).toBeVisible();
          await page.unrouteAll({ behavior: 'wait' });
          return;
        }
        await page.unrouteAll({ behavior: 'wait' });
      }
      if (retry === 'new revision') {
        const held = Promise.withResolvers<void>();
        const received = Promise.withResolvers<void>();
        let first = true;
        await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
          const { command } = sentRequest(route);
          if (!first || command.oneofKind !== 'networkNeighborhood') return route.continue();
          first = false;
          const response = await route.fetch();
          received.resolve();
          await held.promise;
          await route.fulfill({ response });
        });
        try {
          await refresh.click();
          await received.promise;
          await create(m.AssetKind.DEVICE, 'Change during replay');
          const inventory = page
            .getByRole('banner')
            .getByRole('button', { name: 'Refresh', exact: true });
          await inventory.click();
          await expect(inventory).toBeEnabled();
        } finally {
          held.resolve();
          await page.unrouteAll({ behavior: 'wait' });
        }
      } else if (retry !== 'idle revision') await refresh.click();
      await expect(peer).toBeVisible();
      await expect(secondPeer).toBeVisible();
      expect(
        await Promise.all(
          [peer, secondPeer].map((card) =>
            card.evaluate((node) => [node.style.left, node.style.top]),
          ),
        ),
      ).toEqual(positions);
    });
  });

// The first page of a replay omits links from later expansions. Only the completed
// scene can establish that the highlighted link was removed.
test('a refresh keeps a highlighted link until the completed scene omits it', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'Linked host');
    const port = await create(m.AssetKind.PORT, 'Linked port', host);
    await create(m.AssetKind.INTERFACE, 'Linked interface', port);
    await page.goto(
      `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
    );
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const peer = graph.getByRole('button', { name: 'Linked interface, interface', exact: true });
    const highlighted = graph.locator('svg path.highlighted');
    const removed = graph.getByText('This link is no longer shown in this view.');
    const inventory = page
      .getByRole('banner')
      .getByRole('button', { name: 'Refresh', exact: true });
    await choose(graph.getByRole('combobox', { name: 'Expansion subject' }), 'Linked port');
    await graph.getByRole('button', { name: 'Expand', exact: true }).click();
    await expect(peer).toBeVisible();
    await graph.getByText('Recorded neighborhood links', { exact: true }).click();
    await graph.getByRole('button', { name: /Show on map.*Linked interface/ }).click();
    await expect(highlighted).toHaveCount(1);
    await create(m.AssetKind.PORT, 'Later port', host);
    await inventory.click();
    await expect(
      graph.getByRole('button', { name: 'Later port, port', exact: true }),
    ).toBeVisible();
    await expect(peer).toBeVisible();
    await expect(highlighted).toHaveCount(1);
    await expect(removed).toHaveCount(0);
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (
        command.oneofKind === 'networkNeighborhood' &&
        command.networkNeighborhood.root?.assetId === port.assetId
      )
        return route.fulfill({ status: 503, body: 'Temporary service failure' });
      await route.continue();
    });
    await create(m.AssetKind.PORT, 'Last port', host);
    await inventory.click();
    await expect(removed).toBeVisible();
    await expect(highlighted).toHaveCount(0);
    await page.unrouteAll({ behavior: 'wait' });
    // A later response restores the link, but not the cleared highlight.
    await graph.getByRole('button', { name: 'Refresh neighborhood' }).click();
    await expect(peer).toBeVisible();
    await expect(highlighted).toHaveCount(0);
  });
});

// A failed expansion must not take its own pinned card with it.
test('a pinned expansion root survives a failed refresh of its connections', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'Pinned host');
    const port = await create(m.AssetKind.PORT, 'Pinned port', host);
    const iface = await create(m.AssetKind.INTERFACE, 'Pinned interface', port);
    await page.goto(
      `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
    );
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const subject = graph.getByRole('combobox', { name: 'Expansion subject' });
    const expand = graph.getByRole('button', { name: 'Expand', exact: true });
    const collapse = graph.getByRole('button', { name: 'Collapse', exact: true });
    const pinned = graph.getByRole('button', { name: 'Pinned interface, interface', exact: true });
    await choose(subject, 'Pinned port');
    await expand.click();
    await expect(pinned).toBeVisible();
    await choose(subject, 'Pinned interface');
    await expand.click();
    await expect(collapse).toBeEnabled();
    await graph.getByRole('button', { name: 'Arrange', exact: true }).click();
    await pinned.press('ArrowRight');
    await graph.getByRole('button', { name: 'Done arranging' }).click();
    const position = await pinned.evaluate((node) => [node.style.left, node.style.top]);
    await choose(subject, 'Pinned port');
    await collapse.click();
    await expect(pinned).toBeVisible();
    await create(m.AssetKind.DEVICE, 'Inventory change');
    let failed = false;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (
        failed ||
        command.oneofKind !== 'networkNeighborhood' ||
        command.networkNeighborhood.root?.assetId !== iface.assetId
      )
        return route.continue();
      failed = true;
      await route.fulfill({ status: 503, body: 'Temporary service failure' });
    });
    await page.getByRole('banner').getByRole('button', { name: 'Refresh', exact: true }).click();
    await expect(graph.getByRole('status').filter({ hasText: /unavailable/i })).toBeVisible();
    await expect(pinned).toBeVisible();
    expect(await pinned.evaluate((node) => [node.style.left, node.style.top])).toEqual(position);
  });
});

// In a full scene a new first-page card gets a slot beyond the card limit, because
// the previous cards keep theirs. A later refresh must not move that card.
test('a full scene keeps the position of a card that moves to a later page', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, revision, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'Full host');
    const item = (target: AssetRef, kind: AssetKind, name: string) =>
      m.Item.create({ target, kind, revision: 1n, fields: [textField('name', name)] });
    const range = Array.from({ length: 127 }, (_, i) => `Peer ${i}`);
    let peers = range;
    let current = await revision();
    // Control page membership exactly. The real store decides its own link order.
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (command.oneofKind !== 'networkNeighborhood') return route.continue();
      const start = Number(command.networkNeighborhood.cursor ?? 0);
      const end = start + 25;
      const bytes = m.Reply.toBinary(
        m.Reply.create({
          result: {
            oneofKind: 'networkNeighborhood',
            networkNeighborhood: {
              root: item(host, m.AssetKind.DEVICE, 'Full host'),
              neighbors: peers.slice(start, end).map((name) => ({
                outsideScope: false,
                item: item({ ...host, assetId: name }, m.AssetKind.PORT, name),
              })),
              edges: [],
              ...(end < peers.length && { next: String(end) }),
              revision: current,
            },
          },
        }),
      );
      const data = Buffer.alloc(bytes.length + 5);
      data.writeUInt32BE(bytes.length, 1);
      data.set(bytes, 5);
      const status = Buffer.from('grpc-status:0\r\n');
      const trailer = Buffer.alloc(status.length + 5);
      trailer[0] = 0x80;
      trailer.writeUInt32BE(status.length, 1);
      trailer.set(status, 5);
      await route.fulfill({
        contentType: 'application/grpc-web+proto',
        body: Buffer.concat([data, trailer]),
      });
    });
    await page.goto(
      `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
    );
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const nodes = graph.locator('.network-topology-node');
    for (let count = 26; count < 128; count = Math.min(128, count + 25)) {
      await expect(nodes).toHaveCount(count);
      await graph.getByRole('button', { name: 'Load more connections', exact: true }).click();
    }
    await expect(nodes).toHaveCount(128);
    const moved = graph.getByRole('button', { name: 'Moved peer, port', exact: true });
    const refresh = async (next: string[]) => {
      peers = next;
      await create(m.AssetKind.DEVICE, 'Inventory change');
      current = await revision();
      await page.getByRole('banner').getByRole('button', { name: 'Refresh', exact: true }).click();
    };
    await refresh(['Moved peer', ...range.slice(0, 126)]);
    await expect(moved).toBeVisible();
    await expect(nodes).toHaveCount(128);
    const position = await moved.evaluate((node) => [node.style.left, node.style.top]);
    await refresh([...range.slice(0, 125), 'Moved peer', 'Last peer']);
    await expect(graph.getByRole('button', { name: 'Last peer, port', exact: true })).toBeVisible();
    await expect(nodes).toHaveCount(128);
    expect(await moved.evaluate((node) => [node.style.left, node.style.top])).toEqual(position);
  });
});

// Refresh rechecks the whole scene even without an inventory change or a pending
// retry. Only Start from root discards the operator's choices.
test('refreshing a settled neighborhood rechecks it without losing choices', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'Settled host');
    const port = await create(m.AssetKind.PORT, 'Open port', host);
    await create(m.AssetKind.INTERFACE, 'Open interface', port);
    const closed = await create(m.AssetKind.PORT, 'Closed port', host);
    await create(m.AssetKind.INTERFACE, 'Kept interface', closed);
    const other = await create(m.AssetKind.DEVICE, 'Unrelated scope');
    await page.goto(
      `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
    );
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const nodes = graph.locator('.network-topology-node');
    const subject = graph.getByRole('combobox', { name: 'Expansion subject' });
    const refresh = graph.getByRole('button', { name: 'Refresh neighborhood' });
    const peer = graph.getByRole('button', { name: 'Open interface, interface', exact: true });
    const kept = graph.getByRole('button', { name: 'Kept interface, interface', exact: true });
    for (const [label, card] of [
      ['Closed port', kept],
      ['Open port', peer],
    ] as const) {
      await choose(subject, label);
      await graph.getByRole('button', { name: 'Expand', exact: true }).click();
      await expect(card).toBeVisible();
    }
    await kept.click();
    await page.getByRole('button', { name: 'Close resource details' }).click();
    await expect(kept).toBeFocused();
    await choose(subject, 'Closed port');
    await graph.getByRole('button', { name: 'Collapse', exact: true }).click();
    await expect(nodes).toHaveCount(5);
    const place = () =>
      Promise.all(
        [peer, kept].map((card) => card.evaluate((node) => [node.style.left, node.style.top])),
      );
    const positions = await place();
    let reads = 0,
      refuse = false;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const request = sentRequest(route);
      if (
        request.command.oneofKind !== 'networkNeighborhood' ||
        request.command.networkNeighborhood.root?.assetId !== port.assetId
      )
        return route.continue();
      reads++;
      if (!refuse) return route.continue();
      request.working!.focus = other;
      const bytes = m.Request.toBinary(request);
      const frame = Buffer.alloc(bytes.length + 5);
      frame.writeUInt32BE(bytes.length, 1);
      frame.set(bytes, 5);
      await route.continue({ postData: frame });
    });
    await refresh.click();
    await expect.poll(() => reads).toBe(1);
    await expect(peer).toBeVisible();
    await expect(kept).toBeVisible();
    await expect(nodes).toHaveCount(5);
    expect(await place()).toEqual(positions);
    // The same action applies current permissions to the expanded branch.
    refuse = true;
    await refresh.click();
    await expect(peer).toHaveCount(0);
    await expect(kept).toBeVisible();
    await expect(nodes).toHaveCount(4);
    await graph.getByRole('button', { name: 'Start from root', exact: true }).click();
    await expect(kept).toHaveCount(0);
    await expect(nodes).toHaveCount(3);
  });
});

// Opening a card cancels the running refresh. Returning must finish the check, not
// present the earlier scene as current: access may have narrowed since.
test('a refresh interrupted by opening a card resumes on return', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'Interrupted host');
    const port = await create(m.AssetKind.PORT, 'Interrupted port', host);
    await create(m.AssetKind.INTERFACE, 'Interrupted interface', port);
    const other = await create(m.AssetKind.DEVICE, 'Unrelated scope');
    await page.goto(
      `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
    );
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const root = graph.getByRole('button', { name: 'Interrupted host, device', exact: true });
    const peer = graph.getByRole('button', {
      name: 'Interrupted interface, interface',
      exact: true,
    });
    await choose(graph.getByRole('combobox', { name: 'Expansion subject' }), 'Interrupted port');
    await graph.getByRole('button', { name: 'Expand', exact: true }).click();
    await expect(peer).toBeVisible();
    let reads = 0;
    const held = Promise.withResolvers<void>();
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const request = sentRequest(route);
      if (
        request.command.oneofKind !== 'networkNeighborhood' ||
        request.command.networkNeighborhood.root?.assetId !== port.assetId
      )
        return route.continue();
      if (++reads === 1) {
        await held.promise;
        return route.continue();
      }
      // Access to the branch ends without a new inventory revision.
      request.working!.focus = other;
      const bytes = m.Request.toBinary(request);
      const frame = Buffer.alloc(bytes.length + 5);
      frame.writeUInt32BE(bytes.length, 1);
      frame.set(bytes, 5);
      await route.continue({ postData: frame });
    });
    try {
      await graph.getByRole('button', { name: 'Refresh neighborhood' }).click();
      await expect.poll(() => reads).toBe(1);
      await expect(root).toBeVisible();
      await expect(peer).toHaveCount(0);
      await root.click();
      await page.getByRole('button', { name: 'Close resource details' }).click();
      await expect.poll(() => reads).toBe(2);
      await expect(graph.getByText('Loading recorded connections…')).toHaveCount(0);
      await expect(root).toBeVisible();
      await expect(peer).toHaveCount(0);
    } finally {
      held.resolve();
      await page.unrouteAll({ behavior: 'wait' });
    }
  });
});

// One refusal settles a card, whether its expansion or the card itself was read.
test('a refused expansion does not repeat the read for its own card', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'Refusing host');
    const port = await create(m.AssetKind.PORT, 'Refusing port', host);
    const iface = await create(m.AssetKind.INTERFACE, 'Refused interface', port);
    const other = await create(m.AssetKind.DEVICE, 'Unrelated scope');
    await page.goto(
      `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
    );
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const subject = graph.getByRole('combobox', { name: 'Expansion subject' });
    const expand = graph.getByRole('button', { name: 'Expand', exact: true });
    const collapse = graph.getByRole('button', { name: 'Collapse', exact: true });
    const card = graph.getByRole('button', { name: 'Refused interface, interface', exact: true });
    await choose(subject, 'Refusing port');
    await expand.click();
    await expect(card).toBeVisible();
    // The selected card is expanded, but no other page contains it.
    await card.click();
    await page.getByRole('button', { name: 'Close resource details' }).click();
    await expect(card).toBeFocused();
    await expand.click();
    await expect(collapse).toBeEnabled();
    await choose(subject, 'Refusing port');
    await collapse.click();
    await expect(card).toBeVisible();
    let reads = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const request = sentRequest(route);
      if (
        request.command.oneofKind !== 'networkNeighborhood' ||
        request.command.networkNeighborhood.root?.assetId !== iface.assetId
      )
        return route.continue();
      reads++;
      request.working!.focus = other;
      const bytes = m.Request.toBinary(request);
      const frame = Buffer.alloc(bytes.length + 5);
      frame.writeUInt32BE(bytes.length, 1);
      frame.set(bytes, 5);
      await route.continue({ postData: frame });
    });
    await graph.getByRole('button', { name: 'Refresh neighborhood' }).click();
    await expect(
      graph.getByText('This request is unavailable or outside your current permissions.'),
    ).toBeVisible();
    await expect(graph.getByText('Loading recorded connections…')).toHaveCount(0);
    await expect(card).toHaveCount(0);
    expect(reads).toBe(1);
  });
});

// A branch may fail for a moment and its own card may then be refused. The refusal
// is the later answer: nothing is owed for that resource, and with no other branch
// missing the recovery is over, so returning from a card reads nothing again.
for (const another of [false, true])
  test(`a refusal settles a branch that was unavailable before it (${another ? 'beside another branch' : 'only branch'})`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const host = await create(m.AssetKind.DEVICE, 'Settling host');
      const port = await create(m.AssetKind.PORT, 'Settling port', host);
      const iface = await create(m.AssetKind.INTERFACE, 'Settling interface', port);
      const failing = await create(m.AssetKind.PORT, 'Failing port', host);
      const other = await create(m.AssetKind.DEVICE, 'Unrelated scope');
      await page.goto(
        `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
      );
      const graph = page.getByRole('region', { name: 'Current network topology' });
      const subject = graph.getByRole('combobox', { name: 'Expansion subject' });
      const expand = graph.getByRole('button', { name: 'Expand', exact: true });
      const collapse = graph.getByRole('button', { name: 'Collapse', exact: true });
      const refresh = graph.getByRole('button', { name: 'Refresh neighborhood' });
      const loading = graph.getByText('Loading recorded connections…');
      const root = graph.getByRole('button', { name: 'Settling host, device', exact: true });
      const card = graph.getByRole('button', {
        name: 'Settling interface, interface',
        exact: true,
      });
      if (another) {
        await choose(subject, 'Failing port');
        await expand.click();
        await expect(collapse).toBeEnabled();
      }
      await choose(subject, 'Settling port');
      await expand.click();
      await expect(card).toBeVisible();
      await choose(subject, 'Settling interface');
      await expand.click();
      await expect(collapse).toBeEnabled();
      // The pinned card is expanded, but no other page contains it.
      await graph.getByRole('button', { name: 'Arrange', exact: true }).click();
      await card.press('ArrowRight');
      await graph.getByRole('button', { name: 'Done arranging' }).click();
      await choose(subject, 'Settling port');
      await collapse.click();
      await expect(card).toBeVisible();
      let rootReads = 0,
        cardReads = 0,
        failedReads = 0;
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const request = sentRequest(route);
        const id =
          request.command.oneofKind === 'networkNeighborhood'
            ? request.command.networkNeighborhood.root?.assetId
            : undefined;
        if (id === host.assetId) rootReads++;
        if (another && id === failing.assetId) {
          failedReads++;
          return route.fulfill({ status: 503, body: 'Temporary service failure' });
        }
        if (id !== iface.assetId) return route.continue();
        if (++cardReads === 1)
          return route.fulfill({ status: 503, body: 'Temporary service failure' });
        request.working!.focus = other;
        const bytes = m.Request.toBinary(request);
        const frame = Buffer.alloc(bytes.length + 5);
        frame.writeUInt32BE(bytes.length, 1);
        frame.set(bytes, 5);
        await route.continue({ postData: frame });
      });
      await refresh.click();
      await expect.poll(() => cardReads).toBe(2);
      await expect(loading).toHaveCount(0);
      await expect(card).toHaveCount(0);
      expect(rootReads).toBe(1);
      if (!another) {
        await root.click();
        await page.getByRole('button', { name: 'Close resource details' }).click();
        await expect(root).toBeFocused();
        await expect(loading).toHaveCount(0);
      }
      await refresh.click();
      await expect.poll(() => (another ? failedReads : rootReads)).toBeGreaterThanOrEqual(2);
      await expect(loading).toHaveCount(0);
      expect(rootReads).toBe(2);
      expect(cardReads).toBe(2);
      if (another) expect(failedReads).toBe(2);
    });
  });

// Growth of the recorded connections must not displace a card the operator pinned.
test('a pinned card keeps its place when the root fills the scene', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, revision, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'Crowded host');
    const kept = await create(m.AssetKind.PORT, 'Kept card');
    const item = (target: AssetRef, kind: AssetKind, name: string) =>
      m.Item.create({ target, kind, revision: 1n, fields: [textField('name', name)] });
    const peer = (name: string) =>
      item(name === 'Kept card' ? kept : { ...host, assetId: name }, m.AssetKind.PORT, name);
    const range = Array.from({ length: 127 }, (_, i) => `Peer ${i}`);
    let peers = ['Kept card', ...range.slice(0, 126)];
    let current = await revision();
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (command.oneofKind !== 'networkNeighborhood') return route.continue();
      const isRoot = command.networkNeighborhood.root?.assetId === host.assetId;
      const start = Number(command.networkNeighborhood.cursor ?? 0);
      // The first page leaves room for one card; the second one fills the scene.
      const end = start ? peers.length : 126;
      const bytes = m.Reply.toBinary(
        m.Reply.create({
          result: {
            oneofKind: 'networkNeighborhood',
            networkNeighborhood: {
              root: isRoot ? item(host, m.AssetKind.DEVICE, 'Crowded host') : peer('Kept card'),
              neighbors: isRoot
                ? peers.slice(start, end).map((name) => ({ outsideScope: false, item: peer(name) }))
                : [],
              edges: [],
              ...(isRoot && end < peers.length && { next: String(end) }),
              revision: current,
            },
          },
        }),
      );
      const data = Buffer.alloc(bytes.length + 5);
      data.writeUInt32BE(bytes.length, 1);
      data.set(bytes, 5);
      const status = Buffer.from('grpc-status:0\r\n');
      const trailer = Buffer.alloc(status.length + 5);
      trailer[0] = 0x80;
      trailer.writeUInt32BE(status.length, 1);
      trailer.set(status, 5);
      await route.fulfill({
        contentType: 'application/grpc-web+proto',
        body: Buffer.concat([data, trailer]),
      });
    });
    await page.goto(
      `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
    );
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const nodes = graph.locator('.network-topology-node');
    const pinned = graph.getByRole('button', { name: 'Kept card, port', exact: true });
    // Load both root pages, so that the refresh replays them.
    await expect(nodes).toHaveCount(127);
    await graph.getByRole('button', { name: 'Load more connections', exact: true }).click();
    await expect(nodes).toHaveCount(128);
    await graph.getByRole('button', { name: 'Arrange', exact: true }).click();
    await pinned.press('ArrowRight');
    await graph.getByRole('button', { name: 'Done arranging' }).click();
    peers = range;
    await create(m.AssetKind.DEVICE, 'Inventory change');
    current = await revision();
    await page.getByRole('banner').getByRole('button', { name: 'Refresh', exact: true }).click();
    await expect(
      graph.getByRole('status').filter({ hasText: /Neighborhood limit reached/ }),
    ).toBeVisible();
    await expect(pinned).toBeVisible();
    await expect(nodes).toHaveCount(128);
  });
});

// Loading another page continues the current choice and must not cancel the
// recovery of an unrelated branch.
test('loading more connections keeps an unavailable branch for the next refresh', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'Continued host');
    for (let i = 0; i < 27; i++) await create(m.AssetKind.PORT, `Continued port ${i}`, host);
    // The store decides which ports are on the first page.
    const first = (
      await rpc(
        {
          oneofKind: 'networkNeighborhood',
          networkNeighborhood: m.NetworkNeighborhoodQuery.create({ root: host }),
        },
        host,
      )
    ).networkNeighborhood;
    const { target: port, fields } = first.neighbors[0].item;
    const portName = textOf(fields, 'name')!;
    await create(m.AssetKind.INTERFACE, 'Continued interface', port);
    await page.goto(
      `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
    );
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const nodes = graph.locator('.network-topology-node');
    const subject = graph.getByRole('combobox', { name: 'Expansion subject' });
    const peer = graph.getByRole('button', { name: 'Continued interface, interface', exact: true });
    await choose(subject, portName);
    await graph.getByRole('button', { name: 'Expand', exact: true }).click();
    await expect(peer).toBeVisible();
    await create(m.AssetKind.DEVICE, 'Inventory change');
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (
        command.oneofKind === 'networkNeighborhood' &&
        command.networkNeighborhood.root?.assetId === port.assetId
      )
        return route.fulfill({ status: 503, body: 'Temporary service failure' });
      await route.continue();
    });
    await page.getByRole('banner').getByRole('button', { name: 'Refresh', exact: true }).click();
    await expect(graph.getByRole('status').filter({ hasText: /unavailable/i })).toBeVisible();
    await expect(nodes).toHaveCount(26);
    await choose(subject, 'Continued host');
    await graph.getByRole('button', { name: 'Load more connections', exact: true }).click();
    await expect(nodes).toHaveCount(28);
    await page.unrouteAll({ behavior: 'wait' });
    await graph.getByRole('button', { name: 'Refresh neighborhood' }).click();
    // The missing branch returns together with the page loaded in between.
    await expect(peer).toBeVisible();
    await expect(nodes).toHaveCount(29);
    await expect(graph.getByRole('status').filter({ hasText: /unavailable|restore/i })).toHaveCount(
      0,
    );
  });
});

// A busy host refuses reads it could serve a moment later. That must not discard
// the root it already returned, nor the choices the next refresh restores.
for (const busy of ['branch', 'root'])
  test(`a busy host keeps the neighborhood choices for the next refresh (${busy})`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const host = await create(m.AssetKind.DEVICE, 'Busy host');
      const port = await create(m.AssetKind.PORT, 'Busy port', host);
      await create(m.AssetKind.INTERFACE, 'Busy interface', port);
      await page.goto(
        `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
      );
      const graph = page.getByRole('region', { name: 'Current network topology' });
      const root = graph.getByRole('button', { name: 'Busy host, device', exact: true });
      const peer = graph.getByRole('button', { name: 'Busy interface, interface', exact: true });
      const refresh = graph.getByRole('button', { name: 'Refresh neighborhood' });
      const message = 'The local host is busy. Retry this request.';
      await choose(graph.getByRole('combobox', { name: 'Expansion subject' }), 'Busy port');
      await graph.getByRole('button', { name: 'Expand', exact: true }).click();
      await expect(peer).toBeVisible();
      const target = busy === 'root' ? host : port;
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const { command } = sentRequest(route);
        if (
          command.oneofKind !== 'networkNeighborhood' ||
          command.networkNeighborhood.root?.assetId !== target.assetId
        )
          return route.continue();
        await route.fulfill({
          status: 200,
          headers: {
            'content-type': 'application/grpc-web+proto',
            'grpc-status': '8',
            'grpc-message': encodeURIComponent(message),
          },
          body: '',
        });
      });
      await refresh.click();
      await expect(graph.getByText(message)).toBeVisible();
      await expect(graph.getByText('Loading recorded connections…')).toHaveCount(0);
      // Without a fresh root there is nothing current to show, only a plan to retry.
      await expect(root).toHaveCount(busy === 'root' ? 0 : 1);
      await page.unrouteAll({ behavior: 'wait' });
      await refresh.click();
      await expect(root).toBeVisible();
      await expect(peer).toBeVisible();
      await expect(graph.getByText(message)).toHaveCount(0);
    });
  });

// A refused card is settled. Another failing branch must not repeat its read.
test('a refused card is not read again while another branch is unavailable', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'Settled host');
    const refusedPort = await create(m.AssetKind.PORT, 'Refused port', host);
    const refused = await create(m.AssetKind.INTERFACE, 'Refused card', refusedPort);
    const failingPort = await create(m.AssetKind.PORT, 'Failing port', host);
    await create(m.AssetKind.INTERFACE, 'Selected card', failingPort);
    await page.goto(
      `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
    );
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const subject = graph.getByRole('combobox', { name: 'Expansion subject' });
    const refusedCard = graph.getByRole('button', { name: 'Refused card, interface', exact: true });
    const selectedCard = graph.getByRole('button', {
      name: 'Selected card, interface',
      exact: true,
    });
    const inspect = async (card: Locator) => {
      await card.click();
      await page.getByRole('button', { name: 'Close resource details' }).click();
      await expect(card).toBeFocused();
    };
    for (const [label, card] of [
      ['Refused port', refusedCard],
      ['Failing port', selectedCard],
    ] as const) {
      await choose(subject, label);
      await graph.getByRole('button', { name: 'Expand', exact: true }).click();
      await expect(card).toBeVisible();
    }
    await inspect(refusedCard);
    await choose(subject, 'Refused port');
    await graph.getByRole('button', { name: 'Collapse', exact: true }).click();
    await expect(refusedCard).toBeVisible();
    await inspect(selectedCard);
    const other = await create(m.AssetKind.DEVICE, 'Unrelated scope');
    let refusedReads = 0,
      failedReads = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const request = sentRequest(route);
      const id =
        request.command.oneofKind === 'networkNeighborhood'
          ? request.command.networkNeighborhood.root?.assetId
          : undefined;
      if (id === failingPort.assetId) {
        failedReads++;
        return route.fulfill({ status: 503, body: 'Temporary service failure' });
      }
      if (id !== refused.assetId) return route.continue();
      refusedReads++;
      request.working!.focus = other;
      const bytes = m.Request.toBinary(request);
      const frame = Buffer.alloc(bytes.length + 5);
      frame.writeUInt32BE(bytes.length, 1);
      frame.set(bytes, 5);
      await route.continue({ postData: frame });
    });
    const loading = graph.getByText('Loading recorded connections…');
    await page.getByRole('banner').getByRole('button', { name: 'Refresh', exact: true }).click();
    await expect(refusedCard).toHaveCount(0);
    await expect(selectedCard).toBeVisible();
    await expect(loading).toHaveCount(0);
    expect([refusedReads, failedReads]).toEqual([1, 1]);
    await graph.getByRole('button', { name: 'Refresh neighborhood' }).click();
    await expect.poll(() => failedReads).toBe(2);
    await expect(selectedCard).toBeVisible();
    await expect(loading).toHaveCount(0);
    expect(refusedReads).toBe(1);
  });
});

test('returning from named cable ends focuses the selected cable', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const [cable] = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.CABLE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Named cable' } }],
        }),
      })
    ).mutation.targets;
    for (let i = 0; i < 26; i++)
      await rpc({
        oneofKind: 'physical',
        physical: m.Physical.create({
          action: {
            oneofKind: 'cableEnd',
            cableEnd: {
              cable,
              end: m.PhysicalCableEnd.create({
                key: String(i),
                name: `End ${i}`,
                basis: 'Observed labels',
              }),
            },
          },
        }),
      });
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(
      `${url}/#/?view=1&networkRoot=${cable.assetId}&networkRootInc=${cable.incarnation}`,
    );
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const opener = graph.getByRole('button', { name: 'More named ends in resource details' });
    await opener.click();
    const detail = page.getByRole('region', { name: 'Resource details' });
    await expect(detail).toBeVisible();
    const held = Promise.withResolvers<void>();
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (command.oneofKind === 'prepare') await held.promise;
      await route.continue();
    });
    try {
      await detail.getByRole('button', { name: 'Close resource details' }).click();
      await expect(detail).toBeHidden();
      await expect(opener).toBeVisible();
    } finally {
      held.resolve();
      await page.unrouteAll({ behavior: 'wait' });
    }
    await expect(
      graph.getByRole('button', { name: 'Named cable, cable', exact: true }),
    ).toBeFocused();
  });
});

for (const mode of ['retained', 'selected', 'expanded', 'pinned'])
  test(`scene growth preserves earlier pages within the scene budget (${mode})`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { m, rpc, create } = workspaceClient(url);
      const host = await create(m.AssetKind.DEVICE, 'Growing host');
      const ports = [];
      // Keep the 128-card boundary while preparing each port in one reviewed batch.
      for (let i = 0; i < 7; i++) {
        const port = await create(m.AssetKind.PORT, `Growing port ${i}`, host);
        ports.push(port);
        const count = i === 6 ? 16 : 17;
        const rows = Array.from(
          { length: count },
          (_, j) => `${i}-${j},Growing interface ${i}-${j}`,
        );
        const preview = (
          await rpc(
            {
              oneofKind: 'import',
              import: m.Import.create({
                source: 'Scene growth',
                kind: m.AssetKind.INTERFACE,
                parent: port,
                csv: ['external_id,name', ...rows].join('\n'),
                mappings: [{ source: 'name', field: 'name' }],
              }),
            },
            port,
          )
        ).preview;
        expect(preview.id).toBeTruthy();
        const applied = await rpc(
          { oneofKind: 'import', import: m.Import.create({ preview: preview.id }) },
          port,
        );
        expect(applied.mutation.targets).toHaveLength(count);
      }
      const retainedPort = await create(m.AssetKind.PORT, 'Retained branch', host);
      await create(m.AssetKind.INTERFACE, 'Retained card', retainedPort);
      await page.goto(
        `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
      );
      const graph = page.getByRole('region', { name: 'Current network topology' });
      const subject = graph.getByRole('combobox', { name: 'Expansion subject' });
      await choose(subject, 'Retained branch');
      await graph.getByRole('button', { name: 'Expand', exact: true }).click();
      const retained = graph.getByRole('button', { name: 'Retained card, interface', exact: true });
      await retained.click();
      await page.getByRole('button', { name: 'Close resource details' }).click();
      await choose(subject, 'Retained branch');
      await graph.getByRole('button', { name: 'Collapse', exact: true }).click();
      await expect(retained).toBeVisible();
      for (let i = 0; i < 7; i++) {
        await choose(subject, `Growing port ${i}`);
        await graph.getByRole('button', { name: 'Expand', exact: true }).click();
        await expect(graph.locator('.network-topology-node')).toHaveCount(
          10 + 17 * (i + 1) - (i === 6 ? 1 : 0),
        );
      }
      // With the root collapsed, the last expansion alone supplies its own card.
      if (mode === 'expanded') {
        await choose(subject, 'Growing host');
        await graph.getByRole('button', { name: 'Collapse', exact: true }).click();
        await expect(graph.locator('.network-topology-node')).toHaveCount(127);
      }
      const selected = graph.getByRole('button', {
        name: mode === 'expanded' ? 'Growing port 6, port' : 'Growing interface 6-0, interface',
        exact: true,
      });
      if (mode === 'pinned') {
        await graph.getByRole('button', { name: 'Arrange', exact: true }).click();
        await selected.press('ArrowRight');
        await graph.getByRole('button', { name: 'Done arranging' }).click();
      } else if (mode !== 'retained') await selected.click();
      await create(m.AssetKind.INTERFACE, 'Growth first', ports[0]);
      await create(m.AssetKind.INTERFACE, 'Growth second', ports[6]);
      if (mode === 'expanded') await create(m.AssetKind.INTERFACE, 'Growth third', ports[6]);
      if (mode === 'selected' || mode === 'expanded')
        await page.getByRole('button', { name: 'Close resource details' }).click();
      else
        await page
          .getByRole('banner')
          .getByRole('button', { name: 'Refresh', exact: true })
          .click();
      await expect(
        graph.getByRole('status').filter({ hasText: /Neighborhood limit reached/ }),
      ).toBeVisible();
      await expect(
        graph.getByRole('button', { name: 'Growing host, device', exact: true }),
      ).toBeVisible();
      await expect(
        graph.getByRole('button', { name: 'Growth first, interface', exact: true }),
      ).toBeVisible();
      await expect(retained).toBeVisible();
      expect(await graph.locator('.network-topology-node').count()).toBeLessThanOrEqual(128);
      if (mode === 'pinned') await expect(selected).toBeVisible();
      else if (mode !== 'retained') await expect(selected).toBeFocused();
    });
  });

test('a failed root continuation keeps its freshly authorized first page', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'Paged host');
    for (let i = 0; i < 27; i++) await create(m.AssetKind.PORT, `Paged port ${i}`, host);
    await page.goto(
      `${url}/#/?view=1&networkRoot=${host.assetId}&networkRootInc=${host.incarnation}`,
    );
    const graph = page.getByRole('region', { name: 'Current network topology' });
    const root = graph.getByRole('button', { name: 'Paged host, device', exact: true });
    const more = graph.getByRole('button', { name: 'Load more connections', exact: true });
    await more.click();
    await expect(graph.locator('.network-topology-node')).toHaveCount(28);
    await create(m.AssetKind.DEVICE, 'Inventory change');
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (command.oneofKind === 'networkNeighborhood' && command.networkNeighborhood.cursor)
        return route.fulfill({ status: 503, body: 'Temporary service failure' });
      await route.continue();
    });
    await page.getByRole('banner').getByRole('button', { name: 'Refresh', exact: true }).click();
    await expect(graph.getByRole('status').filter({ hasText: /unavailable/i })).toBeVisible();
    await expect(root).toBeVisible();
    await expect(graph.locator('.network-topology-node')).toHaveCount(26);
    await page.unrouteAll({ behavior: 'wait' });
    await more.click();
    await expect(graph.locator('.network-topology-node')).toHaveCount(28);
  });
});

test('dense topology bounds browser work and keeps the neighborhood inspectable', async ({
  page,
}) => {
  // A bipartite cyclic graph with 25 nodes and 144 recorded links exceeds the edge budget.
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const host = await create(m.AssetKind.DEVICE, 'Edge host');
    const interfaces = [];
    for (let index = 0; index < 16; index++)
      interfaces.push(await create(m.AssetKind.INTERFACE, `Fabric port ${index}`, host));
    for (let index = 0; index < 9; index++) {
      const segment = await create(m.AssetKind.L2_DOMAIN, `Fabric segment ${index}`);
      for (const from of interfaces)
        await rpc({
          oneofKind: 'relation',
          relation: m.Relationship.create({
            relation: { from, to: segment, kind: m.RelationKind.ON },
          }),
        });
    }
    await page.setViewportSize({ width: 1440, height: 900 });
    const cdp = await page.context().newCDPSession(page);
    await page.goto(`${url}/#/?view=1&search=Fabric`);
    const graph = page.getByRole('region', { name: 'Current network topology' });
    await expect(graph.locator('.network-topology-node')).toHaveCount(25);
    await expect(graph.locator('svg path')).toHaveCount(128);
    await expect(
      graph.getByText('More recorded links are available in resource details.'),
    ).toBeVisible();
    await cdp.send('HeapProfiler.collectGarbage');
    const heap = await cdp.send('Runtime.getHeapUsage');
    await graph.getByRole('button', { name: 'Arrange', exact: true }).click();
    const times = await graph
      .getByRole('button', { name: 'Fabric port 0, interface', exact: true })
      .evaluate(async (node) => {
        const times: number[] = [];
        for (let index = 0; index < 50; index++) {
          const start = performance.now();
          node.dispatchEvent(
            new KeyboardEvent('keydown', {
              key: index % 2 ? 'ArrowLeft' : 'ArrowRight',
              bubbles: true,
            }),
          );
          await new Promise((resolve) =>
            requestAnimationFrame(() => requestAnimationFrame(resolve)),
          );
          times.push(performance.now() - start);
        }
        return times.sort((a, b) => a - b);
      });
    console.log(
      `Dense Chromium topology: whole-page JS heap ${heap.usedSize} bytes, keyboard-to-render p95 ${times[47]} ms, p99 ${times[49]} ms`,
    );
    await graph.getByRole('button', { name: 'Done arranging' }).click();
    await graph.getByRole('button', { name: 'Fabric segment 0, l2 domain', exact: true }).click();
    const detail = page.getByRole('region', { name: 'Resource details' });
    await expect(
      detail.getByRole('heading', { name: 'Fabric segment 0', exact: true }),
    ).toBeVisible();
    await expect(
      detail.getByRole('button', { name: 'on · Fabric port 0', exact: true }),
    ).toBeVisible();
    await detail.getByRole('button', { name: 'Explore recorded connections' }).click();
    const subject = graph.getByRole('combobox', { name: 'Expansion subject' });
    const expand = graph.getByRole('button', { name: 'Expand', exact: true });
    const shared = graph.getByRole('button', { name: 'Fabric segment 1, l2 domain', exact: true });
    await expect(
      graph.getByRole('button', { name: 'Fabric port 0, interface', exact: true }),
    ).toBeVisible();
    const started = Date.now();
    await choose(subject, 'Fabric port 0');
    await expand.click();
    await expect(shared).toBeVisible();
    const firstExpansion = Date.now() - started;
    const sharedPosition = await shared.evaluate((node) => [node.style.left, node.style.top]);
    await choose(subject, 'Fabric port 1');
    await expand.click();
    await expect(graph.getByRole('button', { name: 'Load more connections' })).toHaveCount(0);
    await expect(graph.locator('svg path')).toHaveCount(34);
    await choose(subject, 'Fabric port 0');
    await graph.getByRole('button', { name: 'Collapse', exact: true }).click();
    await expect(shared).toHaveCount(1);
    expect(await shared.evaluate((node) => [node.style.left, node.style.top])).toEqual(
      sharedPosition,
    );
    await cdp.send('HeapProfiler.collectGarbage');
    const neighborhoodHeap = await cdp.send('Runtime.getHeapUsage');
    console.log(
      `Expanded Chromium neighborhood: ${firstExpansion} ms first expansion, JS heap ${neighborhoodHeap.usedSize} bytes after collapsing one shared expansion`,
    );
  });
});
