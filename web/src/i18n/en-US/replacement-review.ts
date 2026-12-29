export default {
  title: 'Replacement evidence and event decision',
  hint: 'Event confidence, endpoint mapping, compatibility and verified service are independent. A decision here neither records installation nor changes wiring.',
  explain: 'Explain current replacement hypothesis',
  saveFirst: 'Save the draft before recording a review decision.',
  strengths: {
    UNSPECIFIED: 'Evidence strength unavailable',
    LIMITED: 'Limited evidence',
    CONTEXTUAL: 'Contextual evidence',
    ESTABLISHED_IDENTITY: 'Established same-part identity'
  },
  rule: 'Rule {rule}. No calibrated probability is available.',
  reason: 'Event decision reason',
  noReason: 'No additional reason',
  confirm: 'Confirm replacement event',
  reject: 'Not a replacement',
  defer: 'Not sure / later',
  judgment: 'Current attributed judgment: {decision}. Correction window ends {until}.',
  outdated: 'Evidence has changed since this judgment.',
  toDecision: 'Continue to event decision',
  toEvidence: 'Back to replacement evidence',
  toJudgment: 'Review event judgment',
  quality: {
    title: 'Local replacement review quality',
    hint: 'Counts cover the selected workspace/source review scope, not just this enclosure. They describe reviewed judgments in the current finite window, not predictor accuracy or recall. Deferred judgments are unlabelled. Unreviewed events and selection bias are not measured. The complete contributing read authorization and selected scope are required, including for an independent auditor.',
    load: 'Load current review counts',
    empty: 'No retained judgments in this contributing scope.',
    next: 'Next review count buckets',
    bucket: '{component} · rule {rule} · evidence class {strength} · {decision} · {reason}: {count} reviewed. Window ends {until}.'
  }
};
