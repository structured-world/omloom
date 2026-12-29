export default {
  title: 'Record VM placement',
  hint: 'Record a migration already completed elsewhere. This does not move the VM on a hypervisor or change its IP addresses.',
  refresh: 'Refresh placement',
  guest: 'VM to relocate',
  currentHost: 'Current host: {name}',
  current: 'Current host',
  none: 'No accepted placement',
  drag: 'Drag this VM onto a destination, or use its Choose button.',
  search: 'Find hypervisor',
  find: 'Search',
  offered: 'Only enabled hypervisors in the selected enclosing context are offered.',
  destinations: 'Destination hypervisors',
  destination: 'Destination {name}',
  choose: 'Choose {name}',
  empty: 'No eligible hypervisors are visible in this selection.',
  next: 'Next hypervisors',
  widen: 'Choose from all permitted infrastructure',
  from: 'From',
  to: 'To',
  kept: 'Keep this VM, its OS installations, interfaces, services and current addresses. Existing grants and direct ownership do not change.',
  inheritance: {
    region: 'Inheritance requiring review',
    title: 'Review inheritance after this move',
    hint: 'These explicit old-placement bindings will become unavailable. The new host does not become their administrative source.'
  },
  notInferred:
    'Service binds, routes, network and storage membership are not inferred from the new host. Any new IPs require their own current observation.',
  back: 'Back to destinations',
  refreshReview: 'Refresh review',
  save: 'Record and view VM',
  errors: {
    review: 'Placement review is unavailable.',
    candidates: 'Hypervisor selection is unavailable.',
    refused: 'Placement was not accepted.'
  }
};
