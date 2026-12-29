export default {
  knowledge: 'Knowledge for {title}',
  modes: {
    unspecified: 'Not specified in this requirement',
    unknown: 'Preserve / leave unknown',
    known: 'Known value',
    quantity: 'Quantity or range',
    alternatives: 'Possible / excluded values',
    model: 'Reviewed model reference',
    clear: 'Clear explicitly'
  },
  known: 'Known {title}',
  quantityHint:
    '{unit}; an empty bound is unknown. This records a quantity, never installed components.',
  range: 'Only a range is known',
  minimum: 'Minimum {title}',
  exact: 'Exact {title}',
  maximum: 'Maximum {title}',
  basis: 'Evidence basis for {title}',
  modelIssuer: 'Model issuer',
  modelKey: 'Model key',
  modelBasis: 'Model basis',
  modelHint:
    'A reviewed reference preserves this device. It does not install components, acquire catalog data or grant access.',
  alternativesHint:
    'Possible values concern this axis only. Missing from a top-k list does not mean excluded.',
  confidence: 'Confidence for {title}',
  confidences: {
    none: 'No numeric confidence',
    score: 'Uncalibrated score',
    probability: 'Attributed probability'
  },
  domain: 'Hypothesis domain for {title}',
  exhaustive: 'Complete alternative domain for {title}',
  possible: 'Possible {title} {number}',
  probability: 'Probability percent {number}',
  score: 'Uncalibrated score {number}',
  addPossible: 'Add possible {title}',
  removeCandidate: 'Remove candidate {number}',
  candidate: {
    add: 'Add source reference to candidate {number}',
    title: 'Candidate source reference',
    issuer: 'Candidate issuer {number}',
    key: 'Candidate key {number}',
    basis: 'Candidate basis {number}',
    remove: 'Remove source reference from candidate {number}'
  },
  calibration: 'Calibration basis for {title}',
  residual: 'Unknown probability percent for {title}',
  probabilityHint:
    'Probabilities plus unknown mass must total 100%. A recorded calibration basis is attributed evidence, not certification or permission.',
  excluded: 'Excluded {title} {number}',
  reason: 'Exclusion reason {number}',
  coverage: 'Exclusion coverage {number}',
  addExcluded: 'Add excluded {title}',
  removeExclusion: 'Remove exclusion {number}',
  exclusion: {
    add: 'Add source reference to exclusion {number}',
    title: 'Excluded source reference',
    issuer: 'Excluded issuer {number}',
    key: 'Excluded key {number}',
    basis: 'Excluded basis {number}',
    remove: 'Remove source reference from exclusion {number}'
  },
  required: 'Enter a value.',
  errors: {
    whole: 'Enter nonnegative whole units; use decimal places for scaled measurements.',
    tooLarge: 'The measurement exceeds the supported integer range.',
    bound: 'Enter at least one known bound, with at most six decimal places.',
    wholeBays: 'Bays are counted in whole units.',
    decimal: 'Enter a decimal value from 0 to {max}.',
    bytes: 'Enter at most 160 UTF-8 bytes for each possible or excluded value.',
    known: 'Enter a known value or leave it unknown.',
    count: 'Enter the actual count.'
  }
};
