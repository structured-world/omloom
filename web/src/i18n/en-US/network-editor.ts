export default {
  title: {
    allocate: 'Allocate network resource',
    edit: 'Review network settings',
  },
  hint: 'Address space controls uniqueness. L2 and routing scopes are independent; matching names, CIDRs or VLAN IDs never merge them.',
  container: 'Allocation container',
  within: 'Within {name}',
  name: 'Name',
  optionalName: 'Name (optional)',
  lookup: 'Find scopes and groups',
  find: 'Find matching options',
  more: 'More scope options',
  bounded: 'Showing a bounded selection. Search for a scope or group name to narrow the options.',
  kind: 'Kind',
  kinds: {
    IP_ADDRESS: 'IP address',
    PREFIX: 'Prefix',
    VLAN: 'Scoped VLAN',
    ADDRESS_GROUP: 'Shared address group',
  },
  cidr: 'Address / prefix',
  cidrExample: '192.0.2.1/24 or 2001:db8::1/64',
  vlanId: 'VLAN ID',
  scopes: {
    space: 'Address space',
    link: 'L2 domain',
    routing: 'Routing context',
  },
  createSpace: 'Create address space',
  use: 'Address use',
  uses: {
    EXCLUSIVE: 'Exclusive',
    VRRP: 'Explicit VRRP group',
    ANYCAST: 'Explicit anycast',
  },
  groupMode: 'Group selection',
  groupModes: {
    new: 'Create a named group',
    existing: 'Use an existing group',
  },
  groupName: 'New group name',
  group: 'Shared address group',
  membership:
    'Membership is shared by all addresses of this group. Edits check its independent revision.',
  vrid: 'VRID',
  conversion:
    'Review the conversion: an existing exclusive participant remains the address owner with intended priority 255. No active gateway is inferred.',
  leaving:
    'Leaving the current group keeps its participants and other addresses intact. This address remains allocated.',
  nextAvailable: 'Atomically allocate next available host in the supplied prefix',
  preparation:
    'This step only prepares the allocation. It is committed together with the address mapping after your final review.',
  context: {
    region: 'Reviewed network context',
    hint: 'The edit uses this resource and its previous and proposed network references. Each keeps its own permissions. Your browsing scope stays unchanged.',
    review: 'Review broader network context',
    reviewed: 'Context reviewed. Changing the settings requires a new review.',
  },
  cancel: 'Cancel',
  submit: {
    prepare: 'Review allocation',
    edit: 'Apply reviewed settings',
    allocate: 'Allocate',
  },
  errors: {
    options: 'Scopes and groups are unavailable.',
    incomplete: 'The existing scope reference is incomplete. Reload the resource.',
    unavailable: 'The selected scope is unavailable. Reload or explicitly choose another scope.',
    notLoaded:
      'A selected scope has not loaded. Wait for the options or explicitly choose another scope.',
    review: 'Network context review is unavailable.',
    reviewFirst: 'Review the broader network context before applying these settings.',
  },
};
