import { test, expect, type Locator, type Page, type Route } from '@playwright/test';
import { choose } from './choose.ts';
import { withFieldHost } from './field-host.ts';
import type { AssetKind } from './messages.ts';
import { reportedRevision } from './reported-revision.ts';
import { sentRequest, workspaceClient } from './workspace-client.ts';

async function fixture(url: string) {
  const { m, rpc, revision } = workspaceClient(url);
  async function create(kind: AssetKind, name: string) {
    return (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
        }),
      })
    ).mutation.targets[0];
  }
  const target = await create(m.AssetKind.DOMAIN, 'Managed domain');
  const account = await create(m.AssetKind.PROVIDER_ACCOUNT, 'Personal registrar');
  for (const [name, type] of [
    ['TTL', m.FieldType.INTEGER],
    ['Enabled', m.FieldType.BOOLEAN],
    ['Alias', m.FieldType.TEXT],
  ] as const) {
    await rpc({
      oneofKind: 'definition',
      definition: m.Definition.create({ name, type, kinds: [m.AssetKind.DOMAIN] }),
    });
  }
  await rpc({
    oneofKind: 'externalAccount',
    externalAccount: m.ExternalAccount.create({
      target: account,
      expected: 1n,
      metadata: {
        issuer: 'registrar.example',
        subject: 'selected-owner',
        kind: m.ExternalAccountKind.ADMINISTRATION,
        delegation: m.AccountDelegation.OWNER_ONLY,
      },
      add: [{ kind: m.AccountLinkKind.MANAGED_RESOURCE, target }],
    }),
  });
  return { m, rpc, target, account, revision };
}

