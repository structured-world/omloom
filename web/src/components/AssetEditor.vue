<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, nextTick, reactive, ref, watch } from 'vue';
import { Field as WireField } from '../generated/omloom/v1/contracts';
import Dialog from './FormDialog.vue';
import PlacementPicker from './PlacementSearch.vue';
import InitialAddresses from './InitialAddresses.vue';
import AddressPrefix from './AddressPrefix.vue';
import ObserveHypervisor from './ObserveHypervisor.vue';
import EquipmentField from './EquipmentField.vue';
import { equipmentFields as equipmentNames, factName } from './equipment-fields';
import KnownAddressReview from './KnownAddressReview.vue';
import RecordedMeanwhile from './RecordedMeanwhile.vue';
import { softwareChoiceLabel } from './software-fields';
import {
  call,
  typedField,
  input,
  display,
  label,
  key,
  model,
  requestMessage,
  AssetKind,
  type AssetRef,
  type Field,
} from './api';
import { useCurrentRead } from '@/composables/use-current-read';
import { useSoftwareFields } from '@/composables/use-software-fields';
import type { DraftConflict } from '@/services/merge-draft';
import { present } from '@/services/present';
import { useLiveInventoryStore } from '@/stores/live-inventory';
import { useFieldErrors } from '@/composables/use-field-errors';
import { useI18n } from 'vue-i18n';
import { QForm } from 'quasar';

