export default {
  title: 'Compare identity',
  unknown: 'Unknown',
  back: 'Back',
  reload: 'Reload current comparison',
  compare: {
    host: 'Compare hardware and installed operating systems separately. Different IPs do not prove different machines. Matching identifiers may be cloned, movable or reported by the same underlying source.',
    segment:
      'Equal names, VLAN IDs or CIDRs never establish the same L2 domain. Compare the permitted participants, boundaries and sources before explicitly merging.',
    revision:
      'Current comparison at revision {revision}. This read changes no inventory, grants or connections.',
    evidence: {
      matching:
        'Some identifiers match within the same layer and namespace. This supports review, not automatic merging or authenticated target verification.',
      prefix:
        'Compare the declared CIDR and namespace. Equal address text alone does not establish the same network.',
      none: 'No matching identity claims are available in this comparison. Missing evidence does not establish identity.',
    },
    left: 'First identity',
    right: 'Second identity',
    noEvidence:
      'No identity evidence is available to this view. Do not infer hardware or installation continuity from the name.',
    retry: 'Retry comparison',
    plan: 'Plan identity correction',
  },
  decision: {
    title: 'What do these records represent?',
    hint: 'Identifiers support review; they cannot establish that these records describe the same resource.',
    separate: 'Different or not established: keep separate',
    installations: 'Same hardware, different OS installations',
    duplicate: 'Duplicate records of the same hardware and installation',
    segment: 'Duplicate records of the same L2 segment',
    prefix: 'Duplicate records of the same prefix',
    installationHint:
      'Separate OS installations retain their own services, interfaces and addresses. Duplicate installations require an explicit mapping at each layer.',
    continue: 'Continue',
  },
  mapping: {
    title: 'Choose retained identities and values',
    label: 'Layer mapping {number}',
    retained: 'Retained identity',
    outcome: 'Retire {duplicate}. Retain {retained}.',
    keepAll: 'Keep all retained field values',
    value: 'Value to keep: {field}',
    useRetained: 'Keep retained: {value}',
    useDuplicate: 'Use duplicate: {value}',
    source: 'Source label: {source}',
    sourceHint:
      'Bindings of each source remain independent even with identical labels. A label change applies to all bindings with that label on this subject. Manual or unresolved sources with colliding names require an explicit rename. Import configurations retain their original identity.',
    attachment: 'Confirm physical attachment {kind}: {from} → {to}',
    participation: 'Confirm network participation {kind}: {from} → {to}',
    remove: 'Remove layer mapping',
    authority:
      'Access grants, secrets, account control and operation targets are never transferred. Resolve responsibility, policy, source and external-binding conflicts explicitly.',
    prepare: 'Prepare correction preview',
  },
  layers: {
    title: 'Add an installation or interface mapping',
    hint: 'Start with the hardware pair, then add the OS mapping before choosing its interfaces. Each search reads only direct children of selected layers. Unmapped installations and interfaces remain distinct.',
    layer: 'Layer',
    installation: 'OS installation',
    interface: 'Interface',
    search: 'Find layer resource',
    find: 'Find layer resources',
    empty: 'No resources of this layer.',
    duplicate: 'Use as duplicate',
    retained: 'Use as retained',
    next: 'Next layer results',
    none: 'not chosen',
    chosen: 'Duplicate: {duplicate}. Retained: {retained}.',
    add: 'Add layer mapping',
  },
  review: {
    title: 'Review identity correction',
    exact: 'Exact accepted identities',
    label: 'Final layer review {number}',
    layer: 'Layer {number}',
    retained: '{field}: keep retained value: {value}',
    duplicate: '{field}: use duplicate value: {value}',
    source: 'Source label {before} becomes {after}',
    attachments: 'Confirmed physical attachments: {count}',
    participations: 'Confirmed network participations: {count}',
    commit:
      'No grants or external operations are merged. The selected change commits atomically at revision {revision}.',
    accept: 'Accept identity correction',
  },
  prefix: {
    label: 'Prefix domain changes',
    title: 'Retained prefix before and after',
    fields: {
      cidr: 'CIDR',
      address_space: 'Address space',
      link_scope: 'L2 domain',
      routing_context: 'Routing context',
    },
    before: 'Before: {value}',
    after: 'After: {value}',
    exact: 'Exact reference',
    allocation: {
      moves:
        'Canonical allocation ownership moves from the retiring prefix to the retained prefix.',
      stays: 'Existing canonical allocation ownership stays with the retained prefix.',
      none: 'No canonical allocation is created.',
    },
  },
  relations: {
    title: 'Affected relationships',
    moved: '{kind}: {from} → {to} becomes {newFrom} → {newTo}.',
    removed: '{kind}: {from} → {to} is removed as an internal attachment.',
  },
  receipt: {
    applied: 'Correction applied',
    reversed: 'Correction reversed',
    revision: 'Accepted revision {revision}.',
    undo: 'Reversal is available until {time} if no further mutations have been accepted and permissions remain current. Otherwise review a fresh correction.',
    reverse: 'Reverse this correction',
    close: 'Close',
  },
  errors: {
    comparison: 'Identity comparison is unavailable.',
    layers: 'Layer choices are unavailable.',
    limit: 'A correction supports at most {count} explicit layer mappings.',
    same: 'Choose two different resources.',
    preview: 'Correction preview is unavailable.',
    receipt: 'Correction receipt is unavailable.',
    refused:
      '{reason} Resolve source, parent, responsibility or external-binding conflicts before retrying. No correction was committed.',
  },
};