test('a saved request does not ask to review input it no longer holds', async ({ page }) => {
  // The person's own save moves the revision before the page behind the dialog is read again.
  await withFieldHost(async (url) => {
    const { m, target, revision } = await fixture(url);
    const report = await reportedRevision(
      page,
      (revision) => m.InventoryRevision.toBinary({ revision }),
      revision,
    );
    await page.goto(`${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
    await page.getByRole('button', { name: 'Request account owner action', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Request account owner action' });
    await choose(
      dialog.getByRole('combobox', { name: 'TTL change', exact: true }),
      'Set requested value',
    );
    await dialog.getByLabel('TTL requested value', { exact: true }).fill('0');
    await dialog
      .getByLabel('Valid until', { exact: true })
      .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
    const held = Promise.withResolvers<void>();
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (command.oneofKind === 'query') await held.promise;
      await route.continue();
    });
    try {
      await dialog.getByRole('button', { name: 'Save request', exact: true }).click();
      await expect(dialog.getByText('Request saved', { exact: false })).toBeVisible();
      await report();
      await expect(dialog.getByRole('status')).toHaveText(
        'Request saved. Waiting for independent approval.',
      );
    } finally {
      held.resolve();
      await page.unrouteAll({ behavior: 'wait' });
    }
  });
});

for (const width of [1440, 390])
  test(`typed owner request recovers a lost create at ${width}px`, async ({ page }) => {
    // The actual server commits before the response is lost. No second request or inventory edit is allowed.
    await withFieldHost(async (url) => {
      const { m, rpc, target, account, revision } = await fixture(url);
      const initial = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail
        .item;
      const anchor = width === 1440 ? account : target;
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${url}/#/?asset=${anchor.assetId}&incarnation=${anchor.incarnation}`);
      const requestAction = page.getByRole('button', {
        name: width === 1440 ? 'Request owner action' : 'Request account owner action',
        exact: true,
      });
      await expect(requestAction).toBeEnabled();
      await requestAction.press('Enter');
      const dialog = page.getByRole('dialog', { name: 'Request account owner action' });
      await expect(dialog.getByText('Recorded in Omloom: Unknown').first()).toBeVisible();
      await choose(
        dialog.getByRole('combobox', { name: 'TTL change', exact: true }),
        'Set requested value',
      );
      await dialog.getByLabel('TTL requested value', { exact: true }).fill('0');
      await choose(
        dialog.getByRole('combobox', { name: 'Enabled change', exact: true }),
        'Set requested value',
      );
      await choose(
        dialog.getByRole('combobox', { name: 'Enabled requested value', exact: true }),
        'False',
      );
      await choose(
        dialog.getByRole('combobox', { name: 'Alias change', exact: true }),
        'Clear explicitly',
      );
      await dialog
        .getByLabel('Valid until', { exact: true })
        .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
      let creates = 0;
      const lose = async (route: Route) => {
        const request = sentRequest(route);
        if (request.command.oneofKind === 'ownerRequest') {
          const action = request.command.ownerRequest.action;
          if (action === m.OwnerRequestAction.CREATE) {
            creates++;
            await route.fetch();
            await route.abort('failed');
            return;
          }
          if (action === m.OwnerRequestAction.LOOKUP && width === 390) {
            await route.abort('failed');
            return;
          }
        }
        await route.continue();
      };
      await page.route('**/omloom.workspace.v1.Workspace/Call', lose);
      await dialog.getByRole('button', { name: 'Save request', exact: true }).click();
      if (width === 390) {
        await expect(dialog.getByRole('button', { name: 'Check saved request' })).toBeVisible();
        await expect(dialog.getByRole('alert')).toContainText('previous save is unconfirmed');
        await page.unroute('**/omloom.workspace.v1.Workspace/Call', lose);
        await page.reload();
        await page
          .getByRole('button', { name: 'Request account owner action', exact: true })
          .click();
        await expect(dialog.getByRole('status')).toContainText('Request saved');
        await dialog.getByRole('button', { name: 'Return to resource' }).click();
      } else {
        await expect(page.getByRole('dialog', { name: 'Owner action request' })).toBeVisible();
        await page.unroute('**/omloom.workspace.v1.Workspace/Call', lose);
        await page.getByRole('dialog').getByRole('button', { name: 'Close dialog' }).click();
      }
      expect(creates).toBe(1);
      expect(
        (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item,
      ).toEqual(initial);
      const state = (
        await rpc({
          oneofKind: 'externalAccount',
          externalAccount: m.ExternalAccount.create({ target: account }),
        })
      ).externalAccount;
      expect(state.requests).toHaveLength(1);
      const saved = (
        await rpc({
          oneofKind: 'ownerRequest',
          ownerRequest: m.OwnerRequest.create({
            action: m.OwnerRequestAction.READ,
            account,
            operationId: state.requests[0].operationId,
          }),
        })
      ).ownerRequest;
      expect(saved.arguments.map((field) => field.value.oneofKind).sort()).toEqual([
        'clear',
        'flag',
        'integer',
      ]);
      expect(
        saved.arguments.find((field) => field.value.oneofKind === 'integer')?.value.integer,
      ).toBe(0n);
      expect(saved.arguments.find((field) => field.value.oneofKind === 'flag')?.value.flag).toBe(
        false,
      );
      expect(saved.operation.state).toBe(m.OperationState.BLOCKED);
      await expect(
        page.getByText(`Current accepted state · revision ${await revision()}`, { exact: true }),
      ).toHaveCount(1);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
    });
  });

for (const approvedElsewhere of [false, true])
  test(`owner approval waits for a successful account refresh (approved elsewhere: ${approvedElsewhere})`, async ({
    page,
  }) => {
    // An accepted create advances the inventory revision before the account refresh arrives.
    await withFieldHost(async (url) => {
      const { m, account, rpc } = await fixture(url);
      await page.goto(`${url}/#/?asset=${account.assetId}&incarnation=${account.incarnation}`);
      await page.getByRole('button', { name: 'Request owner action', exact: true }).click();
      const editor = page.getByRole('dialog', { name: 'Request account owner action' });
      await choose(
        editor.getByRole('combobox', { name: 'TTL change', exact: true }),
        'Set requested value',
      );
      await editor.getByLabel('TTL requested value', { exact: true }).fill('0');
      await editor
        .getByLabel('Valid until', { exact: true })
        .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
      let created = false,
        interrupted = false;
      const gate = Promise.withResolvers<void>();
      const delay = async (route: Route) => {
        const { command } = sentRequest(route);
        if (
          command.oneofKind === 'ownerRequest' &&
          command.ownerRequest.action === m.OwnerRequestAction.CREATE
        )
          created = true;
        if (created && !interrupted && command.oneofKind === 'externalAccount') {
          interrupted = true;
          await gate.promise;
          await route.abort('failed');
        } else await route.continue();
      };
      await page.route('**/omloom.workspace.v1.Workspace/Call', delay);
      try {
        await editor.getByRole('button', { name: 'Save request', exact: true }).click();
        const dialog = page.getByRole('dialog', { name: 'Owner action request' });
        const approve = dialog.getByRole('button', {
          name: 'Approve requested change',
          exact: true,
        });
        await expect(approve).toBeDisabled();
        await expect(dialog.getByRole('button', { name: 'Close dialog' })).toBeDisabled();
        gate.resolve();
        await expect(dialog.getByRole('alert')).toBeVisible();
        await expect(approve).toBeDisabled();
        if (approvedElsewhere) {
          const state = (
            await rpc({
              oneofKind: 'externalAccount',
              externalAccount: m.ExternalAccount.create({ target: account }),
            })
          ).externalAccount;
          const operation = state.requests[0];
          await rpc({
            oneofKind: 'ownerRequest',
            ownerRequest: m.OwnerRequest.create({
              action: m.OwnerRequestAction.APPROVE,
              account,
              accountRevision: state.item.revision,
              operationId: operation.operationId,
              expected: operation.revision,
            }),
          });
        }
        await dialog.getByRole('button', { name: 'Refresh account', exact: true }).click();
        if (!approvedElsewhere) {
          await expect(approve).toBeEnabled();
          await approve.click();
        }
        await expect(
          dialog.getByText('Approved; waiting for the account owner.', { exact: true }),
        ).toBeVisible();
      } finally {
        gate.resolve();
        await page.unrouteAll({ behavior: 'wait' });
      }
    });
  });

test('a late original create preserves the differently reviewed draft', async ({ page }) => {
  // The missing outcome becomes accepted just before the revised create.
  await withFieldHost(async (url) => {
    const { m, rpc, target, account } = await fixture(url);
    await page.goto(`${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
    await page.getByRole('button', { name: 'Request account owner action', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Request account owner action' });
    await choose(
      dialog.getByRole('combobox', { name: 'TTL change', exact: true }),
      'Set requested value',
    );
    await dialog.getByLabel('TTL requested value', { exact: true }).fill('0');
    await dialog
      .getByLabel('Valid until', { exact: true })
      .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
    let original: Buffer | null = null;
    const race = async (route: Route) => {
      const request = sentRequest(route);
      if (
        request.command.oneofKind === 'ownerRequest' &&
        request.command.ownerRequest.action === m.OwnerRequestAction.CREATE
      ) {
        if (!original) {
          original = route.request().postDataBuffer();
          await route.abort('failed');
          return;
        }
        await route.fetch({ postData: original });
      }
      await route.continue();
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call', race);
    await dialog.getByRole('button', { name: 'Save request', exact: true }).click();
    await dialog.getByRole('button', { name: 'Review current values for this request' }).click();
    await dialog.getByLabel('TTL requested value', { exact: true }).fill('1');
    await dialog.getByRole('button', { name: 'Save request', exact: true }).click();
    // The report that the inventory changed is a status of its own and may stand beside it.
    await expect(
      dialog.getByRole('status').filter({ hasText: 'Earlier request recovered' }),
    ).toBeVisible();
    await dialog.getByRole('button', { name: 'Continue editing' }).click();
    await expect(dialog.getByLabel('TTL requested value', { exact: true })).toHaveValue('1');
    const saved = (
      await rpc({
        oneofKind: 'externalAccount',
        externalAccount: m.ExternalAccount.create({ target: account }),
      })
    ).externalAccount;
    expect(saved.requests).toHaveLength(1);
    const operation = (
      await rpc({
        oneofKind: 'ownerRequest',
        ownerRequest: m.OwnerRequest.create({
          action: m.OwnerRequestAction.READ,
          account,
          operationId: saved.requests[0].operationId,
        }),
      })
    ).ownerRequest;
    expect(operation.arguments[0].value.integer).toBe(0n);
  });
});

test('recovering another approved request resets the report outcome', async ({ page, context }) => {
  // An outcome selected without submitting belongs only to the opened operation.
  await withFieldHost(async (url) => {
    const { m, rpc, account, target } = await fixture(url);
    const other = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DOMAIN,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Other domain' } }],
        }),
      })
    ).mutation.targets[0];
    const accountState = async () =>
      (
        await rpc({
          oneofKind: 'externalAccount',
          externalAccount: m.ExternalAccount.create({ target: account }),
        })
      ).externalAccount;
    await rpc({
      oneofKind: 'externalAccount',
      externalAccount: m.ExternalAccount.create({
        target: account,
        expected: (await accountState()).item.revision,
        add: [{ kind: m.AccountLinkKind.MANAGED_RESOURCE, target: other }],
      }),
    });
    const approve = async (operation: { operationId: string; revision: bigint }) =>
      rpc({
        oneofKind: 'ownerRequest',
        ownerRequest: m.OwnerRequest.create({
          action: m.OwnerRequestAction.APPROVE,
          account,
          accountRevision: (await accountState()).item.revision,
          operationId: operation.operationId,
          expected: operation.revision,
        }),
      });
    const created = (
      await rpc({
        oneofKind: 'ownerRequest',
        ownerRequest: m.OwnerRequest.create({
          action: m.OwnerRequestAction.CREATE,
          account,
          target: other,
          accountRevision: (await accountState()).item.revision,
          targetRevision: (await rpc({ oneofKind: 'read', read: m.Read.create({ target: other }) }))
            .detail.item.revision,
          change: 'set-description',
          arguments: [{ name: 'description', value: { oneofKind: 'text', text: 'Other change' } }],
          retryKey: crypto.randomUUID(),
          expiresAtMs: BigInt(Date.now() + 86400000),
        }),
      })
    ).ownerRequest;
    await approve(created.operation);
    const second = await context.newPage();
    try {
      await second.goto(`${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
      await second
        .getByRole('button', { name: 'Request account owner action', exact: true })
        .click();
      const editor = second.getByRole('dialog', { name: 'Request account owner action' });
      await choose(
        editor.getByRole('combobox', { name: 'TTL change', exact: true }),
        'Set requested value',
      );
      await editor.getByLabel('TTL requested value', { exact: true }).fill('0');
      await editor
        .getByLabel('Valid until', { exact: true })
        .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
      await second.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const { command } = sentRequest(route);
        if (command.oneofKind === 'ownerRequest') {
          if (command.ownerRequest.action === m.OwnerRequestAction.CREATE) {
            await route.fetch();
            await route.abort('failed');
            return;
          }
          if (command.ownerRequest.action === m.OwnerRequestAction.LOOKUP) {
            await route.abort('failed');
            return;
          }
        }
        await route.continue();
      });
      await editor.getByRole('button', { name: 'Save request', exact: true }).click();
      await expect(editor.getByRole('button', { name: 'Check saved request' })).toBeVisible();
      const recovered = (await accountState()).requests.find(
        (operation) => operation.target.assetId === target.assetId,
      )!;
      await approve(recovered);
      await page.goto(`${url}/#/?asset=${account.assetId}&incarnation=${account.incarnation}`);
      await page
        .getByRole('button', { name: 'Other domain · Waiting for owner action', exact: true })
        .click();
      const report = page.getByRole('dialog', { name: 'Owner action request' });
      await choose(report.getByLabel('Owner-reported outcome'), 'Confirmed');
      await report.getByRole('button', { name: 'Close dialog' }).click();
      await page.getByRole('button', { name: 'Request owner action', exact: true }).click();
      await expect(
        report.getByText('Requested property change · Managed domain', { exact: true }),
      ).toBeVisible();
      await expect(report.getByLabel('Owner-reported outcome')).toHaveValue('');
      await expect(report.getByRole('button', { name: 'Record owner report' })).toBeDisabled();
    } finally {
      await second.close();
    }
  });
});