const props = defineProps<{
  item?: model.Item | undefined;
  definitions: model.Definition[];
  initialKind?: AssetKind | undefined;
  initialHypervisor?: boolean;
  working: model.WorkingContext;
  view: model.View;
  fieldMask?: readonly string[];
  question?: string | undefined;
  saveNext?: boolean;
  receipt?:
    | {
        name: string;
        submit: (changes: Field[], working: model.WorkingContext, next: boolean) => Promise<void>;
      }
    | undefined;
  inline?: boolean;
  inactive?: boolean | undefined;
}>();
const emit = defineEmits<{
  close: [];
  edited: [];
  saved: [target?: AssetRef];
  recheck: [unresolved: boolean];
  pending: [value: boolean];
}>();
const focused = computed(() => props.fieldMask !== undefined);
const { t } = useI18n();
const softwareFields = useSoftwareFields();
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
/** The server accepts no more addresses in one creation. */
const MAX_ADDRESSES = 16;
const ROLE_ENABLED = `VIRTUALIZATION_ROLE_${model.VirtualizationRole[model.VirtualizationRole.HYPERVISOR]}`;
const ROLE_DISABLED = `VIRTUALIZATION_ROLE_${model.VirtualizationRole[model.VirtualizationRole.NOT_HYPERVISOR]}`;
const form = ref<QForm>();
let entryFocus: Element | null = null;
let focusPending = true;
const reviewedItem = ref(props.item);
/** The edited resource as this form knows it. */
const knownItem = computed(() => reviewedItem.value ?? props.item);
const outcome = ref<'' | 'conflict' | 'uncertain' | 'reviewed' | 'denied'>('');
const unresolvedWrite = ref<'conflict' | 'uncertain'>();
const uncertain = computed(() => unresolvedWrite.value === 'uncertain');
let mounted = true;
onBeforeUnmount(() => {
  mounted = false;
});
const editWorking = model.WorkingContext.create(props.working);
const included = (name: string) => props.fieldMask === undefined || props.fieldMask.includes(name);
const kind = ref<AssetKind | undefined>(props.item?.kind ?? props.initialKind);
const actions = ref<model.Actions>();
const selectedParent = ref('');
const hypervisor = ref(
  !!props.initialHypervisor ||
    (!props.item &&
      props.view === model.View.VIRTUALIZATION &&
      props.initialKind === AssetKind.SOFTWARE_INSTALLATION),
);
const placement = ref<model.Item>();
const placementReady = ref(true);
const placementBusy = ref(false);
const placementActions = ref<model.Actions>();
const initialAddresses = ref([model.InitialAddress.create()]);
const prefixChoice = ref<Partial<model.Address>>({});
const prefixEditor = ref<InstanceType<typeof AddressPrefix>>();
const addressReview = ref<model.AddressReview>();
const reviewedAddress = ref<model.Address>();
const reviewedWorking = ref<model.WorkingContext>();
function backToInput() {
  addressReview.value = undefined;
  reviewedAddress.value = undefined;
  reviewedWorking.value = undefined;
}
const values = reactive<Record<string, string>>({});
const equipmentChanges = reactive<Record<string, Field | undefined>>({});
const equipmentValidity = reactive<Record<string, boolean>>({});
const selectedEquipment = ref(
  props.fieldMask?.filter((f) => equipmentNames.includes(f)) ??
    props.item?.fields.filter((f) => equipmentNames.includes(f.name)).map((f) => f.name) ??
    [],
);
const equipmentToAdd = ref('');
const equipmentFields = computed(() =>
  kind.value === AssetKind.DEVICE || kind.value === AssetKind.PHYSICAL_COMPONENT
    ? ((props.item ? actions.value?.fields : choice.value?.fields)?.filter(
        (f) => equipmentNames.includes(f) && included(f),
      ) ?? [])
    : [],
);
function addEquipment() {
  if (
    equipmentFields.value.includes(equipmentToAdd.value) &&
    !selectedEquipment.value.includes(equipmentToAdd.value)
  )
    selectedEquipment.value.push(equipmentToAdd.value);
  equipmentToAdd.value = '';
}
const modes = reactive<Record<string, string>>({});
const submittedMask = computed(() =>
  modes.prefix_length !== 'clear' &&
  values.prefix_length !== undefined &&
  values.prefix_length !== ''
    ? Number(values.prefix_length)
    : undefined,
);
const error = ref('');
const busy = ref(false);
const preparing = ref(true);
const more = ref(false);
watch(busy, (value) => emit('pending', value), { flush: 'sync' });
watch([preparing, () => props.inactive], async () => {
  if (preparing.value || props.inactive || !focusPending || (!focused.value && !props.receipt))
    return;
  await nextTick();
  if (!mounted || preparing.value || props.inactive) return;
  focusPending = false;
  // Never steal input begun while preparation or the enclosing refresh was pending.
  // The page or the dialog around the form may hold the focus until then.
  const element: HTMLElement | undefined = form.value?.$el;
  if (
    !element ||
    (document.activeElement !== entryFocus && !document.activeElement?.contains(element))
  )
    return;
  for (const target of [
    '[data-fact-value]',
    '[id^="value-"]:not([disabled])',
    'input:not([disabled])',
  ]) {
    const control = element.querySelector<HTMLElement>(target);
    if (control) {
      control.focus();
      return;
    }
  }
});
async function reprepareCreation() {
  preparing.value = true;
  error.value = '';
  try {
    const response = await call(
      { oneofKind: 'prepare', prepare: model.Prepare.create({ view: props.view }) },
      model.WorkingContext.create(present({ ...props.working, expected: undefined })),
    );
    if (!mounted) return false;
    if (response.oneofKind !== 'actions') throw Error(t('assetEditor.errors.creation'));
    if (
      props.receipt &&
      !response.actions.creations.some(
        (choice) => choice.kind === AssetKind.DEVICE && !choice.parent,
      )
    )
      throw Error(t('assetEditor.errors.receipt'));
    actions.value = response.actions;
    return true;
  } catch (e) {
    error.value = requestMessage(e);
    return false;
  } finally {
    preparing.value = false;
  }
}
defineExpose({ reprepareCreation });
watch(
  () => props.receipt,
  async (value, previous) => {
    if (!value && previous) await reprepareCreation();
  },
);
type EditorField = {
  id: string;
  name: string;
  type: model.FieldType;
  choices: string[];
  advanced: boolean;
};
const parents = computed(() => [
  ...new Map(
    actions.value?.creations.flatMap((c) =>
      c.parent?.target ? [[key(c.parent.target), c.parent] as const] : [],
    ),
  ).values(),
]);
const choices = computed(
  () =>
    actions.value?.creations.filter((c) => key(c.parent?.target) === selectedParent.value) ?? [],
);
const baseChoice = computed(() => choices.value.find((c) => c.kind === kind.value));
const choice = computed(() =>
  placement.value
    ? placementActions.value?.creations.find(
        (c) => c.kind === kind.value && key(c.parent?.target) === key(placement.value?.target),
      )
    : baseChoice.value,
);
const initialPrefix = computed(() => choice.value?.prefixContext);
const placementKind = computed(
  () =>
    !props.item &&
    (kind.value === AssetKind.VIRTUAL_MACHINE &&
    baseChoice.value?.parent?.kind !== AssetKind.SOFTWARE_INSTALLATION
      ? 'hypervisor'
      : !baseChoice.value?.parent &&
          kind.value === AssetKind.SOFTWARE_INSTALLATION &&
          (hypervisor.value ||
            (modes.virtualization_role === 'set' && values.virtualization_role === ROLE_ENABLED))
        ? 'server'
        : undefined),
);
const placementRoots = computed(() =>
  baseChoice.value?.parent?.target ? [baseChoice.value.parent.target] : props.working.roots,
);
const resourceType = computed({
  get: () =>
    kind.value === undefined
      ? ''
      : kind.value === AssetKind.SOFTWARE_INSTALLATION && hypervisor.value
        ? 'hypervisor'
        : String(kind.value),
  set: (value: string) => {
    const previous = hypervisor.value;
    const chosen: AssetKind =
      value === 'hypervisor' ? AssetKind.SOFTWARE_INSTALLATION : Number(value);
    hypervisor.value =
      value === 'hypervisor' ||
      (props.view === model.View.VIRTUALIZATION && chosen === AssetKind.SOFTWARE_INSTALLATION);
    kind.value = chosen;
    if (hypervisor.value) {
      values.virtualization_role = ROLE_ENABLED;
      modes.virtualization_role = 'set';
    } else if (previous) {
      values.virtualization_role = '';
      modes.virtualization_role = 'preserve';
    }
  },
});
const known = computed(() => kind.value === AssetKind.ADDRESS_REFERENCE);
const roleInput = computed({
  get: () =>
    modes.virtualization_role === 'preserve'
      ? props.item
        ? 'preserve'
        : 'unknown'
      : modes.virtualization_role === 'clear'
        ? 'unknown'
        : values.virtualization_role,
  set: (value: string) => {
    if (value === 'preserve') modes.virtualization_role = 'preserve';
    else if (value === 'unknown') {
      modes.virtualization_role = props.item ? 'clear' : 'preserve';
      values.virtualization_role = '';
    } else {
      values.virtualization_role = value;
      modes.virtualization_role = 'set';
    }
    emit('edited');
  },
});
const fields = computed<EditorField[]>(() => {
  const allowed = props.item
    ? actions.value?.fields
    : (choice.value?.fields ?? baseChoice.value?.fields);
  if (!allowed) return [];
  const text = { type: model.FieldType.TEXT, choices: [] };
  const builtins: EditorField[] = known.value
    ? [
        { ...text, id: 'address', name: t('fields.address'), advanced: false },
        {
          ...text,
          id: 'prefix_length',
          name: t('fields.prefix_length'),
          type: model.FieldType.INTEGER,
          advanced: true,
        },
        {
          ...text,
          id: 'vlan_tag',
          name: t('fields.vlan_tag'),
          type: model.FieldType.INTEGER,
          advanced: true,
        },
        {
          id: 'meaning',
          name: t('fields.meaning'),
          type: model.FieldType.CHOICE,
          choices: Object.values(model.AddressMeaning)
            .filter((v): v is number => typeof v === 'number')
            .map((v) => `ADDRESS_MEANING_${model.AddressMeaning[v]!}`),
          advanced: true,
        },
        { ...text, id: 'zone', name: t('fields.zone'), advanced: true },
        { ...text, id: 'broadcast', name: t('fields.broadcast'), advanced: true },
        { ...text, id: 'description', name: t('fields.description'), advanced: true },
      ]
    : [
        { ...text, id: 'name', name: t('fields.name'), advanced: false },
        { ...text, id: 'dns_name', name: t('fields.dns_name'), advanced: false },
        { ...text, id: 'description', name: t('fields.description'), advanced: false },
        { ...text, id: 'serial', name: t('fields.serial'), advanced: false },
        {
          id: 'virtualization_role',
          name: t('fields.virtualization_role'),
          type: model.FieldType.CHOICE,
          choices: [ROLE_ENABLED, ROLE_DISABLED],
          advanced: false,
        },
      ];
  const custom = props.definitions
    .filter((d) => !d.retired && kind.value !== undefined && d.kinds.includes(kind.value))
    .map((d) => ({ id: d.id, name: d.name, type: d.type, choices: d.choices, advanced: false }));
  return [...builtins, ...softwareFields(allowed), ...custom].filter(
    (f) => allowed.includes(f.id) && included(f.id) && !equipmentFields.value.includes(f.id),
  );
});
const resourceOptions = computed(() => {
  if (props.item) return [{ label: label(props.item.kind), value: String(props.item.kind) }];
  return choices.value.flatMap((c) => {
    const installation = c.kind === AssetKind.SOFTWARE_INSTALLATION;
    return [
      ...(installation && props.view === model.View.VIRTUALIZATION
        ? []
        : [{ label: label(c.kind), value: String(c.kind) }]),
      ...(installation && c.fields.includes('virtualization_role')
        ? [{ label: t('assetEditor.hypervisorKind'), value: 'hypervisor' }]
        : []),
    ];
  });
});
const roleOptions = computed(() => [
  ...(props.item ? [{ label: t('assetEditor.role.keep'), value: 'preserve' }] : []),
  {
    label: t(
      kind.value === AssetKind.DEVICE ? 'assetEditor.role.retired' : 'assetEditor.role.unknown',
    ),
    value: 'unknown',
  },
  ...(kind.value === AssetKind.SOFTWARE_INSTALLATION
    ? [
        { label: t('assetEditor.role.enabled'), value: ROLE_ENABLED },
        { label: t('assetEditor.role.disabled'), value: ROLE_DISABLED },
      ]
    : []),
]);
const editedName = computed(
  () =>
    input(knownItem.value?.fields.find((f) => f.name === 'name')) ||
    props.item?.target?.assetId.slice(-8) ||
    '',
);
const parentContext = computed(() => {
  const parent = parents.value[0];
  if (props.item || !parent || parents.value.length !== 1) return undefined;
  const role =
    kind.value === AssetKind.VIRTUAL_MACHINE && parent.kind === AssetKind.SOFTWARE_INSTALLATION
      ? 'hypervisor'
      : hypervisor.value && parent.kind === AssetKind.DEVICE
        ? 'server'
        : 'inside';
  return t(`assetEditor.context.${role}`, { name: parentLabel(parent) });
});
/** The accepted value of a reviewed fact and the change this form would save. */
function reviewedFact(name: string) {
  const change = delta.value.find((f) => f.name === name);
  const field = factName(name);
  const value =
    display(reviewedItem.value?.fields.find((f) => f.name === name)) || t('assetEditor.unknown');
  return change
    ? t('assetEditor.fact.changed', { field, value, next: display(change) })
    : t('assetEditor.fact.recorded', { field, value });
}
const fieldName = (id: string) => fields.value.find((f) => f.id === id)?.name ?? id;
function modeOptions(field: EditorField) {
  const clearable =
    !['name', 'address', 'meaning'].includes(field.id) ||
    (field.id === 'name' && kind.value === AssetKind.PREFIX);
  return [
    ...(focused.value
      ? []
      : [
          {
            label: t(props.item ? 'assetEditor.modes.preserve' : 'assetEditor.modes.unknown'),
            value: 'preserve',
          },
        ]),
    { label: t('assetEditor.modes.set'), value: 'set' },
    ...(clearable ? [{ label: t('assetEditor.modes.clear'), value: 'clear' }] : []),
  ];
}
function valueOptions(field: EditorField) {
  if (field.type === model.FieldType.BOOLEAN)
    return [
      { label: t('assetEditor.yes'), value: 'true' },
      { label: t('assetEditor.no'), value: 'false' },
    ];
  return field.choices.map((value) => ({
    value,
    label:
      field.id === 'meaning'
        ? value.replace('ADDRESS_MEANING_', '').toLowerCase()
        : softwareChoiceLabel(field.id, value),
  }));
}
const multiline = (field: EditorField) =>
  field.id === 'description' || field.id === 'compose_files';
