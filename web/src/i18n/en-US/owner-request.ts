export default {
  title: 'Request account owner action',
  account: 'Account: {name}',
  target: 'Managed resource: {name}',
  unnamed: 'Resource',
  choice: '{name} · {id}',
  dnsName: 'DNS name',
  property: 'Requested property',
  chooseAccount: 'Choose account',
  chooseResource: 'Choose managed resource',
  chooseAnotherAccount: 'Choose another account',
  chooseAnotherResource: 'Choose another resource',
  changeAccount: 'Change account',
  changeResource: 'Change resource',
  noChoices: 'No eligible binding is available.',
  firstChoices: 'First choices',
  nextChoices: 'Next choices',
  hint: 'Recorded values are inventory facts. The owner must make and independently verify the external change.',
  unavailableDrafts:
    '{count} requested change is currently unavailable. | {count} requested changes are currently unavailable.',
  notFound:
    'The earlier request was not found. Review the current values to retry the same request reference.',
  noProperties: 'No permitted requestable properties are available.',
  properties: 'Requested properties',
  recorded: 'Recorded in Omloom: {value}',
  unknown: 'Unknown',
  change: '{property} change',
  modes: {
    preserve: 'Do not request',
    set: 'Set requested value',
    clear: 'Clear explicitly'
  },
  value: '{property} requested value',
  deadline: 'Valid until',
  save: 'Save request',
  retryPreparation: 'Retry preparation',
  saved: {
    earlier: 'Earlier request recovered. Your reviewed changes have not been confirmed.',
    reported: 'Request saved. Needs independent verification.',
    approved: 'Request saved. Waiting for the account owner.',
    waiting: 'Request saved. Waiting for independent approval.',
    incomplete: 'Some requested properties are outside your current read permissions.',
    validUntil: 'Valid until {time}',
    continue: 'Continue editing'
  },
  return: 'Return to resource',
  uncertain: {
    checking: 'Checking the previous owner request.',
    check: 'Check saved request',
    retry: 'Retry same request',
    review: 'Review current values for this request'
  },
  pending: {
    title: 'Unconfirmed requests',
    check: 'Check unconfirmed request'
  },
  errors: {
    reference: 'The previous request reference is unavailable.',
    notCleared: 'Could not clear the previous request reference. {reason}',
    otherResource: 'The saved request belongs to a different resource.',
    outcome: 'Request outcome unavailable.',
    unconfirmed:
      '{reason} The previous save is unconfirmed. Check its result again before creating another request for this resource.',
    preparation: 'Request preparation unavailable.',
    tooManyProperties: 'The property continuation exceeds the supported definition count.',
    comparisonChanged: 'The property comparison changed. Prepare it again.',
    review: '{reason} Review the current fields before saving again.'
  }
};
