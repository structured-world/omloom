export default {
  form: 'Resource editor',
  titles: {
    receipt: 'Create received device',
    focused: 'Clarify recorded fact',
    edit: 'Edit resource',
    address: 'Record known address',
    create: 'Create resource'
  },
  checkingActions: 'Checking available actions…',
  accepted: 'This action changes accepted inventory in the selected context.',
  addressHint:
    'Record what you know. Network, VRF and mask may remain unknown. This does not reserve an address.',
  kind: 'Resource kind',
  noAction: 'No available action in this context',
  hypervisorKind: 'Hypervisor (OS installation)',
  parent: 'Create inside',
  parentRequired: 'Choose the actual parent',
  placementChecking: 'Checking placement permissions…',
  proxmoxDefaults: 'Use Proxmox VE defaults',
  equipment: 'Equipment knowledge',
  equipmentHint:
    "Record only what is known. Manufacturer, generation and model are separate facts. Refinement keeps this device's identity.",
  addFact: 'Add equipment fact',
  addSelectedFact: 'Add selected fact',
  moreDetails: 'More known details',
  hideDetails: 'Hide additional facts',
  change: '{field} change',
  modes: {
    preserve: 'Preserve',
    unknown: 'Leave unknown',
    set: 'Set',
    clear: 'Clear explicitly'
  },
  role: {
    enabled: 'Installed and enabled',
    disabled: 'Not installed or disabled',
    keep: 'Keep current value',
    retired: 'Clear retired device role',
    unknown: 'Unknown',
    retiredHint:
      'This retired field can only be cleared. Set virtualization roles on OS installations.',
    hint: 'Requires installed and enabled Hyper-V (Windows) or virtualization components (Linux). Leave unknown when unverified.'
  },
  yes: 'True',
  no: 'False',
  unknown: 'Unknown',
  question: '{question}. This is the question, not the value to record.',
  uncertain:
    'The write outcome is unknown. Reading the current fact does not establish whether this attempt saved it. No write is retried automatically.',
  fact: {
    review: 'Review fact change',
    device: 'Device',
    recorded: 'Currently recorded {field}: {value}',
    changed: 'Currently recorded {field}: {value} → {next}'
  },
  context: {
    editing: 'Editing {name}',
    hypervisor: 'Hypervisor: {name}',
    server: 'Server: {name}',
    inside: 'Inside {name}'
  },
  containerHint:
    'Container IDs belong to an actual runtime. Link that runtime in a broader scope; a replacement gets a new container identity.',
  workloadHint:
    'Keep selected launch references if known. Compose labels identify grouping, not a verified owner or the original launch command.',
  ownershipHint:
    "Review ownership in the new resource's responsibility card. Owned-component links can supply inheritance; catalog and runtime placement do not assign a workload's owner.",
  review: {
    title: 'Review known address',
    address: 'Address',
    mask: 'Assignment mask',
    zone: 'Local IPv6 zone',
    newPrefix: 'New prefix, namespace unknown',
    prefix: 'Selected prefix',
    relationship: 'Prefix relationship',
    removeRelationship: 'Remove the relationship only',
    noEffect: 'No allocation, interface assignment, route or provider effect is implied.',
    broadcastCleared: 'The recorded endpoint broadcast will be cleared.',
    prefixRemains: 'The prefix relationship will be removed; the prefix remains.',
    prefixReference: 'Selected prefix reference: {id}/{incarnation}',
    prefixName: 'New prefix name: {name}',
    calculated:
      'Calculated subnet broadcast: {broadcast}. This is a display calculation, not a recorded endpoint setting.',
    ipv6: 'IPv6 has no broadcast address.',
    pointToPoint: 'This mask has no directed broadcast. A /31 may describe a point-to-point link.'
  },
  errors: {
    creation: 'Inventory creation could not be prepared.',
    receipt: 'Device creation is not permitted in this inventory context.',
    placement: 'Placement cannot be prepared',
    placementDenied:
      'You cannot create this resource at the selected placement. Choose another placement.',
    tooManyAddresses:
      'Keep at most 16 addresses in this creation. Existing input was preserved.',
    oneFact: 'Choose one accepted device fact.',
    context: 'Creation context is unavailable',
    factDenied: 'This fact is no longer available for editing.',
    factUnread: 'The current fact could not be read.',
    response: 'Unexpected resource response',
    choice: 'Choose a resource and its actual parent',
    equipment: 'Correct the equipment input before saving.',
    unreviewed: 'Read and review the current fact before another save.',
    placementUnchosen:
      'Choose a listed placement or clear the search to leave it unknown',
    receiptContext: 'Choose the permitted unplaced device context.',
    vlanWithoutAddress: 'Enter an IP address when specifying a VLAN tag',
    addressFormat: 'Enter a valid IP address and optional prefix length',
    addressContext: 'The current address context is unavailable',
    addressReview: 'Address review is unavailable'
  },
  required: 'Enter a value.',
  choiceRequired: 'Choose a value.',
  cancel: 'Cancel',
  backToInput: 'Back to input',
  readCurrent: 'Read and review current fact',
  recheck: 'Recheck without saving',
  recordNext: 'Record and next',
  submit: {
    preparing: 'Preparing review…',
    saving: 'Saving…',
    receipt: 'Record received device',
    next: 'Save and next',
    recheck: 'Save and recheck',
    saveAddress: 'Save known address',
    reviewAddress: 'Review known address',
    resource: 'Save resource'
  },
  addresses: {
    region: 'Initial IP addresses',
    title: 'IP addresses',
    add: 'Add IP address',
    address: 'IP address {number}',
    addressPlaceholder: 'IPv4 or IPv6, optional /prefix',
    vlan: 'VLAN tag {number}',
    unknown: 'Unknown',
    remove: 'Remove IP address {number}',
    interface: 'Interface: {name}',
    hint: 'Optional IP addresses with local VLAN tags. A VLAN tag requires an IP address; these facts do not assign an interface, network or VRF.'
  }
};