for (const commitBeforeRejection of [false, true])
  test(`a late rejected submission preserves another tab recovery reference (commit first: ${commitBeforeRejection})`, async ({
    page,
    context,
  }) => {
    // Two real submissions share a retry key, but a rejection settles only its own submission.
    await withFieldHost(async (url) => {
      const { m, rpc, target, account } = await fixture(url);
      const location = `${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`;
      const entry = async (tab: Page) => {
        await tab.goto(location);
        await tab
          .getByRole('button', { name: 'Request account owner action', exact: true })
          .click();
        return tab.getByRole('dialog', { name: 'Request account owner action' });
      };
      const fill = async (dialog: Locator, dns: string) => {
        await choose(
          dialog.getByRole('combobox', { name: 'DNS name change', exact: true }),
          'Set requested value',
        );
        await dialog.getByLabel('DNS name requested value', { exact: true }).fill(dns);
        await dialog
          .getByLabel('Valid until', { exact: true })
          .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
      };
      const first = await entry(page);
      await fill(first, 'invalid name');
      const gate = Promise.withResolvers<void>();
      const ready = Promise.withResolvers<void>();
      const keys: (string | undefined)[] = [];
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const { command } = sentRequest(route);
        if (
          command.oneofKind === 'ownerRequest' &&
          command.ownerRequest.action === m.OwnerRequestAction.CREATE
        ) {
          keys.push(command.ownerRequest.retryKey);
          const response = await route.fetch();
          expect(response.headers()['omloom-mutation-outcome']).toBe('not-committed');
          ready.resolve();
          await gate.promise;
          await route.fulfill({ response });
        } else await route.continue();
      });
      const second = await context.newPage();
      const secondGate = Promise.withResolvers<void>();
      const secondSubmitted = Promise.withResolvers<void>();
      try {
        await first.getByRole('button', { name: 'Save request', exact: true }).click();
        await ready.promise;
        const editor = await entry(second);
        await editor
          .getByRole('button', { name: 'Review current values for this request' })
          .click();
        await fill(editor, 'example.test');
        let submitted = false;
        await second.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
          const { command } = sentRequest(route);
          if (command.oneofKind === 'ownerRequest') {
            if (command.ownerRequest.action === m.OwnerRequestAction.CREATE) {
              keys.push(command.ownerRequest.retryKey);
              submitted = true;
              secondSubmitted.resolve();
              await secondGate.promise;
              await route.fetch();
              await route.abort('failed');
              return;
            }
            if (submitted && command.ownerRequest.action === m.OwnerRequestAction.LOOKUP) {
              await route.abort('failed');
              return;
            }
          }
          await route.continue();
        });
        await editor.getByRole('button', { name: 'Save request', exact: true }).click();
        await secondSubmitted.promise;
        expect(keys).toHaveLength(2);
        expect(keys[1]).toBe(keys[0]);
        if (commitBeforeRejection) {
          secondGate.resolve();
          await expect(editor.getByRole('button', { name: 'Check saved request' })).toBeVisible();
          gate.resolve();
          await expect(first.getByRole('status')).toContainText('Earlier request recovered');
          await first.getByRole('button', { name: 'Continue editing' }).click();
          await expect(first.getByLabel('DNS name requested value', { exact: true })).toHaveValue(
            'invalid name',
          );
          await second.unrouteAll({ behavior: 'wait' });
          await second.reload();
          await second
            .getByRole('button', { name: 'Request account owner action', exact: true })
            .click();
          await expect(editor.getByRole('status')).toContainText('Request saved');
          expect(
            (
              await rpc({
                oneofKind: 'externalAccount',
                externalAccount: m.ExternalAccount.create({ target: account }),
              })
            ).externalAccount.requests,
          ).toHaveLength(1);
          return;
        }
        gate.resolve();
        await expect(
          first.getByRole('alert').filter({ hasText: 'Review the current fields' }),
        ).toBeVisible();
        secondGate.resolve();
        await expect(editor.getByRole('button', { name: 'Check saved request' })).toBeVisible();
        await second.unrouteAll({ behavior: 'wait' });
        await second.reload();
        await second
          .getByRole('button', { name: 'Request account owner action', exact: true })
          .click();
        await expect(editor.getByRole('status')).toContainText('Request saved');
        expect(
          (
            await rpc({
              oneofKind: 'externalAccount',
              externalAccount: m.ExternalAccount.create({ target: account }),
            })
          ).externalAccount.requests,
        ).toHaveLength(1);
      } finally {
        gate.resolve();
        secondGate.resolve();
        await page.unrouteAll({ behavior: 'wait' });
        await second.unrouteAll({ behavior: 'wait' });
        await second.close();
      }
    });
  });

