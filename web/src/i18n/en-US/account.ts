export default {
  title: 'External account',
  unavailable: 'This account is unavailable.',
  close: 'Cancel',
  back: 'Back',
  facts: {
    issuer: 'Provider namespace',
    subject: 'Provider identity',
    kind: 'Account kind',
    login: 'Login label',
    sender: 'Sender constraint'
  },
  kinds: {
    UNSPECIFIED: 'unspecified',
    ADMINISTRATION: 'Human administration account',
    PROGRAMMATIC: 'Programmatic service account'
  },
  delegationNotes: {
    UNSPECIFIED: 'Provider delegation capability is unknown.',
    OWNER_ONLY: 'Account owner action required. Company approval cannot give access to this personal provider account.',
    SCOPED: 'Scoped delegation is recorded. Actual use still requires a qualified provider connection and current authority.'
  },
  recovery: 'Provider recovery / transfer route: {route}',
  metadataRestricted:
    'Replacing metadata requires permission to read and edit every metadata field. Bindings are edited separately.',
  share: 'Share account view',
  metadata: {
    edit: 'Edit account metadata',
    title: 'Account metadata',
    hint: 'Record only this selected account. Do not enter passwords, tokens or recovery answers.',
    issuer: 'Provider namespace',
    subject: 'Provider account identity',
    kind: 'Account kind',
    delegation: 'Provider delegation',
    delegations: {
      UNSPECIFIED: 'Unknown',
      OWNER_ONLY: 'Owner action only',
      SCOPED: 'Scoped delegation supported'
    },
    login: 'Login label',
    sender: 'Sender constraint',
    credentialBinding: 'Credential binding UUID',
    recoveryRoute: 'Provider recovery route',
    save: 'Save account metadata'
  },
  bindings: {
    title: 'Selected bindings',
    none: 'No bindings are visible in this context. This does not prove the account has no other resources.',
    add: 'Bind selected resource',
    remove: 'Remove binding',
    hint: 'Select an existing permitted resource, then review both endpoints in a broader relationship context. This reference changes no ownership or grants.',
    search: 'Find resource',
    searchLength: 'Enter at least {least} characters.',
    find: 'Find resources',
    noMatches: 'No permitted resource matches this search.',
    match: '{name} · {kind}',
    role: 'Binding role',
    roles: {
      UNSPECIFIED: 'Unspecified role',
      MANAGED_RESOURCE: 'Managed resource',
      SERVICE: 'Owning service',
      ENDPOINT: 'Service endpoint',
      CONSUMER: 'Consumer workload'
    },
    review: 'Review binding',
    reviewTitle: 'Review account binding',
    context: 'Selected relationship context',
    pair: '{account} → {resource}',
    adding: '{role} · Add binding',
    removing: '{role} · Remove binding',
    reviewHint:
      'Only this selected pair is changed. Each endpoint still requires current permission. Ownership and access grants are unchanged.',
    save: 'Save binding',
    confirmRemoval: 'Confirm removal'
  },
  capabilities: {
    title: 'Independent capabilities',
    hint: 'These are separate host decisions. This inventory card neither fetches credentials nor enables provider or vault effects.',
    authorized: 'Authorized in this context',
    unauthorized: 'Not authorized in this context',
    names: {
      SHARE_REFERENCE: 'Share inventory reference',
      WORKLOAD_USE: 'Use credential in a workload',
      REVEAL_SECRET: 'Reveal credential to a person',
      ROTATE: 'Rotate or reset',
      DELEGATE: 'Delegate access',
      REQUEST_CHANGE: 'Request a change',
      APPROVE_CHANGE: 'Approve a change',
      EXECUTE_CHANGE: 'Perform an owner action'
    }
  },
  requests: {
    title: 'Owner requests',
    hint: 'An unavailable owner leaves the request unresolved. Owner reports require independent provider verification.',
    prepare: 'Request owner action',
    other: 'Other manual owner action',
    entry: '{resource} · {state}',
    states: {
      BLOCKED: 'Waiting for owner action',
      NEEDS_ATTENTION: 'Needs independent verification',
      other: 'Current request'
    },
    next: 'Next requests'
  },
  manualRequest: {
    exact: 'Exact proposed change',
    target: 'Managed resource',
    change: 'Requested action',
    changeFormat: 'Use letters, digits, dots, hyphens and underscores.',
    field: 'Proposed field',
    value: 'Proposed value',
    deadline: 'Request deadline',
    future: 'Choose a time in the future.',
    hint: 'The exact target, change and revisions are retained as a durable request. No external action is dispatched.',
    save: 'Save owner request',
    retry: 'Retry same request'
  },
  request: {
    title: 'Owner action request',
    summary: '{change} · {resource}',
    propertyChange: 'Requested property change',
    dnsName: 'DNS name',
    refresh: 'Refresh account',
    basis: 'Target basis: {revision}',
    validUntil: 'Valid until {time}',
    incomplete: 'Some proposed fields are not disclosable. This projection cannot approve the full change.',
    reported: 'Owner-reported result. Independent provider verification is still required.',
    approved: 'Approved; waiting for the account owner.',
    waiting: 'Waiting for independent approval.',
    approve: 'Approve requested change',
    outcome: 'Owner-reported outcome',
    outcomes: {
      UNKNOWN: 'Unknown',
      CONFIRMED: 'Confirmed',
      CONFIRMED_NO_EFFECT: 'Confirmed without effect'
    },
    report: 'Record owner report'
  }
};
