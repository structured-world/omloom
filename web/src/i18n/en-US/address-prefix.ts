export default {
  region: 'Prefix knowledge',
  relationship: 'Prefix relationship',
  modes: {
    preserve: 'Keep the current relationship',
    new: 'New prefix, namespace unknown',
    existing: 'Choose an existing prefix',
    remove: 'Remove the relationship only',
    none: 'Record the address only',
  },
  noMask: 'Without a mask, only the address will be recorded.',
  name: 'Prefix name (optional)',
  newHint:
    'A new prefix and this address will be saved together. No namespace, interface or allocation is inferred.',
  existingHint:
    'Choose explicitly across permitted prefixes. Equal address text does not establish network identity.',
  find: 'Find a prefix',
  search: 'Find prefixes',
  existing: 'Existing prefix',
  noNamespace: 'Namespace not shown',
  more: 'More prefixes',
  unavailable: 'Prefixes are unavailable',
  narrow: 'Narrow the search to find another prefix. The current selection is preserved.',
  required: 'Select an existing prefix',
};
