export default {
  region: 'Recorded power paths',
  compare: 'Compare recorded power paths',
  configure: 'Configure a power path postcondition',
  hint: 'Compare recorded upstream dependencies of two inputs. A known shared dependency needs no terminal boundary. This check does not certify live supply, surviving capacity or electrical safety.',
  feed: 'Input feed {number}',
  input: 'Input {letter}',
  changeInput: 'Change input {letter}',
  resource: 'Resource {id}',
  unknownInput: 'Unknown input',
  boundaries: {
    region: 'Terminal power boundaries',
    title: 'Where the check ends',
    hint: 'To establish separation, select the terminal sources and record complete upstream paths.',
    add: 'Add terminal boundary',
    remove: 'Remove boundary',
    choose: 'Choose terminal boundaries'
  },
  check: 'Check power path separation',
  use: 'Use power path postcondition',
  result: {
    region: 'Power path result',
    separate: 'Recorded paths are separate up to these boundaries',
    shared: 'Both inputs depend on {name}',
    open: 'Power path separation is not established',
    explained: '{explanation} · Inventory revision {revision}',
    path: 'Input {letter} path',
    sharedDependency: 'Shared dependency',
    unknown: 'Further evidence is unknown',
    representative: 'Representative paths. The check evaluated all required branches.',
    correct: 'Correct recorded facts',
    transient: 'This transient assessment grants no authority and confirms no live connectivity.'
  },
  reasons: {
    missing: 'The recorded upstream source list is incomplete. Correct the missing facts and check again.',
    scopeMismatch: 'A terminal boundary is missing or cuts a recorded upstream dependency.',
    cycle: 'A recorded supply dependency returns to an earlier node. Separation cannot be established.',
    restricted: 'Some required evidence is unavailable in this access context.',
    unsupported: 'The recorded path contains an unsupported resource kind.',
    incomplete: 'The bounded comparison could not evaluate all required branches. Narrow the question.',
    sameInput: 'The same exact input was selected twice.',
    mismatch: 'Both inputs reach the same recorded dependency.',
    match: 'All required recorded branches were evaluated within the selected terminal boundaries.',
    other: 'The available evidence does not establish separation.'
  },
  errors: {
    result: 'Power path result unavailable.',
    changed: 'Inventory changed. Check the recorded paths again.',
    choices: 'Recorded input choices unavailable.'
  }
};
