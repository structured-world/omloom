export default {
  title: 'Company fields',
  definition: 'Definition',
  create: 'New field',
  retired: '{name} (retired)',
  name: 'Name',
  nameRequired: 'Name the field.',
  help: 'Help',
  type: 'Type',
  types: {
    TEXT: 'text',
    INTEGER: 'integer',
    BOOLEAN: 'boolean',
    DATE: 'date',
    CHOICE: 'choice'
  },
  choices: 'Choices, one per line',
  appliesTo: 'Applies to',
  kindsRequired: 'Choose at least one resource kind.',
  searchable: 'Include values in descriptive search',
  retire: 'Retire, preserving current interpretation',
  convert: 'Review deterministic conversion of existing values',
  remove: 'Remove local values from excluded resource kinds',
  preview: {
    region: 'Migration preview',
    summary: '{affected} current values reviewed. {removed} values will be removed. {invalid} values need repair. No values have been changed.',
    issue: 'Resource {resource}: {value}. {diagnostic}',
    examples: 'Showing {shown} examples of {invalid} invalid values.',
    atomic: 'Apply commits the definition and accepted values atomically. Source evidence is preserved.'
  },
  cancel: 'Cancel',
  apply: 'Apply reviewed migration',
  review: 'Review / save definition'
};
