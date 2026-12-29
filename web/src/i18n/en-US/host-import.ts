export default {
  title: {
    refresh: 'Refresh host observations',
    import: 'Import host observations'
  },
  hint: {
    refresh: 'Update existing observations for {name} ({id}). Intended fields and other sources stay unchanged. New findings require separate adoption.',
    import: 'Review current facts from an explicitly collected file. Nothing is adopted until you accept the preview. Select required parents with their components.'
  },
  file: 'Host report file',
  existing: 'Existing {id}',
  source: {
    existing: 'Existing source',
    none: 'This package has no qualified source binding here. Match existing resources manually; a missing mapping does not imply new equipment.',
    manual: 'Match this package manually',
    confirm: 'This package describes this host and the selected OS installation',
    name: 'Source name',
    hint: 'Reuse the exact source name for later imports from this configuration. A different name selects a separate source and may propose new resources. It does not rename the existing source.'
  },
  collection: {
    title: '{platform} collection',
    observed: 'Observed {time}. This is the source collection time, not current freshness.',
    coverage: '{module}: {status}',
    identity: 'Names, addresses and process IDs do not establish permanent identity or human ownership. Match an existing resource only after confirming it is the same incarnation.',
    anonymous: 'Permanent installation identity is unavailable. Confirm each selected finding again for this package. Equal configuration or the same filename does not establish continuity.',
    unattributed: 'Unattributed kernel binds (not adopted)',
    unowned: '{protocol} {family} {address}:{port}. Owning service unknown.'
  },
  finding: {
    title: '{kind}: {name}',
    executionHost: 'Execution host',
    excluded: 'Excluded: no permitted existing match in this source. Not adopted by refresh.',
    kind: 'New execution host type',
    kinds: {
      reuse: 'Reuse a reviewed mapping, or choose for new adoption',
      device: 'Physical device',
      virtualMachine: 'Virtual machine'
    },
    kindHint: 'The OS does not prove a physical or virtual host. Existing matches retain their type, accepted name and fields.',
    inside: 'Inside {name}',
    fields: 'Proposed fields ({count})',
    sourceField: 'Source field: {name}',
    match: 'Existing match: {name}',
    newOrMapped: 'New adoption or previously reviewed source mapping',
    find: 'Match existing resource',
    compare: 'Compare possible matches',
    scope: 'Use current device or VM scope',
    clear: 'Clear match',
    leave: 'Leave unresolved',
    adopt: 'Adopt as a new resource',
    adopting: 'Explicit new adoption selected. This does not identify future packages.'
  },
  matching: {
    title: 'Matching existing resources',
    hint: 'Candidates share this subject layer. Cloned or movable identifiers and similar configurations are not proof. Choose a match only after review.',
    search: 'Find existing resource',
    results: 'Possible matches',
    none: 'No comparable candidates in this selection. Missing evidence does not establish a new identity.',
    matches: 'Supporting: {reason}',
    conflicts: 'Difference: {reason}',
    unknowns: 'Unknown: {reason}',
    compare: 'Compare candidate',
    remove: 'Remove from comparison',
    ambiguous: 'Similar machines may remain indistinguishable. Check a rack label or known location; leave unresolved when you cannot establish the match.',
    next: 'Next matches'
  },
  network: {
    title: 'Optional current network observations',
    hint: 'Select the OS installation above before importing these sections. Nothing is selected by default.',
    sockets: 'Binds of selected services',
    routes: 'Local routing table ({count} entries)',
    firewall: 'Application firewall settings and rules ({count} entries)',
    review: 'Review network coverage and configuration',
    route: '{family} {destination} via {gateway} {interface} {flags}',
    rule: '{subject}: {action}'
  },
  review: {
    title: 'Review {count} selected resources',
    source: 'Source: {source}. Only selected current observations change.',
    row: '{diagnostic}: {name}',
    inspect: 'Inspect existing resource',
    previous: 'Previous: {value}.',
    noPrevious: 'No previous claim from this source.',
    observed: 'Observed: {value}'
  },
  back: 'Back',
  cancel: 'Cancel',
  prepare: 'Prepare host preview',
  accept: 'Accept selected observations',
  retry: 'Retry same acceptance',
  errors: {
    file: {
      rejected: 'Choose an .omloom or .bin report within the supported 256 KiB import limit.',
      limit: 'The report exceeds the supported import limits.',
      unsupported: 'Unsupported report version, finding count or observation time.',
      unreadable: 'Choose a native Omloom host report.'
    },
    sources: 'Existing sources are unavailable.',
    custody: 'Existing source custody is unavailable.',
    matches: 'Matching resources are unavailable.',
    candidates: 'Identity candidates are unavailable.',
    scope: 'Select a device or VM scope before matching the execution host.',
    revisions: 'These matches were compared against different inventory revisions. Compare them again before preparing this change.',
    importScope: 'Current import scope is unavailable.',
    preview: 'Import preview unavailable.',
    commit: 'Import did not commit.',
    changed: '{reason} Review the package and selected matches again; your draft is retained.',
    refused: '{reason} Your selections are retained. Prepare a new preview.',
    unknown: '{reason} Outcome unknown. Retry the same acceptance before changing this draft.'
  }
};
