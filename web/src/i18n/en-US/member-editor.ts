export default {
  assignment: {
    title: 'Assign address participant',
    review: 'Review participant assignment',
    confirm: 'Assign participant'
  },
  removal: {
    title: 'Remove address participant',
    hint: 'Review the allocation, its group and the selected interface before removing this participant. The allocation and interface remain in inventory.',
    review: 'Review participant removal',
    confirm: 'Remove participant'
  },
  hint: 'An assignment does not claim a live interface, elected gateway or reachability.',
  groupHint: 'This changes the shared group for all its addresses.',
  withinSelection: 'Finding interfaces within the enclosing selection.',
  acrossInventory: 'Finding interfaces across permitted inventory.',
  widen: 'Choose across permitted inventory',
  search: 'Find interface',
  find: 'Find interfaces',
  interface: 'Interface',
  none: 'No matching interfaces here.',
  next: 'Next interfaces',
  priority: 'Intended priority',
  context: {
    region: 'Reviewed participant context',
    hint: 'This assignment uses only the selected allocation, its shared group and this interface. Each keeps its own permissions; browsing scope stays unchanged.'
  },
  errors: {
    choose: 'Choose an interface before reviewing the assignment.',
    priority: 'Enter a whole number from 1 to {most}.',
    interface: 'The participant interface is unavailable.',
    interfaces: 'Interfaces are unavailable.',
    review: 'Participant context review is unavailable.'
  },
  cancel: 'Cancel'
};
