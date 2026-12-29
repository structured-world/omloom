export default {
  title: 'Usable enclosure space and physical constraints',
  powerTitle: 'Power source coverage',
  equipmentHint: 'Equipment dimensions and mass belong to its equipment facts, including their source and uncertainty. Usable interior space is a separate measurement.',
  equipment: 'Edit equipment facts',
  basis: 'Measurement or specification source',
  power: {
    title: 'Recorded power sources',
    hint: 'Record upstream supplies with Powered by relationships. This statement covers the current source list, not live power, electrical safety or capacity after a failure.',
    complete: 'All upstream power dependencies of this resource are recorded'
  },
  componentKind: 'Known physical class',
  dimensions: {
    known: 'Usable enclosure dimensions are known',
    unknown: 'Unknown dimensions cannot establish physical fit.',
    x: 'Width (mm)',
    y: 'Height (mm)',
    z: 'Depth (mm)'
  },
  grid: {
    title: 'Mounting rail grid',
    hint: 'The rail grid is independent of cabinet height and occupancy. Record its source above. Unit numbers do not instantiate inventory slots.',
    known: 'Rack rail grid and numbering are known',
    top: 'Rail grid top Y (mm)',
    count: 'Rail unit count',
    first: 'Lowest printed U',
    direction: 'Rack numbering direction',
    directions: {
      TOP_DOWN: 'Top to bottom',
      BOTTOM_UP: 'Bottom to top'
    }
  },
  occupancy: {
    title: 'Known current occupancy region',
    hint: 'Dimensions and model slots do not prove empty space. Explicitly record the region whose current occupants are all represented in inventory. Other regions remain unqualified; saving this statement moves no equipment and releases no reservation. Include the review source in the source field above.',
    known: 'Current occupancy is completely recorded in this region',
    copy: 'Copy entered usable region',
    start: '{axis} occupancy start (mm)',
    length: '{axis} occupancy length (mm)'
  },
  capacity: {
    title: 'Capacity and mounting facts',
    hint: 'Empty means unknown. Zero is an explicit sourced value. Dimensions alone do not establish power, cooling or mounting compatibility.',
    maxMassG: 'Enclosure mass limit (g)',
    demandMw: 'Equipment power demand (mW)',
    capacityMw: 'Enclosure power capacity (mW)',
    coolingMw: 'Equipment heat load (mW)',
    coolingCapacityMw: 'Enclosure cooling capacity (mW)',
    mounting: 'Mounting specification'
  },
  clearance: {
    title: 'Equipment service and connector clearance',
    hint: 'Declare all six margins in the enclosing coordinate frame, including explicit zeros. These are selected equipment requirements, not proof of an outside aisle or cable route.',
    known: 'Required clearance measurements are known',
    beforeXUm: 'Before X clearance (mm)',
    afterXUm: 'After X clearance (mm)',
    beforeYUm: 'Before Y clearance (mm)',
    afterYUm: 'After Y clearance (mm)',
    beforeZUm: 'Before Z clearance (mm)',
    afterZUm: 'After Z clearance (mm)'
  },
  assembly: 'Assembly construction',
  channels: 'Known supplied port channels',
  save: 'Save physical facts',
  errors: {
    unavailable: 'Physical facts are unavailable.',
    unsaved: 'Physical facts were not saved.',
    region: 'Enter the known usable region first.'
  }
};
