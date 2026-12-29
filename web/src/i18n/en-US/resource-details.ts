export default {
  label: 'Resource details',
  backToParent: 'Back to parent',
  backToInventory: 'Back to inventory',
  scope: 'Use as scope',
  edit: 'Edit resource',
  close: 'Close resource details',
  identity: 'Stable identity',
  incarnation: 'Incarnation',
  revision: 'Accepted revision',
  explore: 'Explore recorded connections',
  stale: 'Showing the previous resource read. Refresh before relying on these details.',
  resolveAddress: 'Resolve address in broader scope',
  loadObservations: 'Load observation package',
  changeHypervisor: 'Change hypervisor after migration',
  ownerAction: 'Request account owner action',
  recordRecreation: 'Record recreation',
  recordInstance: 'Record new instance',
  recorded: 'Instance recorded.',
  openRecorded: 'Open recorded instance',
  local: {
    label: 'Local resources',
    perspective: 'Resource perspective',
    create: '+ Create resource',
    allocate: 'Allocate IP / prefix',
    next: 'Next local resources'
  },
  address: {
    prefix: 'Prefix details',
    allocation: 'Address allocation',
    review: 'Review network settings',
    assign: 'Assign participant',
    group: 'Shared group:',
    restricted: 'Participant coverage is restricted. Missing participants do not prove the allocation is free.',
    interface: 'Interface {id}',
    priority: 'Intended priority {priority}',
    remove: 'Remove participant'
  },
  candidates: {
    label: 'Identity candidates',
    find: 'Find possible duplicates in enclosing selection',
    checking: 'Checking indexed source claims…',
    none: 'No comparable candidates are available in this selection. Missing evidence does not prove that there are no duplicates.',
    compare: 'Compare with candidate',
    unavailable: 'Candidate search is unavailable.'
  },
  network: {
    bounded: 'Showing one bounded evidence page. Observation counts and filters apply to this page.',
    first: 'First evidence page',
    next: 'Next evidence page'
  },
  relations: {
    title: 'Typed relationships',
    connect: 'Connections in broader scope',
    none: 'No relationships visible in this scope. This does not establish absence outside it.',
    remove: 'Remove relationship',
    next: 'Next relationships'
  },
  evidence: {
    observed: 'Observed evidence',
    imported: 'Import proposals',
    source: 'Source {id}',
    none: 'No visible current evidence. Accepted values are not observations.',
    noneBesideNetwork: 'No additional visible field evidence.'
  },
  addresses: {
    title: 'Current interface addresses',
    unresolved: 'The source attribution is unresolved. These facts keep their original dates and are not assigned to a new collector.',
    complete: '{source}. Latest collection: {time}. Complete selected source scope.',
    partial: '{source}. Latest collection: {time}. Partial refresh; omitted facts preserve their earlier dates.',
    observed: '{stability} · {state} · Observed {time}',
    undated: '{stability} · {state} · Observation time unavailable in the partial collection.',
    none: 'No retained addresses in the supplied source scope. Temporary addresses are not retained.'
  }
};
