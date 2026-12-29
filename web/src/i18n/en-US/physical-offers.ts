export default {
  title: 'Offer selected capacity without occupant access',
  hint: 'The recipient can infer availability changes within this exact region. Publishing does not disclose individual equipment, sizes, connections or counts, and grants no reservation or equipment access.',
  active: 'active',
  revoked: 'revoked',
  recipient: 'Recipient: {recipient}',
  profile: 'Profile ID:',
  edit: 'Edit offer: {name}',
  first: 'First offer page',
  next: 'Next offer page',
  editing: 'Edit reviewed disclosure',
  creating: 'Create a region disclosure',
  name: 'Offer name',
  identity: 'Recipient identity',
  identityTooLong: 'Recipient identity must use at most {most} UTF-8 bytes.',
  useEnvelope: 'Use current usable enclosure region',
  origin: '{axis} origin (mm)',
  length: '{axis} length (mm)',
  disclosures: {
    mass: 'Disclose the enclosure mass admission result',
    power: 'Disclose the enclosure power admission result',
    cooling: 'Disclose the enclosure cooling admission result'
  },
  save: 'Save reviewed offer',
  revoke: 'Revoke this offer',
  another: 'New offer',
  saved: 'Profile saved. No capacity is reserved.',
  stopped: 'Profile revoked. New availability disclosure is stopped.',
  errors: {
    unavailable: 'Availability profiles are unavailable.',
    geometry: 'Usable enclosure geometry is unknown.',
    incomplete: 'The saved profile response is incomplete. Reload before editing.',
    refresh: 'The saved profile list could not be refreshed: {reason}'
  }
};