for (const scenario of ['same draft', 'different draft', 'distinct pending keys'])
  test(`a completed save in another tab cannot replace the re-reviewed retry key (${scenario})`, async ({
    page,
    context,
  }) => {
    // The missing outcome is reviewed while its original submission is still in flight.
    await withFieldHost(async (url) => {
      const { m, rpc, target, account } = await fixture(url);
      const location = `${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`;
      const entry = async (tab: Page) => {
        await tab.goto(location);
        await tab
          .getByRole('button', { name: 'Request account owner action', exact: true })
          .click();
        return tab.getByRole('dialog', { name: 'Request account owner action' });
      };
      const validity = new Date(Date.now() + 86400000).toISOString().slice(0, 16);
      const fill = async (editor: Locator) => {
        await choose(
          editor.getByRole('combobox', { name: 'TTL change', exact: true }),
          'Set requested value',
        );
        await editor.getByLabel('TTL requested value', { exact: true }).fill('0');
        await editor.getByLabel('Valid until', { exact: true }).fill(validity);
      };
      const gate = Promise.withResolvers<void>();
      const ready = Promise.withResolvers<void>();
      const first = await entry(page);
      await fill(first);
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const { command } = sentRequest(route);
        if (
          command.oneofKind === 'ownerRequest' &&
          command.ownerRequest.action === m.OwnerRequestAction.CREATE
        ) {
          ready.resolve();
          await gate.promise;
        }
        await route.continue();
      });
      const second = await context.newPage();
      try {
        await first.getByRole('button', { name: 'Save request', exact: true }).click();
        await ready.promise;
        const editor = await entry(second);
        await expect(
          editor.getByRole('button', { name: 'Review current values for this request' }),
        ).toBeVisible();
        gate.resolve();
        await expect(first.getByRole('status')).toContainText('Request saved');
        // The report of that save moves the fields below it, so it comes before they are used.
        await expect(editor.getByText(/^The inventory changed\./)).toBeVisible();
        await editor
          .getByRole('button', { name: 'Review current values for this request' })
          .click();
        await fill(editor);
        if (scenario !== 'same draft') {
          await editor.getByLabel('TTL requested value', { exact: true }).fill('1');
          await second.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
            const { command } = sentRequest(route);
            if (command.oneofKind === 'ownerRequest') {
              if (command.ownerRequest.action === m.OwnerRequestAction.CREATE) {
                await route.fetch();
                await route.abort('failed');
                return;
              }
              if (command.ownerRequest.action === m.OwnerRequestAction.LOOKUP) {
                await route.abort('failed');
                return;
              }
            }
            await route.continue();
          });
          await editor.getByRole('button', { name: 'Save request', exact: true }).click();
          await expect(editor.getByRole('button', { name: 'Check saved request' })).toBeVisible();
          await second.unrouteAll({ behavior: 'wait' });
          if (scenario === 'distinct pending keys') {
            const third = await context.newPage();
            try {
              const recovered = await entry(third);
              await expect(recovered.getByRole('status')).toContainText(
                /Earlier request recovered|Request saved/,
              );
              await recovered.getByRole('button', { name: 'Return to resource' }).click();
              await third
                .getByRole('button', { name: 'Request account owner action', exact: true })
                .click();
              await fill(recovered);
              await third.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
                const { command } = sentRequest(route);
                if (
                  command.oneofKind === 'ownerRequest' &&
                  command.ownerRequest.action === m.OwnerRequestAction.CREATE
                )
                  await route.abort('failed');
                else await route.continue();
              });
              await recovered.getByRole('button', { name: 'Save request', exact: true }).click();
              await expect(
                recovered.getByRole('button', { name: 'Review current values for this request' }),
              ).toBeVisible();
            } finally {
              await third.close();
            }
          }
          await second.reload();
          await second
            .getByRole('button', { name: 'Request account owner action', exact: true })
            .click();
          if (scenario === 'distinct pending keys')
            await expect(
              editor.getByRole('button', { name: 'Check unconfirmed request', exact: true }),
            ).toHaveCount(2);
          else await expect(editor.getByRole('status')).toContainText('Earlier request recovered');
          expect(
            (
              await rpc({
                oneofKind: 'externalAccount',
                externalAccount: m.ExternalAccount.create({ target: account }),
              })
            ).externalAccount.requests,
          ).toHaveLength(1);
          return;
        }
        await editor.getByRole('button', { name: 'Save request', exact: true }).click();
        // The dialog may also report that the other tab changed the inventory.
        await expect(editor.getByRole('status').filter({ hasText: 'Request saved' })).toBeVisible();
        expect(
          (
            await rpc({
              oneofKind: 'externalAccount',
              externalAccount: m.ExternalAccount.create({ target: account }),
            })
          ).externalAccount.requests,
        ).toHaveLength(1);
      } finally {
        gate.resolve();
        await page.unrouteAll({ behavior: 'wait' });
        await second.close();
      }
    });
  });

