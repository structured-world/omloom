export default {
  title: 'Create received device',
  inventoryTitle: 'Create in inventory only',
  subject: '{plan} · {material} · Unit {unit}',
  original: 'Original receipt: material {material}, unit {unit}.',
  hint: 'Unplaced device in permitted installation inventory. Recording confirms receipt, not installation. Planned specifications are not actual facts.',
  earlier:
    'Earlier device saved: material {material}, unit {unit}. Receipt accepted; this form still records Unit {current}.',
  reference: 'Optional delivery reference or explanation',
  share: 'Use this reference for the next received device',
  review: 'Review current receipt',
  close: 'Close receiving',
  unavailable: {
    unit: 'Check the existing device for Unit {unit}. Its earlier save result is unavailable. Nothing will be created again automatically. Other devices can still be recorded.',
    unknown:
      'Check the existing device. Its earlier save result is unavailable. Nothing will be created again automatically. Other devices can still be recorded.',
    find: 'Find existing device',
    use: 'Use existing device',
    basis: 'Existing device selected after checking an unavailable save result',
  },
  pending: {
    accepted: 'Receipt accepted. Refreshing the plan.',
    checking: 'Checking this device save. No creation will be repeated.',
    recover: 'Recover receipt result',
    close: 'Close, keep recovery reference',
  },
  accepted: {
    status:
      'Receipt accepted at revision {revision}. Not installed. Current assignment and hold are shown in the plan.',
    open: 'Open received device',
  },
  inventory: {
    start: 'Create in inventory only instead',
    hint: 'This separate action creates inventory only. It does not assign or receive a unit in this plan.',
    created: 'Device created in inventory only. The plan was not changed.',
    assigned: 'Existing device assigned. No new device was created.',
    open: 'Open inventory device',
  },
  errors: {
    plan: 'The current saved plan could not be reviewed.',
    unit: 'The current material unit no longer accepts this receipt. Input is retained.',
    creation: 'Current creation context could not be reviewed.',
    check: 'The saved device could not be checked.',
    incomplete:
      'The saved reference does not identify a material unit. Its outcome remains unresolved.',
    notSaved:
      'This device was not saved. Your input is retained. Review current receipt before trying again.',
    result: 'The saved device result could not be established.',
    unresolved: '{reason} The original outcome remains unresolved; no new device was submitted.',
    assign: 'The existing device could not be assigned.',
    unsaved: 'Save and review this plan first.',
    fields: 'Record at most {max} actual fields in one device creation.',
    reference:
      'The optional reference must use at most {max} UTF-8 bytes, without control characters.',
    earlier: 'An earlier save for this unit was checked. No new device was submitted.',
    response: 'The receipt response is unavailable.',
    rejected:
      'Nothing was created by this rejected receipt. Input is retained. Review the plan or explicitly create inventory separately.',
  },
};