const { fieldErrors, refuse, clear } = useFieldErrors(() => [
  ...fields.value.map((field) => field.id),
  ...submittedRows.value.flatMap((_, index) => [
    `addresses[${index}].address`,
    `addresses[${index}].prefix_length`,
    `addresses[${index}].vlan_tag`,
  ]),
]);
const submitLabel = computed(() => {
  if (busy.value) return known.value && !addressReview.value ? 'preparing' : 'saving';
  if (props.receipt) return 'receipt';
  if (focused.value) return props.saveNext ? 'next' : 'recheck';
  if (known.value) return addressReview.value ? 'saveAddress' : 'reviewAddress';
  return 'resource';
});
/** The rows of the last request in its order; blank rows are not sent. */
const submittedRows = ref<model.InitialAddress[]>([]);
function rowErrors(row: model.InitialAddress) {
  const place = `addresses[${submittedRows.value.indexOf(row)}]`;
  return {
    address: [fieldErrors.value[`${place}.address`], fieldErrors.value[`${place}.prefix_length`]]
      .filter(Boolean)
      .join(' '),
    vlanTag: fieldErrors.value[`${place}.vlan_tag`],
  };
}
function clearRow(row: model.InitialAddress) {
  const place = `addresses[${submittedRows.value.indexOf(row)}]`;
  for (const name of ['address', 'prefix_length', 'vlan_tag']) clear(`${place}.${name}`);
}
// A choice from a list raises no native input event that an enclosing form could observe.
function setMode(field: EditorField, mode: string) {
  modes[field.id] = mode;
  clear(field.id);
  emit('edited');
}
function setValue(field: EditorField, value: string | number | null) {
  values[field.id] = String(value ?? '');
  modes[field.id] = multiline(field) && !props.item && !values[field.id] ? 'preserve' : 'set';
  clear(field.id);
  emit('edited');
}
watch(
  fields,
  (available) => {
    for (const f of available) {
      const first = !(f.id in values);
      if (!(f.id in values))
        values[f.id] = input(knownItem.value?.fields.find((v) => v.name === f.id));
      if (first && f.id === 'name' && props.receipt) values[f.id] = props.receipt.name;
      if (!(f.id in modes))
        modes[f.id] = props.item
          ? 'preserve'
          : ['name', 'address'].includes(f.id)
            ? 'set'
            : 'preserve';
      if (!props.item && hypervisor.value && f.id === 'virtualization_role' && first) {
        values[f.id] = ROLE_ENABLED;
        modes[f.id] = 'set';
      }
    }
  },
  { immediate: true },
);
watch([kind, hypervisor, selectedParent, placementKind], () => {
  placement.value = undefined;
  placementActions.value = undefined;
  placementReady.value = true;
  placementGeneration++;
  placementBusy.value = false;
});
let placementGeneration = 0;
async function selectPlacement(item?: model.Item) {
  const turn = ++placementGeneration;
  placement.value = item;
  placementActions.value = undefined;
  error.value = '';
  placementBusy.value = !!item;
  if (!item?.target) return;
  try {
    const reply = await call(
      { oneofKind: 'prepare', prepare: model.Prepare.create({ view: props.view }) },
      model.WorkingContext.create(
        present({ ...props.working, focus: item.target, expected: undefined }),
      ),
    );
    if (reply.oneofKind !== 'actions') throw Error(t('assetEditor.errors.placement'));
    if (
      !reply.actions.creations.some(
        (c) => c.kind === kind.value && key(c.parent?.target) === key(item.target),
      )
    )
      throw Error(t('assetEditor.errors.placementDenied'));
    if (turn === placementGeneration) placementActions.value = reply.actions;
  } catch (e) {
    if (turn === placementGeneration) error.value = requestMessage(e);
  } finally {
    if (turn === placementGeneration) placementBusy.value = false;
  }
}
watch(choices, (available) => {
  if (!props.item && !available.some((c) => c.kind === kind.value)) kind.value = available[0]?.kind;
});
const parentLabel = (parent: model.Item) =>
  input(parent.fields.find((f) => f.name === 'name')) || parent.target!.assetId.slice(-8);