test('out-of-range integer leaves the request ready for correction', async ({ page }) => {
  // Local encoding errors must not be treated as ambiguous server submissions.
  await withFieldHost(async (url) => {
    const { target } = await fixture(url);
    await page.goto(`${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
    await page.getByRole('button', { name: 'Request account owner action', exact: true }).click();
    const editor = page.getByRole('dialog', { name: 'Request account owner action' });
    await choose(
      editor.getByRole('combobox', { name: 'TTL change', exact: true }),
      'Set requested value',
    );
    await editor.getByLabel('TTL requested value', { exact: true }).fill('9223372036854775808');
    await editor
      .getByLabel('Valid until', { exact: true })
      .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
    await editor.getByRole('button', { name: 'Save request', exact: true }).click();
    await expect(editor.getByRole('alert')).toBeVisible();
    await expect(editor.getByLabel('TTL requested value', { exact: true })).toHaveValue(
      '9223372036854775808',
    );
    await expect(editor.getByRole('button', { name: 'Check saved request' })).toHaveCount(0);
    await editor.getByLabel('TTL requested value', { exact: true }).fill('9223372036854775807');
    await editor.getByRole('button', { name: 'Save request', exact: true }).click();
    await expect(editor.getByRole('status')).toContainText('Request saved');
  });
});

test('switching pending resources cannot retry a previous resource draft', async ({
  page,
  context,
}) => {
  // Both pending references originate from real, disconnected create attempts.
  await withFieldHost(async (url) => {
    const { m, rpc, target, account } = await fixture(url);
    const other = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DOMAIN,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Other domain' } }],
        }),
      })
    ).mutation.targets[0];
    const state = (
      await rpc({
        oneofKind: 'externalAccount',
        externalAccount: m.ExternalAccount.create({ target: account }),
      })
    ).externalAccount;
    await rpc({
      oneofKind: 'externalAccount',
      externalAccount: m.ExternalAccount.create({
        target: account,
        expected: state.item.revision,
        add: [{ kind: m.AccountLinkKind.MANAGED_RESOURCE, target: other }],
      }),
    });
    const disconnected = async (route: Route) => {
      const { command } = sentRequest(route);
      if (
        command.oneofKind === 'ownerRequest' &&
        command.ownerRequest.action === m.OwnerRequestAction.CREATE
      )
        await route.abort('failed');
      else await route.continue();
    };
    const fill = async (dialog: Locator) => {
      await choose(
        dialog.getByRole('combobox', { name: 'TTL change', exact: true }),
        'Set requested value',
      );
      await dialog.getByLabel('TTL requested value', { exact: true }).fill('123');
      await dialog
        .getByLabel('Valid until', { exact: true })
        .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
    };
    const second = await context.newPage();
    try {
      await second.route('**/omloom.workspace.v1.Workspace/Call', disconnected);
      for (const resource of [target, other]) {
        await second.goto(
          `${url}/#/?asset=${resource.assetId}&incarnation=${resource.incarnation}`,
        );
        await expect(
          second
            .getByRole('region', { name: 'Resource details', exact: true })
            .getByText(resource.assetId, { exact: true }),
        ).toBeVisible();
        await second
          .getByRole('button', { name: 'Request account owner action', exact: true })
          .click();
        const editor = second.getByRole('dialog', { name: 'Request account owner action' });
        await fill(editor);
        await editor.getByRole('button', { name: 'Save request', exact: true }).click();
        await expect(
          editor.getByRole('button', { name: 'Review current values for this request' }),
        ).toBeVisible();
      }
    } finally {
      await second.close();
    }
    await page.route('**/omloom.workspace.v1.Workspace/Call', disconnected);
    await page.goto(`${url}/#/?asset=${account.assetId}&incarnation=${account.incarnation}`);
    await page.getByRole('button', { name: 'Request owner action', exact: true }).click();
    const editor = page.getByRole('dialog', { name: 'Request account owner action' });
    const pending = editor.getByRole('button', { name: 'Check unconfirmed request', exact: true });
    await expect(pending).toHaveCount(2);
    await pending.first().click();
    await editor.getByRole('button', { name: 'Review current values for this request' }).click();
    await fill(editor);
    await editor.getByRole('button', { name: 'Save request', exact: true }).click();
    await editor.getByRole('button', { name: 'Review current values for this request' }).click();
    await pending.last().click();
    await expect(editor.getByRole('button', { name: 'Check saved request' })).toBeVisible();
    await expect(editor.getByRole('button', { name: 'Retry same request' })).toHaveCount(0);
    await editor.getByRole('button', { name: 'Review current values for this request' }).click();
    await expect(editor.getByRole('combobox', { name: 'TTL change', exact: true })).toHaveValue(
      'Do not request',
    );
    await expect(editor.getByLabel('Valid until', { exact: true })).toHaveValue('');
    await page.unrouteAll({ behavior: 'wait' });
    expect(
      (
        await rpc({
          oneofKind: 'externalAccount',
          externalAccount: m.ExternalAccount.create({ target: account }),
        })
      ).externalAccount.requests,
    ).toHaveLength(0);
  });
});

