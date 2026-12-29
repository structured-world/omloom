export default {
  region: 'Shared fact',
  title: 'Apply one value for {field}',
  hint: 'Use a value and basis that apply to every included device. The batch updates accepted facts together.',
  members: 'Included devices',
  unavailableMember: 'Device {number} (unavailable)',
  value: 'New accepted value',
  change: 'Change',
  changes: {
    preserve: 'Choose a change',
    set: 'Set description',
    clear: 'Clear explicitly'
  },
  description: 'Description',
  reviewChange: 'Review shared change',
  reviewCurrent: 'Review current values',
  currentOnly: 'These are the current values. They cannot confirm who made the previous change.',
  review: 'Review {count} included devices',
  unavailableFact: 'Unavailable device fact',
  excluded:
    'This device cannot be changed in this batch. Exclude it explicitly to review a narrower batch.',
  before: 'Before: {value}',
  authority: 'Accepted authority: {source}',
  after: 'After: {value}',
  unknown: 'Unknown',
  apply: 'Apply to reviewed devices',
  back: 'Back to checks',
  errors: {
    facts: 'Current facts are unavailable.',
    result: 'The save result is unavailable.',
    unconfirmed: 'Save not confirmed. Review current values before applying again.'
  }
};
