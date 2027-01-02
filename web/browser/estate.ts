import type { AssetKind, AssetRef } from './messages.ts';
import { textField, workspaceClient } from './workspace-client.ts';

/**
 * A virtual machine that shares its name with its address and its installation, and a network
 * name that stands for a segment and a prefix. One address is used in two address spaces.
 */
export async function estate(url: string) {
  const client = workspaceClient(url);
  const { m, rpc, create } = client;
  const write = async (
    kind: AssetKind,
    name: string,
    fields: Record<string, string>,
    parent?: AssetRef,
  ) => {
    const changes = Object.entries({ name, ...fields }).map(([field, text]) =>
      textField(field, text),
    );
    const message = m.Write.create({ kind, ...(parent && { parent }), changes });
    return (await rpc({ oneofKind: 'write', write: message }, parent)).mutation.targets[0];
  };
  const numbered = async (kind: AssetKind, name: string, cidr: string, addressSpace: AssetRef) => {
    const network = m.Network.create({
      kind,
      name,
      cidr,
      addressSpace,
      sharing: m.SharedUse.EXCLUSIVE,
    });
    return (await rpc({ oneofKind: 'network', network })).mutation.targets[0];
  };
  const rack = await create(m.AssetKind.RACK, 'R07');
  const host = await create(m.AssetKind.DEVICE, 'esx-01', rack);
  const hypervisor = await write(
    m.AssetKind.SOFTWARE_INSTALLATION,
    'esxi-01',
    { virtualization_role: 'VIRTUALIZATION_ROLE_HYPERVISOR' },
    host,
  );
  const machine = await create(m.AssetKind.VIRTUAL_MACHINE, 'vm-api');
  await rpc({
    oneofKind: 'relation',
    relation: m.Relationship.create({
      relation: { from: machine, to: hypervisor, kind: m.RelationKind.RUNS_ON },
    }),
  });
  const system = await write(
    m.AssetKind.SOFTWARE_INSTALLATION,
    'vm-api',
    { description: 'Debian' },
    machine,
  );
  const spaces = {
    production: await create(m.AssetKind.ADDRESS_SPACE, 'Production'),
    laboratory: await create(m.AssetKind.ADDRESS_SPACE, 'Laboratory'),
  };
  const segment = await create(m.AssetKind.L2_DOMAIN, 'Applications');
  const prefix = await numbered(
    m.AssetKind.PREFIX,
    'Applications',
    '198.51.100.0/24',
    spaces.production,
  );
  const address = await numbered(
    m.AssetKind.IP_ADDRESS,
    'vm-api',
    '198.51.100.21/24',
    spaces.production,
  );
  await numbered(m.AssetKind.IP_ADDRESS, 'bench', '198.51.100.21/24', spaces.laboratory);
  await rpc({ oneofKind: 'address', address: m.Address.create({ address: '203.0.113.77' }) });
  return {
    ...client,
    numbered,
    rack,
    host,
    hypervisor,
    machine,
    system,
    spaces,
    segment,
    prefix,
    address,
  };
}