test('invalid property preserves the draft and a missing attempt resumes with the same key', async ({
  page,
}) => {
  // A definite validation rejection never creates an operation. A disconnected
  // attempt is recovered using the original reference even when its draft was lost.
  await withFieldHost(async (url) => {
    const { m, rpc, target, account } = await fixture(url);
    await rpc(
      {
        oneofKind: 'write',
        write: m.Write.create({
          target,
          expected: 1n,
          kind: m.AssetKind.DOMAIN,
          changes: [{ name: 'dns_name', value: { oneofKind: 'text', text: 'example.test' } }],
        }),
      },
      target,
    );
    const initial = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item;
    await page.goto(`${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
    const entry = page.getByRole('button', { name: 'Request account owner action', exact: true });
    await entry.click();
    const dialog = page.getByRole('dialog', { name: 'Request account owner action' });
    await expect(
      dialog.getByText('Recorded in Omloom: example.test', { exact: true }),
    ).toBeVisible();
    async function fill(dns: string) {
      await choose(
        dialog.getByRole('combobox', { name: 'DNS name change', exact: true }),
        'Set requested value',
      );
      await dialog.getByLabel('DNS name requested value', { exact: true }).fill(dns);
      await choose(
        dialog.getByRole('combobox', { name: 'TTL change', exact: true }),
        'Set requested value',
      );
      await dialog.getByLabel('TTL requested value', { exact: true }).fill('0');
      await dialog
        .getByLabel('Valid until', { exact: true })
        .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
    }
    await fill('invalid name');
    await dialog.getByRole('button', { name: 'Save request', exact: true }).click();
    await expect(
      dialog.getByRole('alert').filter({ hasText: 'Review the current fields' }),
    ).toBeVisible();
    // The server names the refused property; only that one is marked.
    const refusedAt = (name: string) =>
      dialog
        .locator('.q-field', { has: page.getByLabel(name, { exact: true }) })
        .getByRole('alert');
    await expect(refusedAt('DNS name requested value')).toContainText('DNS name');
    await expect(refusedAt('TTL requested value')).toHaveCount(0);
    await expect(dialog.getByLabel('DNS name requested value', { exact: true })).toHaveValue(
      'invalid name',
    );
    await expect(dialog.getByLabel('TTL requested value', { exact: true })).toHaveValue('0');
    expect(
      (
        await rpc({
          oneofKind: 'externalAccount',
          externalAccount: m.ExternalAccount.create({ target: account }),
        })
      ).externalAccount.requests,
    ).toHaveLength(0);
    await dialog.getByLabel('DNS name requested value', { exact: true }).fill('example.test');
    const attempts: (string | undefined)[] = [];
    const disconnect = async (route: Route) => {
      const request = sentRequest(route);
      if (
        request.command.oneofKind === 'ownerRequest' &&
        request.command.ownerRequest.action === m.OwnerRequestAction.CREATE
      ) {
        attempts.push(request.command.ownerRequest.retryKey);
        if (attempts.length === 1) {
          await route.abort('failed');
          return;
        }
      }
      await route.continue();
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call', disconnect);
    await dialog.getByRole('button', { name: 'Save request', exact: true }).click();
    await expect(
      dialog.getByRole('button', { name: 'Review current values for this request' }),
    ).toBeVisible();
    await page.reload();
    await entry.click();
    await dialog.getByRole('button', { name: 'Review current values for this request' }).click();
    await fill('example.test');
    await dialog.getByRole('button', { name: 'Save request', exact: true }).press('Enter');
    await expect(dialog.getByRole('status')).toContainText('Request saved');
    expect(attempts).toHaveLength(2);
    expect(attempts[1]).toBe(attempts[0]);
    const state = (
      await rpc({
        oneofKind: 'externalAccount',
        externalAccount: m.ExternalAccount.create({ target: account }),
      })
    ).externalAccount;
    expect(state.requests).toHaveLength(1);
    expect((await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item).toEqual(
      initial,
    );
    await dialog.getByRole('button', { name: 'Return to resource' }).click();
    const { revision } = workspaceClient(url);
    await expect(
      page.getByText(`Current accepted state · revision ${await revision()}`, { exact: true }),
    ).toHaveCount(1);
  });
});

test('owner preparation pages eligible account choices on demand', async ({ page }) => {
  // A resource can have more eligible account bindings than fit in one page.
  await withFieldHost(async (url) => {
    const { m, rpc, target } = await fixture(url);
    for (let index = 0; index < 32; index++) {
      const account = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.PROVIDER_ACCOUNT,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: `Registrar ${index}` } }],
          }),
        })
      ).mutation.targets[0];
      await rpc({
        oneofKind: 'externalAccount',
        externalAccount: m.ExternalAccount.create({
          target: account,
          expected: 1n,
          metadata: {
            issuer: 'registrar.example',
            subject: account.assetId,
            kind: m.ExternalAccountKind.ADMINISTRATION,
            delegation: m.AccountDelegation.OWNER_ONLY,
          },
          add: [{ kind: m.AccountLinkKind.MANAGED_RESOURCE, target }],
        }),
      });
    }
    await page.goto(`${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
    await page.getByRole('button', { name: 'Request account owner action', exact: true }).click();
    const editor = page.getByRole('dialog', { name: 'Request account owner action' });
    const choices = editor.getByRole('listitem');
    await expect(choices).toHaveCount(32);
    await editor.getByRole('button', { name: 'Next choices', exact: true }).click();
    await expect(choices).toHaveCount(1);
    await choices.getByRole('button').click();
    await expect(editor.getByRole('heading', { name: 'TTL', exact: true })).toBeVisible();
  });
});

test('preparation retains selectable properties across bounded pages', async ({ page }) => {
  // The actual browser consumes every continuation at the same inventory revision.
  await withFieldHost(async (url) => {
    const { m, rpc, target } = await fixture(url);
    for (let index = 0; index < 32; index++) {
      await rpc({
        oneofKind: 'definition',
        definition: m.Definition.create({
          name: `Extended property ${index}`,
          kinds: [m.AssetKind.DOMAIN],
        }),
      });
    }
    await page.goto(`${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
    await page.getByRole('button', { name: 'Request account owner action', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Request account owner action' });
    await expect(
      dialog.getByRole('heading', { name: 'Extended property 31', exact: true }),
    ).toBeVisible();
    await expect(dialog.getByRole('heading', { name: 'DNS name', exact: true })).toBeVisible();
    await expect(dialog.getByRole('heading', { level: 4 })).toHaveCount(36);
  });
});

test('temporarily unavailable properties retain user-entered drafts', async ({ page }) => {
  // Only current permitted fields can be submitted after schema changes.
  await withFieldHost(async (url) => {
    const { m, rpc, target } = await fixture(url);
    const definitions = (await rpc({ oneofKind: 'definitions', definitions: {} })).definitions
      .items;
    const ttl = definitions.find((field) => field.name === 'TTL');
    await page.goto(`${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
    await page.getByRole('button', { name: 'Request account owner action', exact: true }).click();
    const editor = page.getByRole('dialog', { name: 'Request account owner action' });
    await choose(
      editor.getByRole('combobox', { name: 'TTL change', exact: true }),
      'Set requested value',
    );
    await editor.getByLabel('TTL requested value', { exact: true }).fill('123');
    await choose(
      editor.getByRole('combobox', { name: 'DNS name change', exact: true }),
      'Set requested value',
    );
    await editor.getByLabel('DNS name requested value', { exact: true }).fill('example.test');
    await editor
      .getByLabel('Valid until', { exact: true })
      .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
    const retired = (
      await rpc({
        oneofKind: 'definition',
        definition: m.Definition.create({ ...ttl, retired: true }),
      })
    ).definitions.items[0];
    await editor.getByRole('button', { name: 'Save request', exact: true }).click();
    await expect(editor.getByRole('alert')).toContainText('Review the current fields');
    await expect(
      editor.getByText('1 requested change is currently unavailable.', { exact: true }),
    ).toBeVisible();
    await expect(editor.getByLabel('TTL requested value', { exact: true })).toHaveCount(0);
    await rpc({
      oneofKind: 'definition',
      definition: m.Definition.create({ ...retired, retired: false }),
    });
    await editor.getByRole('button', { name: 'Save request', exact: true }).click();
    await expect(editor.getByLabel('TTL requested value', { exact: true })).toHaveValue('123');
  });
});

test('owner action cannot open the departing card while detail is loading', async ({ page }) => {
  // Hash navigation leaves the previous card visible until the new detail arrives.
  await withFieldHost(async (url) => {
    const { m, rpc, target } = await fixture(url);
    const other = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DOMAIN,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Unbound domain' } }],
        }),
      })
    ).mutation.targets[0];
    await page.goto(`${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
    const entry = page.getByRole('button', { name: 'Request account owner action', exact: true });
    await expect(entry).toBeEnabled();
    const gate = Promise.withResolvers<void>();
    const ready = Promise.withResolvers<void>();
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (command.oneofKind === 'read' && command.read.target?.assetId === other.assetId) {
        ready.resolve();
        await gate.promise;
      }
      await route.continue();
    });
    try {
      await page.evaluate((item) => {
        location.hash = `/?asset=${item.assetId}&incarnation=${item.incarnation}`;
      }, other);
      await ready.promise;
      await expect(entry).toBeDisabled();
      gate.resolve();
      await expect(
        page.getByRole('heading', { name: 'Unbound domain', exact: true }),
      ).toBeVisible();
      await entry.click();
      await expect(
        page.getByRole('dialog').getByText('No eligible binding is available.', { exact: true }),
      ).toBeVisible();
    } finally {
      gate.resolve();
      await page.unrouteAll({ behavior: 'wait' });
    }
  });
});

test('saving an owner request does not override subsequent navigation', async ({ page }) => {
  // Delay metadata refresh after the real request has committed.
  await withFieldHost(async (url) => {
    const { m, rpc, target } = await fixture(url);
    const other = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DOMAIN,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Unbound domain' } }],
        }),
      })
    ).mutation.targets[0];
    await page.goto(`${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
    await page.getByRole('button', { name: 'Request account owner action', exact: true }).click();
    const editor = page.getByRole('dialog', { name: 'Request account owner action' });
    await choose(
      editor.getByRole('combobox', { name: 'TTL change', exact: true }),
      'Set requested value',
    );
    await editor.getByLabel('TTL requested value', { exact: true }).fill('0');
    await editor
      .getByLabel('Valid until', { exact: true })
      .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
    let created = false;
    const gate = Promise.withResolvers<void>();
    const ready = Promise.withResolvers<void>();
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (
        command.oneofKind === 'ownerRequest' &&
        command.ownerRequest.action === m.OwnerRequestAction.CREATE
      )
        created = true;
      if (created && command.oneofKind === 'definitions') {
        ready.resolve();
        await gate.promise;
      }
      await route.continue();
    });
    try {
      await editor.getByRole('button', { name: 'Save request', exact: true }).click();
      await ready.promise;
      await page.evaluate((item) => {
        location.hash = `/?asset=${item.assetId}&incarnation=${item.incarnation}`;
      }, other);
      await expect(
        page.getByRole('heading', { name: 'Unbound domain', exact: true }),
      ).toBeVisible();
      const finished = page.waitForEvent('requestfinished', {
        predicate: (request) => {
          const body = request.postDataBuffer();
          return (
            !!body &&
            request.url().endsWith('/omloom.workspace.v1.Workspace/Call') &&
            m.Request.fromBinary(body.subarray(5)).command.oneofKind === 'definitions'
          );
        },
      });
      gate.resolve();
      await finished;
      await page.evaluate(
        () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
      );
      await expect(
        page.getByRole('heading', { name: 'Unbound domain', exact: true }),
      ).toBeVisible();
      expect(new URL(page.url()).hash).toContain(other.assetId);
    } finally {
      gate.resolve();
      await page.unrouteAll({ behavior: 'wait' });
    }
  });
});

