export default {
  title: 'Local network observations',
  unresolved: 'The source attribution is unresolved. Original observation dates are preserved.',
  coverage:
    '{source} · Latest collection {time}. Each fact keeps its own observation date. Dated source evidence, not live reachability.',
  sections: {
    endpoints: 'Endpoints ({count})',
    routes: 'Routes ({count})',
    firewall: 'Firewall ({count})'
  },
  filter: 'Filter observations',
  filterHint: 'Service, address, interface or application',
  endpoints: {
    omitted: 'Host-local and temporary binds are omitted. Temporary addresses are never retained.',
    meaning:
      'TCP LISTEN and unconnected UDP binds. UDP does not prove a server role. Effective firewall decision: unknown.'
  },
  routes: {
    meaning: '{coverage}. Source notation is preserved. VPN routes do not establish ownership or upstream topology.',
    linkLayer: '{destination} · link-layer / local host'
  },
  firewall: {
    application: 'Application firewall: {enabled}. Block all: {blockAll}.',
    signed: 'Allow built-in signed apps: {builtin}. Allow downloaded signed apps: {downloaded}.',
    policy: 'Application policy: {coverage}',
    packetFilter: 'Packet filter: {coverage}. Effective per-port decision: unknown.',
    meaning: 'An app allowance is not a packet verdict. Rules are not matched to processes by basename.',
    enabled: 'Enabled · Observed {time}',
    disabled: 'Disabled · Observed {time}',
    unknown: 'Unknown'
  },
  columns: {
    service: 'Service',
    transport: 'Transport / family',
    bind: 'Local bind',
    destination: 'Destination',
    gateway: 'Gateway',
    interface: 'Interface',
    flags: 'Source flags / family',
    subject: 'Application identity reported by source',
    action: 'Action',
    observed: 'Observed'
  },
  bind: '{address} · {scope}',
  everyAddress: 'all interfaces in this family',
  addressScope: '{stability} · {state}',
  stability: {
    UNSPECIFIED: 'unspecified',
    STABLE: 'stable',
    TEMPORARY: 'temporary'
  },
  state: {
    UNSPECIFIED: 'unspecified',
    PREFERRED: 'preferred',
    DEPRECATED: 'deprecated'
  },
  empty: 'No matching rows in the supplied evidence. Check source coverage before interpreting absence.',
  range: '{first} to {last} of {total} matching observations'
};
