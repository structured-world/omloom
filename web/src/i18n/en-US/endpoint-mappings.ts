export default {
  title: 'Review endpoint correspondence ({count})',
  hint: 'Accepting the component replacement does not accept a port pair. A correspondence retains intent only. Cable attachment, compatibility, configuration and service verification require their own steps and evidence. Ports not reviewed here remain unmapped.',
  coverage: {
    region: 'Previous endpoint coverage',
    loading: 'Loading this page of previous ports…',
    unavailable: 'Previous ports are unavailable.',
    total: '{count} authorized direct ports. This is not coverage of hidden hardware.',
    unmapped: 'Unmapped / not reviewed',
    channels: '{count} channel decisions; other channels remain unqualified',
    first: 'First previous-port page',
    next: 'Next previous-port page'
  },
  decision: {
    title: 'One endpoint decision',
    previousPort: 'Previous component port',
    previousChannel: 'Previous channel, if selected',
    incomingPort: 'Incoming component port',
    incomingChannel: 'Incoming channel, if selected',
    entirePort: 'Entire port',
    field: 'Endpoint decision',
    unresolved: 'Leave unresolved',
    accepted: 'Accept this correspondence',
    rejected: 'Reject this pair',
    apply: 'Apply endpoint decision to draft'
  },
  errors: {
    previous: 'Choose a port belonging to the previous component.',
    incoming: 'Choose the proposed incoming port before accepting or rejecting the pair.',
    channel: 'Use an explicit channel from 1 to {max} or leave the entire port selected.',
    limit: 'One plan supports at most 64 endpoint decisions.',
    mixed: 'Choose either the entire previous port or its individual channels.',
    allocated: 'This destination is already allocated. Breakout requires separately identified channels.'
  },
  pair: '{previous} → {incoming} · {decision}',
  onChannel: '{name} channel {channel}',
  nameUnavailable: 'Port name unavailable',
  unmapped: 'Unmapped',
  remove: 'Remove decision',
  removeNumbered: 'Remove endpoint decision {number}',
  previousPage: 'Previous endpoint decisions',
  nextPage: 'Next endpoint decisions'
};