test('a late owner preparation cannot reopen a departed resource context', async ({ page }) => {
  // Delay the real authorized response, change the selected resource and release it.
  await withFieldHost(async (url) => {
    const { m, rpc, target } = await fixture(url);
    const other = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DOMAIN,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Unbound domain' } }],
        }),
      })
    ).mutation.targets[0];
    const ready = Promise.withResolvers<void>();
    const gate = Promise.withResolvers<void>();
    const delay = async (route: Route) => {
      const request = sentRequest(route);
      if (
        request.command.oneofKind === 'ownerRequest' &&
        request.command.ownerRequest.action === m.OwnerRequestAction.PREPARE &&
        request.command.ownerRequest.target?.assetId === target.assetId
      ) {
        const response = await route.fetch();
        ready.resolve();
        await gate.promise;
        await route.fulfill({ response });
      } else await route.continue();
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call', delay);
    try {
      await page.goto(`${url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
      await page.getByRole('button', { name: 'Request account owner action', exact: true }).click();
      await ready.promise;
      await page.evaluate((item) => {
        location.hash = `/?asset=${item.assetId}&incarnation=${item.incarnation}`;
      }, other);
      await expect(
        page.getByRole('heading', { name: 'Unbound domain', exact: true }),
      ).toBeVisible();
      const completed = page.waitForEvent('requestfinished', {
        predicate: (request) => {
          const body = request.postDataBuffer();
          if (!body || !request.url().endsWith('/omloom.workspace.v1.Workspace/Call')) return false;
          const { command } = m.Request.fromBinary(body.subarray(5));
          return (
            command.oneofKind === 'ownerRequest' &&
            command.ownerRequest.action === m.OwnerRequestAction.PREPARE &&
            command.ownerRequest.target?.assetId === target.assetId
          );
        },
      });
      gate.resolve();
      await completed;
      await page.evaluate(
        () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
      );
      await expect(page.getByRole('dialog')).toHaveCount(0);
      await page.getByRole('button', { name: 'Request account owner action', exact: true }).click();
      await expect(
        page.getByRole('dialog').getByText('No eligible binding is available.', { exact: true }),
      ).toBeVisible();
    } finally {
      gate.resolve();
      await page.unroute('**/omloom.workspace.v1.Workspace/Call', delay);
    }
  });
});