function useProxmox() {
  if (!values.name) values.name = 'Proxmox VE';
  modes.name = 'set';
  values.virtualization_role = ROLE_ENABLED;
  modes.virtualization_role = 'set';
}
function useObservation(value: { name?: string | undefined; addresses: model.InitialAddress[] }) {
  const current = initialAddresses.value.filter((a) => a.address.trim() || a.vlanTag !== undefined);
  const merged = [...current];
  for (const address of value.addresses) {
    if (
      !merged.some(
        (a) =>
          a.address === address.address &&
          a.interfaceName === address.interfaceName &&
          a.vlanTag === address.vlanTag,
      )
    )
      merged.push(model.InitialAddress.create(address));
  }
  if (merged.length > MAX_ADDRESSES) {
    error.value = t('assetEditor.errors.tooManyAddresses');
    return;
  }
  initialAddresses.value = merged;
  if (value.name !== undefined) {
    values.name = value.name;
    modes.name = 'set';
  }
}
onMounted(async () => {
  entryFocus = document.activeElement;
  try {
    if (focused.value && (props.fieldMask?.length !== 1 || props.item?.kind !== AssetKind.DEVICE))
      throw Error(t('assetEditor.errors.oneFact'));
    const working = model.WorkingContext.create(
      present({
        ...props.working,
        focus: props.item?.target ?? props.working.focus,
        expected: undefined,
      }),
    );
    const reply = await call(
      { oneofKind: 'prepare', prepare: model.Prepare.create({ view: props.view }) },
      working,
    );
    if (reply.oneofKind !== 'actions') throw Error(t('assetEditor.errors.context'));
    if (!mounted) return;
    actions.value = reply.actions;
    if (focused.value && !props.fieldMask!.every((name) => reply.actions.fields.includes(name))) {
      outcome.value = 'denied';
      reviewedItem.value = undefined;
      actions.value = undefined;
      throw Error(t('assetEditor.errors.factDenied'));
    }
    if (!props.item && parents.value.length === 1)
      selectedParent.value = key(parents.value[0]!.target);
  } catch (e) {
    error.value = requestMessage(e);
  } finally {
    preparing.value = false;
  }
});
function reviewedChanges() {
  const selected = fields.value
    .filter((f) => modes[f.id] !== 'preserve')
    .map((f) => typedField(f.id, f.type, values[f.id] ?? '', modes[f.id] === 'clear'));
  for (const name of equipmentFields.value) {
    const value = equipmentChanges[name];
    if (value) selected.push(value);
  }
  return focused.value
    ? selected.filter(
        (value) =>
          !WireField.equals(
            value,
            reviewedItem.value?.fields.find((f) => f.name === value.name),
          ),
      )
    : selected;
}
const delta = computed(() => {
  try {
    return reviewedChanges();
  } catch {
    return [];
  }
});
/* The dialog that edits a resource shows what others record in it meanwhile. */
const inventory = useLiveInventoryStore();
const follows = !!props.item && !focused.value && !props.inline;
const followedRevision = ref(props.working.expected);
/** What others recorded could not be read, so the dialog says only that there is something new. */
const followFailed = ref(false);
const conflicts = ref<DraftConflict[]>([]);
/** A new number builds the control of a fact anew, because it reads its value only once. */
const equipmentVersions = reactive<Record<string, number>>({});
const recordedField = (item: model.Item | undefined, name: string) =>
  item?.fields.find((field) => field.name === name);
