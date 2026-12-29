export default {
  title: {
    recreation: 'Record recreation',
    instance: 'Record new instance'
  },
  notEstablished: 'Not established',
  refresh: 'Refresh context',
  recent: {
    title: 'Recent recordings',
    open: 'Open recorded instance'
  },
  context: {
    title: 'Recording context',
    workload: 'Workload',
    runtime: 'Runtime',
    former: 'Former instance'
  },
  choose: {
    workload: 'Choose workload',
    runtime: 'Choose runtime',
    changeRuntime: 'Change runtime',
    find: {
      workload: 'Find workload',
      runtime: 'Find runtime'
    },
    search: 'Search',
    use: 'Use {name}',
    none: 'No permitted matches.',
    more: 'More results',
    cancel: 'Cancel selection'
  },
  instance: {
    title: 'Actual new instance',
    name: 'Name',
    objectId: 'Runtime object ID (optional)',
    created: 'Created at or lifetime evidence (optional)',
    image: 'Image digest (optional)',
    incomplete: 'Incomplete runtime identity can be recorded. A separately entered duplicate may be indistinguishable.',
    retire: 'Record former instance as retired'
  },
  existing: {
    title: 'Existing instance',
    lifecycle: 'Recorded lifecycle: {lifecycle}',
    open: 'Open historical instance',
    use: 'Use this existing instance and retain its recorded fields'
  },
  summary: {
    title: 'Save summary',
    region: 'Recording summary',
    historical: 'Review the matching historical instance before recording a current replacement.',
    bind: 'Bind the reviewed existing instance in {workload} on {runtime}.',
    create: 'Create a new instance in {workload} on {runtime}.',
    retire: 'Record the former instance as retired.',
    keep: 'Leave any former instance unchanged.',
    hint: 'Records inventory only. No container is started, stopped or removed.'
  },
  recorded: 'Instance recorded. Ready for the next instance.',
  cancel: 'Cancel',
  finish: 'Finish',
  next: 'Record and next',
  save: 'Save',
  errors: {
    context: 'Recording context is unavailable.',
    choices: 'Resource choices are unavailable.',
    changed: 'Inventory changed. Review the current context and save again.',
    same: 'This is the former instance’s runtime identity. A restart does not create a new container.',
    historical: 'The matching instance is recorded as retired or disposed. Correct its lifecycle if it is in use.',
    existing: 'This runtime identity is already recorded. Review the existing instance below.',
    selection: 'Select the workload and runtime of the instance.',
    name: 'No recorded instance matches; enter a name for a new instance.',
    result: 'Save result unavailable.',
    interrupted: 'The response was interrupted. Review recent recordings and current inventory.',
    next: 'Instance recorded. {reason}'
  }
};
