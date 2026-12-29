/** How recorded values read, wherever they are shown. */
export default {
  cleared: '(cleared)',
  empty: '(empty)',
  unknownNumber: 'unknown ({value})',
  unavailable: 'Unavailable',
  integerRequired: 'Enter an integer explicitly. Empty input is not zero.',
  integerRange: 'Enter an integer within the signed 64-bit range.',
  flagRequired: 'Select true or false explicitly.',
  /** Equipment facts, as they read inside a sentence. */
  facts: {
    manufacturer: 'manufacturer',
    family: 'family',
    generation: 'generation',
    model: 'model',
    variant: 'variant',
    drive_bays: 'drive bays',
    drive_bus: 'drive bus',
    height: 'height',
    width: 'width',
    depth: 'depth',
    weight: 'weight',
    power_rating: 'power rating'
  },
  claim: {
    withBasis: '{value} · Basis: {basis}',
    unresolved: 'Unresolved',
    bays: 'bays',
    atLeast: 'At least {lower} {unit}; upper bound unknown',
    atLeastBays: 'At least {lower} bays; total unknown',
    atMost: 'At most {upper} {unit}; lower bound unknown',
    exact: 'Known: {lower} {unit}',
    range: 'Known range: {lower}–{upper} {unit}',
    reference: 'issuer: {issuer}; key: {key}; basis: {basis}',
    knownReference: 'Known reference: {reference}',
    probability: '{value} (attributed probability {percent}%)',
    score: '{value} (uncalibrated score {score})',
    excludedValue: '{value}, because {reason}; coverage: {coverage}',
    possible: 'Possible: {values}',
    excluded: 'Excluded: {values}',
    complete: 'Declared complete domain',
    incomplete: 'Incomplete alternatives; other {fact} values remain unknown',
    residual: 'Unknown probability: {percent}%',
    domain: 'Domain: {domain}',
    calibration: 'Attributed calibration: {basis}',
    conflict: 'Conflicting claims require review'
  }
};