const conflictLabel = (name: string) =>
  equipmentNames.includes(name) ? factName(name) : fieldName(name);

function showRecorded(name: string, item: model.Item | undefined) {
  if (!equipmentNames.includes(name)) {
    values[name] = input(recordedField(item, name));
    return;
  }
  equipmentChanges[name] = undefined;
  equipmentVersions[name] = (equipmentVersions[name] ?? 0) + 1;
}
/** Untouched fields take the recorded values; the others keep the person's and report the difference. */
function adopt(next: model.Item) {
  const previous = knownItem.value;
  const undecided = conflicts.value.map((conflict) => conflict.path);
  const found: DraftConflict[] = [];
  const merge = (name: string, touched: boolean, settled: boolean) => {
    const recorded = recordedField(next, name);
    const changed =
      input(recorded) !== input(recordedField(previous, name)) ||
      display(recorded) !== display(recordedField(previous, name));
    if (!touched) {
      if (changed) showRecorded(name, next);
    } else if (!settled && (changed || undecided.includes(name)))
      found.push({ path: name, value: display(recorded) });
  };
  for (const { id } of fields.value) {
    const entered = modes[id] === 'clear' ? '' : (values[id] ?? '');
    merge(id, modes[id] !== 'preserve', entered === input(recordedField(next, id)));
  }
  for (const name of equipmentFields.value) {
    const recorded = recordedField(next, name);
    if (recorded && !selectedEquipment.value.includes(name)) selectedEquipment.value.push(name);
    const entered = equipmentChanges[name];
    merge(
      name,
      entered !== undefined || equipmentValidity[name] === false,
      !!entered && !!recorded && WireField.equals(entered, recorded),
    );
  }
  reviewedItem.value = next;
  conflicts.value = found;
}
function takeRecorded(name: string) {
  if (!equipmentNames.includes(name)) modes[name] = 'preserve';
  showRecorded(name, knownItem.value);
  clear(name);
  conflicts.value = conflicts.value.filter((conflict) => conflict.path !== name);
}
const follow = async () => {
  if (!props.item?.target) return true;
  const revision = inventory.revision;
  const working = model.WorkingContext.create(
    present({ ...props.working, focus: props.item.target, expected: undefined }),
  );
  try {
    const current = await call(
      { oneofKind: 'read', read: model.Read.create({ target: props.item.target }) },
      working,
    );
    const prepared = await call(
      { oneofKind: 'prepare', prepare: model.Prepare.create({ view: props.view }) },
      working,
    );
    if (!mounted) return true;
    if (busy.value || addressReview.value) return false;
    if (current.oneofKind !== 'detail' || !current.detail.item || prepared.oneofKind !== 'actions')
      throw Error(t('assetEditor.errors.response'));
    actions.value = prepared.actions;
    adopt(current.detail.item);
    followedRevision.value = revision;
    followFailed.value = false;
  } catch {
    followFailed.value = true;
  }
  return true;
};
useCurrentRead({
  accepted: () => (follows ? inventory.revision : undefined),
  shown: () => followedRevision.value,
  busy: () => busy.value || preparing.value || !!addressReview.value,
  read: follow,
});
async function reviewCurrent() {
  if (!props.item?.target || !props.fieldMask?.[0]) return;
  preparing.value = true;
  error.value = '';
  try {
    const working = model.WorkingContext.create(present({ ...editWorking, expected: undefined }));
    const current = await call(
      {
        oneofKind: 'read',
        read: model.Read.create({ target: props.item.target, acceptedField: props.fieldMask[0] }),
      },
      working,
    );
    const prepared = await call(
      { oneofKind: 'prepare', prepare: model.Prepare.create({ view: props.view }) },
      working,
    );
    if (!mounted) return;
    if (current.oneofKind !== 'detail' || !current.detail.item || prepared.oneofKind !== 'actions')
      throw Error(t('assetEditor.errors.factUnread'));
    if (!prepared.actions.fields.includes(props.fieldMask[0])) {
      outcome.value = 'denied';
      throw Error(t('assetEditor.errors.factDenied'));
    }
    reviewedItem.value = current.detail.item;
    actions.value = prepared.actions;
    outcome.value = 'reviewed';
  } catch (e) {
    const code = e instanceof Error && 'code' in e ? e.code : undefined;
    reviewedItem.value = undefined;
    if (
      outcome.value === 'denied' ||
      code === 'PERMISSION_DENIED' ||
      code === 'NOT_FOUND' ||
      code === 'ABORTED'
    ) {
      outcome.value = 'denied';
      actions.value = undefined;
    }
    error.value = requestMessage(e);
  } finally {
    preparing.value = false;
  }
}
async function save(next = false) {
  if (next && !(await form.value?.validate())) return;
  let dispatched = false;
  busy.value = true;
  error.value = '';
  fieldErrors.value = {};
  try {
    if (known.value && reviewedAddress.value && reviewedWorking.value) {
      const reply = await call(
        { oneofKind: 'address', address: reviewedAddress.value },
        reviewedWorking.value,
      );
      if (reply.oneofKind !== 'mutation') throw Error(t('assetEditor.errors.response'));
      emit('saved', props.item ? undefined : reply.mutation.targets[0]);
      return;
    }
    if (kind.value === undefined || !actions.value || (!props.item && !choice.value))
      throw Error(t('assetEditor.errors.choice'));
    if (equipmentFields.value.some((name) => equipmentValidity[name] === false))
      throw Error(t('assetEditor.errors.equipment'));
    if (focused.value && ['conflict', 'uncertain', 'denied'].includes(outcome.value))
      throw Error(t('assetEditor.errors.unreviewed'));
    const changes = reviewedChanges();
    if (placementKind.value && !placementReady.value)
      throw Error(t('assetEditor.errors.placementUnchosen'));
    if (props.item && !changes.length && !known.value) {
      if (focused.value) emit('recheck', uncertain.value);
      else emit('saved');
      return;
    }
    const working = model.WorkingContext.create(
      present({
        ...(focused.value ? editWorking : props.working),
        focus:
          props.working.focus && placement.value?.target
            ? placement.value.target
            : props.working.focus,
        expected: placementActions.value?.revision ?? actions.value.revision,
      }),
    );
    if (props.receipt) {
      if (kind.value !== AssetKind.DEVICE || choice.value?.parent)
        throw Error(t('assetEditor.errors.receiptContext'));
      await props.receipt.submit(changes, working, next);
      return;
    }
    const parent: AssetRef | undefined = props.item ? undefined : choice.value?.parent?.target;
    const addresses: model.InitialAddress[] = [];
    submittedRows.value = [];
    if (
      !props.item &&
      [AssetKind.DEVICE, AssetKind.VIRTUAL_MACHINE, AssetKind.SOFTWARE_INSTALLATION].includes(
        kind.value,
      )
    ) {
      for (const value of initialAddresses.value) {
        if (!value.address.trim() && value.vlanTag === undefined) continue;
        if (!value.address.trim()) throw Error(t('assetEditor.errors.vlanWithoutAddress'));
        const parts = value.address.trim().split('/');
        if (parts.length > 2 || (parts.length === 2 && !/^\d{1,3}$/.test(parts[1]!)))
          throw Error(t('assetEditor.errors.addressFormat'));
        submittedRows.value.push(value);
        addresses.push(
          model.InitialAddress.create(
            present({
              address: parts[0],
              prefixLength: parts.length === 2 ? Number(parts[1]) : value.prefixLength,
              vlanTag: value.vlanTag,
              interfaceName: value.interfaceName,
            }),
          ),
        );
      }
    }
    let command: model.Request['command'];
    if (known.value) {
      const extra = prefixEditor.value?.request() ?? {};
      const address = model.Address.create(
        present({
          ...extra,
          target: props.item?.target,
          expected: knownItem.value?.revision,
          parent,
        }),
      );
      for (const change of changes) {
        if (change.name === 'address') address.address = values.address ?? '';
        else if (change.name === 'prefix_length') {
          if (modes.prefix_length === 'clear') address.clearPrefixLength = true;
          else address.prefixLength = Number(values.prefix_length);
        } else if (change.name === 'zone') {
          if (modes.zone === 'clear') address.clearZone = true;
          else address.zone = values.zone ?? '';
        } else if (change.name === 'broadcast') {
          if (modes.broadcast === 'clear') address.clearBroadcast = true;
          else address.broadcast = values.broadcast ?? '';
        } else if (change.name === 'meaning')
          address.meaning =
            model.AddressMeaning[
              values.meaning!.replace('ADDRESS_MEANING_', '') as keyof typeof model.AddressMeaning
            ];
        else address.changes.push(change);
      }
      if (address.prefix && (working.focus || working.roots.length)) {
        const references = [...working.roots, parent, props.item?.target, address.prefix].filter(
          (target): target is AssetRef => !!target,
        );
        working.roots = [...new Map(references.map((target) => [key(target), target])).values()];
        delete working.focus;
      }
      const refreshed = await call(
        { oneofKind: 'prepare', prepare: model.Prepare.create({ view: props.view }) },
        model.WorkingContext.create(present({ ...working, expected: undefined })),
      );
      if (refreshed.oneofKind !== 'actions') throw Error(t('assetEditor.errors.addressContext'));
      working.expected = refreshed.actions.revision;
      const preview = await call({ oneofKind: 'previewAddress', previewAddress: address }, working);
      if (preview.oneofKind !== 'addressReview') throw Error(t('assetEditor.errors.addressReview'));
      addressReview.value = preview.addressReview;
      reviewedAddress.value = address;
      reviewedWorking.value = model.WorkingContext.create({
        ...working,
        expected: preview.addressReview.revision,
      });
      return;
    } else
      command = addresses.length
        ? {
            oneofKind: 'create',
            create: model.Create.create(present({ kind: kind.value, changes, parent, addresses })),
          }
        : {
            oneofKind: 'write',
            write: model.Write.create(
              present({
                target: props.item?.target,
                expected: reviewedItem.value?.revision,
                kind: kind.value,
                changes,
                parent,
              }),
            ),
          };
    dispatched = true;
    const reply = await call(command, working);
    if (!mounted) return;
    if (reply.oneofKind !== 'mutation') throw Error(t('assetEditor.errors.response'));
    emit('saved', props.item ? undefined : reply.mutation.targets[0]);
  } catch (e) {
    error.value = refuse(e);
    if (fields.value.some((field) => field.advanced && fieldErrors.value[field.id]))
      more.value = true;
    if (focused.value && dispatched) {
      const code = e instanceof Error && 'code' in e ? e.code : undefined;
      if (code === 'ABORTED' || code === 'FAILED_PRECONDITION') {
        outcome.value = 'conflict';
        if (!uncertain.value) unresolvedWrite.value = 'conflict';
      } else if (code === 'PERMISSION_DENIED' || code === 'NOT_FOUND') {
        outcome.value = 'denied';
        reviewedItem.value = undefined;
        actions.value = undefined;
      } else if (!['INVALID_ARGUMENT', 'RESOURCE_EXHAUSTED'].includes(String(code))) {
        outcome.value = 'uncertain';
        unresolvedWrite.value = 'uncertain';
      }
    }
  } finally {
    busy.value = false;
  }
}
</script>
<template>
  <component
    :is="inline ? 'section' : Dialog"
    :title="
      $t(
        `assetEditor.titles.${receipt ? 'receipt' : focused ? 'focused' : item ? 'edit' : known ? 'address' : 'create'}`,
      )
    "
    v-bind="
      inline ? {} : { dismissible: !busy, holdsInput: !follows || followFailed || !!addressReview }
    "
    @close="emit('close')"
    ><q-form ref="form" :aria-label="$t('assetEditor.form')" @submit="save()">
      <q-card-section class="q-gutter-y-md" :class="{ 'q-px-none': inline }">
        <p v-if="question">{{ $t('assetEditor.question', { question }) }}</p>
        <section v-if="focused && reviewedItem" :aria-label="$t('assetEditor.fact.review')">
          <p>
            {{
              input(reviewedItem.fields.find((f) => f.name === 'name')) ||
              $t('assetEditor.fact.device')
            }}
          </p>
          <p v-for="name in fieldMask" :key="name" class="text-break">{{ reviewedFact(name) }}</p>
        </section>
        <p v-if="uncertain" role="status">{{ $t('assetEditor.uncertain') }}</p>
        <q-btn
          v-if="focused && ['conflict', 'uncertain'].includes(outcome)"
          v-bind="secondary"
          :label="$t('assetEditor.readCurrent')"
          :disable="preparing"
          @click="reviewCurrent"
        />
        <div v-if="preparing" role="status" :aria-label="$t('assetEditor.checkingActions')">
          <div class="q-gutter-y-md">
            <q-skeleton v-for="row in 4" :key="row" type="QInput" height="40px" />
          </div>
        </div>
        <template v-if="(!preparing || focused) && !addressReview">
          <p v-if="known" class="text-grey-8">{{ $t('assetEditor.addressHint') }}</p>
          <p v-else-if="!focused" class="text-grey-8">{{ $t('assetEditor.accepted') }}</p>
          <p v-if="kind === AssetKind.CONTAINER" class="text-grey-8">
            {{ $t('assetEditor.containerHint') }}
          </p>
          <p v-if="kind === AssetKind.WORKLOAD" class="text-grey-8">
            {{ $t('assetEditor.workloadHint') }}
          </p>
          <p v-if="item && !focused" class="text-weight-medium text-break">
            {{ $t('assetEditor.context.editing', { name: editedName }) }}
          </p>
          <p v-else-if="parentContext" class="text-weight-medium text-break">{{ parentContext }}</p>
          <q-select
            v-if="!item && parents.length > 1"
            v-model="selectedParent"
            outlined
            dense
            emit-value
            map-options
            :label="$t('assetEditor.parent')"
            :options="
              parents.map((p) => ({
                value: key(p.target),
                label: `${parentLabel(p)} · ${label(p.kind)}`,
              }))
            "
            :rules="[(value: string) => !!value || $t('assetEditor.parentRequired')]"
            lazy-rules
          />
          <p v-if="!item && choice?.parent" class="text-grey-8">
            {{ $t('assetEditor.ownershipHint') }}
          </p>
          <q-select
            v-if="!focused"
            v-model="resourceType"
            outlined
            dense
            emit-value
            map-options
            :label="$t('assetEditor.kind')"
            :options="resourceOptions"
            :no-option-label="$t('assetEditor.noAction')"
            :disable="!!item || busy || !!receipt"
            :rules="[(value: string) => !!value || $t('assetEditor.choiceRequired')]"
            lazy-rules
          />
          <PlacementPicker
            v-if="placementKind"
            :kind="placementKind"
            :roots="placementRoots"
            @select="selectPlacement"
            @ready="placementReady = $event"
          />
          <p v-if="placementBusy" role="status">{{ $t('assetEditor.placementChecking') }}</p>
          <ObserveHypervisor
            v-if="!item && kind === AssetKind.SOFTWARE_INSTALLATION"
            :current-name="values.name"
            @use="useObservation"
          />
          <InitialAddresses
            v-if="
              !receipt &&
              !item &&
              kind !== undefined &&
              [
                AssetKind.DEVICE,
                AssetKind.VIRTUAL_MACHINE,
                AssetKind.SOFTWARE_INSTALLATION,
              ].includes(kind)
            "
            v-model="initialAddresses"
            :errors="rowErrors"
            @edited="clearRow"
          />
          <q-btn
            v-if="
              !item &&
              kind === AssetKind.SOFTWARE_INSTALLATION &&
              fields.some((f) => f.id === 'virtualization_role')
            "
            v-bind="secondary"
            :label="$t('assetEditor.proxmoxDefaults')"
            @click="useProxmox"
          />
          <q-expansion-item
            v-if="equipmentFields.length"
            :default-opened="focused"
            :label="$t('assetEditor.equipment')"
            header-class="q-px-none"
            ><p v-if="!focused">{{ $t('assetEditor.equipmentHint') }}</p>
            <EquipmentField
              v-for="name in selectedEquipment.filter((f) => equipmentFields.includes(f))"
              :key="`${name}/${equipmentVersions[name] ?? 0}`"
              :name="name"
              :focused="focused"
              :disabled="busy"
              :value="equipmentChanges[name] ?? knownItem?.fields.find((f) => f.name === name)"
              @change="
                equipmentChanges[name] = $event;
                emit('edited');
              "
              @valid="equipmentValidity[name] = $event"
            />
            <div v-if="!focused" class="row items-center q-gutter-sm q-mb-md">
              <q-select
                v-model="equipmentToAdd"
                class="col fact-value"
                outlined
                dense
                emit-value
                map-options
                :label="$t('assetEditor.addFact')"
                :options="
                  equipmentFields
                    .filter((f) => !selectedEquipment.includes(f))
                    .map((name) => ({ value: name, label: factName(name) }))
                "
              /><q-btn
                v-bind="secondary"
                :label="$t('assetEditor.addSelectedFact')"
                :disable="!equipmentToAdd"
                @click="addEquipment"
              />
            </div>
          </q-expansion-item>
          <div v-if="known">
            <q-btn
              flat
              rounded
              no-caps
              color="primary"
              :icon="more ? 'expand_less' : 'expand_more'"
              :label="$t(more ? 'assetEditor.hideDetails' : 'assetEditor.moreDetails')"
              :aria-expanded="more"
              @click="more = !more"
            />
          </div>
          <template v-for="f in fields" :key="f.id"
            ><div v-if="!f.advanced || more" class="row items-start q-gutter-x-sm">
              <q-select
                v-if="f.id === 'virtualization_role'"
                v-model="roleInput"
                class="col"
                :for="'value-' + f.id"
                outlined
                dense
                emit-value
                map-options
                :label="f.name"
                :options="roleOptions"
                :hint="
                  $t(
                    kind === AssetKind.DEVICE
                      ? 'assetEditor.role.retiredHint'
                      : 'assetEditor.role.hint',
                  )
                "
                :error="!!fieldErrors[f.id]"
                :error-message="fieldErrors[f.id]"
                @update:model-value="clear(f.id)"
              />
              <template v-else>
                <q-select
                  v-if="f.choices.length || f.type === model.FieldType.BOOLEAN"
                  class="col fact-value"
                  :for="'value-' + f.id"
                  outlined
                  dense
                  emit-value
                  map-options
                  reactive-rules
                  lazy-rules
                  :label="f.name"
                  :options="valueOptions(f)"
                  :model-value="values[f.id]"
                  :disable="modes[f.id] !== 'set'"
                  :rules="[
                    (value: string) =>
                      modes[f.id] !== 'set' || !!value || $t('assetEditor.choiceRequired'),
                  ]"
                  :error="fieldErrors[f.id] ? true : null"
                  :error-message="fieldErrors[f.id]"
                  @update:model-value="setValue(f, $event)"
                />
                <!-- Integer text goes directly to BigInt; number inputs round valid int64 values. -->
                <q-input
                  v-else
                  class="col fact-value"
                  :for="'value-' + f.id"
                  outlined
                  dense
                  reactive-rules
                  lazy-rules
                  :autogrow="multiline(f)"
                  :stack-label="f.type === model.FieldType.DATE"
                  :label="f.name"
                  :type="
                    multiline(f) ? 'textarea' : f.type === model.FieldType.DATE ? 'date' : 'text'
                  "
                  :inputmode="f.type === model.FieldType.INTEGER ? 'numeric' : undefined"
                  :model-value="values[f.id]"
                  :disable="multiline(f) ? busy || modes[f.id] === 'clear' : modes[f.id] !== 'set'"
                  :rules="[
                    (value: string) =>
                      modes[f.id] !== 'set' ||
                      !['name', 'address'].includes(f.id) ||
                      !!value ||
                      $t('assetEditor.required'),
                  ]"
                  :maxlength="f.id === 'name' ? 160 : f.id === 'address' ? 192 : 2048"
                  :error="fieldErrors[f.id] ? true : null"
                  :error-message="fieldErrors[f.id]"
                  @update:model-value="setValue(f, $event)"
                />
                <q-select
                  v-if="item || !['name', 'address', 'description'].includes(f.id)"
                  class="fact-change"
                  outlined
                  dense
                  emit-value
                  map-options
                  :label="$t('assetEditor.change', { field: f.name })"
                  :options="modeOptions(f)"
                  :model-value="focused && modes[f.id] === 'preserve' ? 'set' : modes[f.id]"
                  :disable="busy"
                  @update:model-value="setMode(f, $event)"
                />
              </template></div
          ></template>
        </template>
        <AddressPrefix
          v-if="known && !preparing"
          :key="
            key(item?.target) + '/' + key(choice?.parent?.target) + '/' + key(initialPrefix?.target)
          "
          v-show="!addressReview"
          ref="prefixEditor"
          v-model="prefixChoice"
          :address="values.address ?? ''"
          :prefix-length="submittedMask"
          :editing="!!item"
          :initial-prefix="initialPrefix"
          :working="working"
        />
        <KnownAddressReview
          v-if="addressReview && reviewedAddress"
          :review="addressReview"
          :address="reviewedAddress"
          :field-name="fieldName"
          @back="backToInput"
        />
        <RecordedMeanwhile
          v-if="follows && !addressReview"
          :conflicts="conflicts"
          :label="conflictLabel"
          :disable="busy"
          @take="takeRecorded"
        />
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
      </q-card-section>
      <q-card-actions align="right" :class="{ 'q-px-none': inline }">
        <q-btn
          flat
          rounded
          no-caps
          color="primary"
          :label="$t('assetEditor.cancel')"
          :disable="busy"
          @click="emit('close')"
        />
        <q-btn
          v-if="focused"
          v-bind="secondary"
          :label="$t('assetEditor.recheck')"
          :disable="busy || preparing"
          @click="emit('recheck', unresolvedWrite !== undefined)"
        />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :label="$t(`assetEditor.submit.${submitLabel}`)"
          :disable="
            busy ||
            preparing ||
            placementBusy ||
            (!!placementKind && !placementReady) ||
            (!item && !choice) ||
            (focused && ['conflict', 'uncertain', 'denied'].includes(outcome))
          "
        />
        <q-btn
          v-if="receipt"
          v-bind="secondary"
          :label="$t('assetEditor.recordNext')"
          :disable="busy || preparing || !choice"
          @click="save(true)"
        />
      </q-card-actions> </q-form
  ></component>
</template>

<style scoped lang="scss">
/* The form also stands in a narrow column, so the pair wraps by its own width, not by the window's. */
.fact-value {
  min-width: 220px;
}
.fact-change {
  flex: 1 0 170px;
}
</style>
