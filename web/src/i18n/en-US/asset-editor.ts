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
    keep: 'Keep current value',
    retired: 'Clear retired device role',
    unknown: 'Unknown',
    retiredHint:
      'This retired field can only be cleared. Set virtualization roles on OS installations.',
    hint: 'Requires installed and enabled Hyper-V (Windows) or virtualization components (Linux). Leave unknown when unverified.'
  },
  yes: 'True',
  no: 'False',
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
