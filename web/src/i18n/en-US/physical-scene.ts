export default {
  region: 'Physical 3D workspace',
  title: 'Physical workspace',
  hint: 'Recorded placement envelopes. Connection lines are diagrams, not surveyed cable routes.',
  refresh: 'Refresh scene',
  enclosure: '3D enclosure',
  chooseEnclosure: 'Choose a resource in this selection',
  loading: 'Reading selected current geometry…',
  canvas: 'Physical infrastructure 3D scene',
  empty:
    'No recorded geometry can be placed in this frame. Inspect the resource list or record physical facts.',
  emptyRoot: 'Choose an enclosure to inspect its recorded contents.',
  camera: { group: '3D camera', left: 'Rotate left', reset: 'Reset camera', right: 'Rotate right' },
  graphics: {
    unavailable: '3D graphics are unavailable. The resource list remains usable. {reason}',
    lost: 'The graphics context was lost. Use the resource list or retry the 3D view.',
    retry: 'Retry 3D',
  },
  selected: {
    region: 'Selected 3D resource',
    cable:
      'Recorded named-end bindings. The diagram is not a surveyed route or live-connectivity check.',
    missing: 'Position or geometry is unknown in this frame.',
    placed: 'Recorded enclosure or placement envelope; no fit or live-service claim.',
    open: 'Open resource',
    expand: 'Show components',
    more: 'More components',
  },
  list: {
    region: '3D resource list',
    title: 'Shown resources',
    cutaway: 'Opened enclosure (cutaway)',
    unknown: 'Position unknown',
    summary:
      '{envelopes} recorded envelopes · {cables} two-end cable diagrams. Missing or hidden data is not proof of empty space or disconnection.',
  },
  errors: {
    scene: 'The scene projection is unavailable.',
    components: 'Components are unavailable.',
    limit:
      'The scene supports {most} selected resources. Open a smaller enclosure or return to the table.',
  },
};
