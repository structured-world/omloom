export default {
  title: 'Ownership & responsibility',
  region: 'Ownership and responsibility',
  hint: 'Assignments are claims and responsibilities. They do not grant access or prove legal ownership.',
  facets: {
    CLAIMED_OWNER: 'Claimed owner',
    OPERATOR: 'Operator',
    BENEFICIARY: 'Beneficiary',
    ACCOUNT_CONTROLLER: 'Account controller',
    CREATOR: 'Creator attribution'
  },
  edit: {
    CLAIMED_OWNER: 'Edit claimed owner',
    OPERATOR: 'Edit operator',
    BENEFICIARY: 'Edit beneficiary',
    ACCOUNT_CONTROLLER: 'Edit account controller',
    CREATOR: 'Edit creator attribution'
  },
  statuses: {
    UNSPECIFIED: 'unspecified',
    EXPLICIT: 'explicit',
    INHERITED: 'inherited',
    UNASSIGNED: 'unassigned',
    UNKNOWN: 'unknown',
    AMBIGUOUS: 'ambiguous',
    SOURCE_UNAVAILABLE: 'source unavailable'
  },
  partyDetail: '{status} · {issuer} / {subject}',
  source: 'Assignment source',
  contact: 'Contact: {contact}',
  restricted: 'Editing a complete assignment requires permission to read its declaration and contact.',
  export: 'Export responsibility',
  import: 'Import responsibility',
  cancel: 'Cancel',
  back: 'Back to edit',
  unavailable: 'The responsibility of this resource is unavailable.',
  editor: {
    mode: 'Assignment',
    modes: {
      EXPLICIT: 'Explicit assignment',
      INHERIT: 'Inherit from a qualified source',
      UNASSIGNED: 'Unassigned, stop inheritance'
    },
    kind: 'Party kind',
    kinds: {
      INDIVIDUAL: 'Individual',
      ORGANIZATION: 'Organization',
      TEAM: 'Team'
    },
    issuer: 'Party namespace',
    subject: 'Party identity',
    name: 'Party label',
    contact: 'Contact route',
    source: 'Inheritance source',
    sourceOption: '{name} · {id}',
    sourceHint: 'Without a choice, the unique qualified component source is used, if present.',
    inheritHint:
      'Selecting a hosting relationship explicitly establishes administrative responsibility. Future VM placement changes will not transfer it.',
    review: 'Review assignment',
    result: 'Review effective result',
    effective: '{facet}: {value}',
    basis: 'Current basis {revision}. Access grants and credentials are unchanged.',
    apply: 'Apply assignment'
  },
  transfer: {
    hint: 'Import explicit declarations for existing resources in this scope. Revisions and field rights are checked again at acceptance. Exports omit hidden source bindings.',
    json: 'Typed JSON import',
    tooLarge: 'The import exceeds 256 KiB.',
    malformed: 'This is not a responsibility export: {reason}',
    review: 'Review import',
    validated: '{count} resources validated. No changes have been saved.',
    apply: 'Apply import'
  }
};
