export default {
  region: 'Current network topology',
  map: {
    title: 'Known network',
    hint: 'Recorded relationships on this page. Missing links do not establish isolation or reachability.'
  },
  neighborhood: {
    title: 'Recorded neighborhood',
    hint: 'Recorded relationships around the selected object. Expand to load more permitted context.',
    resources: 'Neighborhood resources',
    loading: 'Loading recorded connections…',
    refresh: 'Refresh neighborhood',
    start: 'Start from root',
    close: 'Return to network'
  },
  tools: {
    fit: 'Fit',
    zoomOut: 'Zoom out',
    zoomIn: 'Zoom in',
    arrange: 'Arrange',
    arranged: 'Done arranging',
    reset: 'Reset positions',
    hint: 'Drag a card or use its arrow keys. Save view to keep these positions.'
  },
  expansion: {
    subject: 'Expansion subject',
    relation: 'Relationship type',
    allRelations: 'All recorded types',
    direction: 'Relationship direction',
    directions: {
      BOTH: 'Both',
      OUTGOING: 'Outgoing',
      INCOMING: 'Incoming'
    },
    expand: 'Expand',
    collapse: 'Collapse',
    more: 'Load more connections'
  },
  filters: {
    title: 'Active relationship filters',
    all: 'All types',
    directions: {
      BOTH: 'both',
      OUTGOING: 'outgoing',
      INCOMING: 'incoming'
    },
    clear: '{name} · {kinds} · {direction} · Clear filter'
  },
  cable: {
    title: 'Cable ends',
    none: 'Far ends are not recorded.',
    loose: 'Loose end',
    connected: 'Recorded attachment',
    unknown: 'Unknown or unavailable endpoint',
    more: 'More named ends in resource details'
  },
  boundary: {
    title: 'Outside selected scope',
    open: 'Open {name} in its context'
  },
  diagram: 'Scrollable network diagram',
  card: '{name}, {kind}',
  links: {
    neighborhood: 'Recorded neighborhood links',
    page: 'Recorded links on this page',
    more: 'More recorded links are available in resource details.',
    caption: '{from} · {relation} · {to}',
    duplicate: '{caption} (record {position} of {count})',
    show: 'Show on map · {caption}',
    chosen: 'Selected · {caption}',
    selected: 'Selected link: {caption}',
    showEnd: 'Show {name}',
    clear: 'Clear highlight',
    gone: 'This link is no longer shown in this view.'
  },
  errors: {
    unavailable: 'Neighborhood unavailable.',
    changed: 'Inventory changed. Refresh the neighborhood.',
    restore: 'Inventory changed. Refresh neighborhood to restore the previous expansions.',
    expansions: 'Collapse an expansion before opening another.',
    limit: 'Neighborhood limit reached. Collapse an expansion or choose a narrower relationship type.'
  }
};
