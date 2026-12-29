<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import AssetEditor from './AssetEditor.vue';
import {
  call,
  model,
  AssetKind as K,
  display,
  input,
  key,
  requestMessage,
  type AssetRef,
} from './api';
import { useExclusive } from '@/composables/use-exclusive';
import { useFieldErrors } from '@/composables/use-field-errors';
import { useRules, wholeNumber, type NumberInput } from '@/composables/use-rules';
import { present } from '@/services/present';

const props = defineProps<{
  item?: model.Item | undefined;
  group?: model.Item | undefined;
  definitions: model.Definition[];
  working: model.WorkingContext;
  allocations: model.Creation[];
  view: model.View;
  reviewOnly?: boolean;
}>();
const emit = defineEmits<{
  close: [];
  saved: [];
  refresh: [];
  reviewed: [request: model.Network, working: model.WorkingContext, sharing: model.SharedUse];
}>();
const { t } = useI18n();
const { optional, required, chosen: choiceRequired, within } = useRules();

const control = { outlined: true, dense: true };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };

const SCOPES = [
  { id: 'space', kind: K.ADDRESS_SPACE, field: 'address_space' },
  { id: 'link', kind: K.L2_DOMAIN, field: 'link_scope' },
  { id: 'routing', kind: K.VRF, field: 'routing_context' },
] as const;
type Scope = (typeof SCOPES)[number]['id'];
const ALLOCATED = [K.IP_ADDRESS, K.PREFIX, K.VLAN];
const USES = [model.SharedUse.EXCLUSIVE, model.SharedUse.VRRP, model.SharedUse.ANYCAST];
const { EXCLUSIVE, VRRP } = model.SharedUse;

const fieldOf = (item: model.Item | undefined, name: string) =>
  item?.fields.find((field) => field.name === name);
const value = (name: string) => input(fieldOf(props.item, name));
const referenceId = (name: string) => value(name).split('/')[0] ?? '';
const storedNumber = (name: string): NumberInput => (value(name) ? Number(value(name)) : null);
const sharingName = (sharing: model.SharedUse) => `SHARED_USE_${model.SharedUse[sharing]}`;
const title = (item: model.Item) => display(fieldOf(item, 'name'));

const parents = computed(() => [
  ...new Map(
    props.allocations.flatMap(({ parent }) =>
      parent?.target ? [[parent.target.assetId, parent] as const] : [],
    ),
  ).values(),
]);
const draft = reactive({
  parent: parents.value.length === 1 ? parents.value[0]!.target!.assetId : null,
  kind: props.item?.kind ?? K.IP_ADDRESS,
  name: value('name'),
  cidr: value('cidr'),
  vlanId: storedNumber('vlan_id'),
  space: referenceId('address_space'),
  link: referenceId('link_scope'),
  routing: referenceId('routing_context'),
  sharing: USES.find((use) => sharingName(use) === value('sharing')) ?? EXCLUSIVE,
  groupMode: props.group ? 'existing' : 'new',
  group: props.group?.target?.assetId ?? '',
  groupName: '',
  vrid: storedNumber('vrid'),
  nextAvailable: false,
});
const nameTouched = ref(false);
const creatingScope = ref(false);

const container = computed(() =>
  parents.value.find((parent) => parent.target?.assetId === draft.parent),
);
const parentOptions = computed(() =>
  parents.value.map((parent) => ({ value: parent.target?.assetId, label: title(parent) })),
);
const availableKinds = computed(() =>
  props.allocations
    .filter(({ parent }) => (parent?.target?.assetId ?? null) === draft.parent)
    .map(({ kind }) => kind),
);
const kindOptions = computed(() =>
  (props.item
    ? [props.item.kind]
    : ALLOCATED.filter((kind) => availableKinds.value.includes(kind))
  ).map((kind) => ({ value: kind, label: t(`networkEditor.kinds.${K[kind]}`) })),
);
const useOptions = computed(() =>
  USES.map((use) => ({ value: use, label: t(`networkEditor.uses.${model.SharedUse[use]}`) })),
);
const groupModes = computed(() =>
  (['new', 'existing'] as const).map((mode) => ({
    value: mode,
    label: t(`networkEditor.groupModes.${mode}`),
  })),
);
watch(
  availableKinds,
  (kinds) => {
    if (!props.item && kinds.length && !kinds.includes(draft.kind)) draft.kind = kinds[0]!;
  },
  { immediate: true },
);

const shareable = computed(() => draft.kind === K.IP_ADDRESS || draft.kind === K.ADDRESS_GROUP);
/** Only addresses and their groups are shared, whatever was chosen before the kind changed. */
const sharing = computed(() => (shareable.value ? draft.sharing : EXCLUSIVE));
const grouped = computed(() => draft.kind === K.IP_ADDRESS && sharing.value !== EXCLUSIVE);
const joinsGroup = computed(() => grouped.value && draft.groupMode === 'existing');
const needsVrid = computed(() => sharing.value === VRRP && !joinsGroup.value);
const leavesGroup = computed(
  () => !!props.group && (!joinsGroup.value || draft.group !== props.group.target?.assetId),
);

const items = ref<model.Item[]>([]);
const scopes = computed(() =>
  SCOPES.filter(({ id }) => {
    // The container fixes its own scope.
    if (
      container.value &&
      (id === 'space' || (id === 'link' && container.value.kind === K.L2_DOMAIN))
    )
      return false;
    if (draft.kind === K.VLAN) return id === 'link';
    if (draft.kind === K.ADDRESS_GROUP) return id === 'link' && sharing.value === VRRP;
    // An existing VRRP group already has its link.
    return id !== 'link' || !(joinsGroup.value && sharing.value === VRRP);
  }).map(({ id, kind }) => ({
    id,
    options: choices(items.value.filter((item) => item.kind === kind)),
    rules:
      (id === 'space' && draft.kind === K.IP_ADDRESS) ||
      (id === 'link' && (draft.kind === K.VLAN || sharing.value === VRRP))
        ? choiceRequired
        : optional,
  })),
);
const groups = computed(() =>
  items.value.filter(
    (item) =>
      item.kind === K.ADDRESS_GROUP &&
      input(fieldOf(item, 'sharing')) === sharingName(sharing.value),
  ),
);
const groupOptions = computed(() => choices(groups.value));

function choices(found: model.Item[]) {
  return found.map((item) => ({
    value: item.target?.assetId,
    label: `${title(item)} · ${item.target?.assetId.slice(-8)}`,
  }));
}
/** A reference has a readable name only once its resource is loaded. */
const loaded = (options: { value: string | undefined }[], id: string) =>
  options.some((option) => option.value === id) ? id : null;

const PLACES: Record<Scope, string> = { space: 'address_space', link: 'link', routing: 'routing' };
const { fieldErrors, refuse } = useFieldErrors(() => [
  'name',
  ...(draft.kind === K.VLAN ? ['vlan_id'] : draft.kind === K.ADDRESS_GROUP ? [] : ['cidr']),
  ...scopes.value.map(({ id }) => PLACES[id]),
  ...(grouped.value && !joinsGroup.value ? ['group_name'] : []),
  ...(needsVrid.value ? ['vrid'] : []),
]);
const { busy, error, exclusively } = useExclusive(refuse);
const refusal = (place: string) => ({
  error: fieldErrors.value[place] ? true : null,
  errorMessage: fieldErrors.value[place],
});

const selectedIds = () => [draft.space, draft.link, draft.routing, draft.group];
const isSelected = (item: model.Item) =>
  !!item.target && selectedIds().includes(item.target.assetId);

const reviewed = ref<model.WorkingContext>();
const reviewing = ref(false);
const needsReview = computed(
  () => !!props.item && (props.working.roots.length > 0 || !!props.working.focus),
);
const contextItems = computed(() => {
  const previous = SCOPES.map(({ field }) => referenceId(field));
  return items.value.filter(
    (item) =>
      isSelected(item) ||
      previous.includes(item.target?.assetId ?? '') ||
      key(item.target) === key(props.group?.target),
  );
});
let reviewTurn = 0;
watch(
  draft,
  () => {
    reviewTurn++;
    reviewing.value = false;
    reviewed.value = undefined;
    fieldErrors.value = {};
  },
  { flush: 'sync' },
);

async function reviewContext() {
  const turn = ++reviewTurn;
  reviewed.value = undefined;
  reviewing.value = true;
  error.value = '';
  try {
    const roots = [props.item?.target, ...contextItems.value.map((item) => item.target)].filter(
      (target): target is AssetRef => !!target,
    );
    const working = model.WorkingContext.create({
      roots: [...new Map(roots.map((target) => [key(target), target])).values()],
    });
    const reply = await call(
      { oneofKind: 'prepare', prepare: model.Prepare.create({ view: model.View.NETWORK }) },
      working,
    );
    if (reply.oneofKind !== 'actions') throw Error(t('networkEditor.errors.review'));
    if (turn === reviewTurn)
      reviewed.value = model.WorkingContext.create({
        ...working,
        expected: reply.actions.revision,
      });
  } catch (e) {
    if (turn === reviewTurn) error.value = requestMessage(e);
  } finally {
    if (turn === reviewTurn) reviewing.value = false;
  }
}

const lookup = ref('');
const cursor = ref<string>();
const bounded = ref(false);
const loading = ref(false);
const revision = ref<bigint>();
let optionsTurn = 0;
watch(
  lookup,
  () => {
    optionsTurn++;
    loading.value = false;
    cursor.value = undefined;
    bounded.value = false;
    error.value = '';
  },
  { flush: 'sync' },
);

/** The accepted references of the edited resource that the draft still uses. */
function acceptedReferences(): AssetRef[] {
  const references = SCOPES.flatMap(({ field }) => {
    const encoded = value(field);
    if (!encoded) return [];
    const [assetId, incarnation] = encoded.split('/');
    if (!assetId || !incarnation) throw Error(t('networkEditor.errors.incomplete'));
    return [{ assetId, incarnation }];
  });
  if (props.group?.target) references.push(props.group.target);
  return references.filter(({ assetId }) => selectedIds().includes(assetId));
}
async function loadOptions(more = false) {
  const turn = ++optionsTurn;
  loading.value = true;
  error.value = '';
  bounded.value = false;
  try {
    const reply = await call({
      oneofKind: 'query',
      query: model.Query.create(
        present({
          roots: props.working.roots,
          kinds: [...SCOPES.map(({ kind }) => kind), K.ADDRESS_GROUP],
          columns: ['name', 'sharing', 'vrid', 'link_scope'],
          search: lookup.value,
          limit: 25,
          cursor: more ? cursor.value : undefined,
        }),
      ),
    });
    if (turn !== optionsTurn) return;
    if (reply.oneofKind !== 'page') throw Error(t('networkEditor.errors.options'));
    const found = new Map(
      [...(more ? items.value : items.value.filter(isSelected)), ...reply.page.items].map(
        (item) => [item.target?.assetId, item],
      ),
    );
    // Accepted references can lie outside the bounded choices, but are not implicit clears.
    for (const target of acceptedReferences()) {
      if (found.get(target.assetId)?.target?.incarnation === target.incarnation) continue;
      const read = await call(
        { oneofKind: 'read', read: model.Read.create({ target }) },
        model.WorkingContext.create({ focus: target }),
      );
      if (turn !== optionsTurn) return;
      if (read.oneofKind !== 'detail' || !read.detail.item)
        throw Error(t('networkEditor.errors.unavailable'));
      found.set(target.assetId, read.detail.item);
    }
    // The person can choose another scope while the references are read.
    for (const item of items.value)
      if (isSelected(item) && !found.has(item.target?.assetId))
        found.set(item.target?.assetId, item);
    items.value = [...found.values()];
    cursor.value = reply.page.next;
    revision.value = reply.page.revision;
    bounded.value = more;
  } catch (e) {
    if (turn === optionsTurn) error.value = requestMessage(e);
  } finally {
    if (turn === optionsTurn) loading.value = false;
  }
}
onMounted(() => loadOptions());
async function scopeSaved() {
  creatingScope.value = false;
  await loadOptions();
  emit('refresh');
}

function targetOf(id: string): AssetRef | undefined {
  if (!id) return undefined;
  const target = items.value.find((item) => item.target?.assetId === id)?.target;
  if (!target) throw Error(t('networkEditor.errors.notLoaded'));
  return target;
}
function request(): model.Network {
  const { kind } = draft;
  const addressed = kind === K.IP_ADDRESS || kind === K.PREFIX;
  const chosen = joinsGroup.value
    ? groups.value.find((group) => group.target?.assetId === draft.group)
    : undefined;
  const prefixEdit = props.item?.kind === K.PREFIX;
  return model.Network.create(
    present({
      target: props.item?.target,
      expected: props.item?.revision,
      kind,
      parent: props.item ? undefined : container.value?.target,
      name: prefixEdit && !nameTouched.value ? '' : draft.name,
      clearName: prefixEdit && nameTouched.value && !draft.name.trim(),
      cidr: addressed ? draft.cidr : '',
      addressSpace: addressed ? targetOf(draft.space) : undefined,
      link: chosen && sharing.value === VRRP ? undefined : targetOf(draft.link),
      routing: addressed ? targetOf(draft.routing) : undefined,
      // The chosen group already fixes how its addresses are shared.
      sharing: chosen ? model.SharedUse.UNSPECIFIED : sharing.value,
      vrid: needsVrid.value ? wholeNumber(draft.vrid) : undefined,
      vlanId: kind === K.VLAN ? wholeNumber(draft.vlanId) : undefined,
      nextAvailable:
        !props.reviewOnly && !props.item && kind === K.IP_ADDRESS && draft.nextAvailable,
      group: chosen?.target,
      expectedGroup: chosen?.revision,
      groupName: grouped.value && !chosen ? draft.groupName : '',
      previousGroupRevision: leavesGroup.value ? props.group?.revision : undefined,
    }),
  );
}
function save() {
  return exclusively(async () => {
    if (needsReview.value && !reviewed.value) throw Error(t('networkEditor.errors.reviewFirst'));
    const network = request();
    const working =
      reviewed.value ??
      model.WorkingContext.create(present({ ...props.working, expected: revision.value }));
    if (props.reviewOnly) {
      emit('reviewed', network, working, sharing.value);
      return;
    }
    await call({ oneofKind: 'network', network }, working);
    emit('saved');
  });
}
</script>

<template>
  <Dialog :title="$t(`networkEditor.title.${item ? 'edit' : 'allocate'}`)" @close="emit('close')">
    <q-form @submit="save">
      <q-card-section class="q-gutter-y-md">
        <p class="text-grey-8">{{ $t('networkEditor.hint') }}</p>
        <q-select
          v-if="parents.length > 1"
          v-model="draft.parent"
          v-bind="control"
          emit-value
          map-options
          :options="parentOptions"
          :label="$t('networkEditor.container')"
          :rules="choiceRequired"
          lazy-rules
        />
        <p v-else-if="container" class="text-grey-8 text-break">
          {{ $t('networkEditor.within', { name: title(container) }) }}
        </p>
        <q-select
          v-model="draft.kind"
          v-bind="control"
          emit-value
          map-options
          :options="kindOptions"
          :disable="!!item"
          :label="$t('networkEditor.kind')"
        />
        <q-input
          v-model="draft.name"
          v-bind="{ ...control, ...refusal('name') }"
          maxlength="160"
          :label="$t(draft.kind === K.PREFIX ? 'networkEditor.optionalName' : 'networkEditor.name')"
          :rules="draft.kind === K.PREFIX ? optional : required"
          lazy-rules
          reactive-rules
          @update:model-value="nameTouched = true"
        />
        <q-input
          v-if="draft.kind === K.IP_ADDRESS || draft.kind === K.PREFIX"
          v-model="draft.cidr"
          v-bind="{ ...control, ...refusal('cidr') }"
          maxlength="64"
          :label="$t('networkEditor.cidr')"
          :placeholder="$t('networkEditor.cidrExample')"
          :rules="required"
          lazy-rules
        />
        <q-input
          v-if="draft.kind === K.VLAN"
          v-model.number="draft.vlanId"
          v-bind="{ ...control, ...refusal('vlan_id') }"
          type="number"
          :label="$t('networkEditor.vlanId')"
          :rules="within(1, 4094)"
          lazy-rules
        />
        <q-checkbox
          v-if="!reviewOnly && !item && draft.kind === K.IP_ADDRESS"
          v-model="draft.nextAvailable"
          :label="$t('networkEditor.nextAvailable')"
        />

        <q-separator />
        <q-input
          v-model="lookup"
          v-bind="control"
          maxlength="256"
          :label="$t('networkEditor.lookup')"
          @keydown.enter.prevent="loadOptions()"
        >
          <template #after>
            <q-btn v-bind="inline" :label="$t('networkEditor.find')" @click="loadOptions()" />
          </template>
        </q-input>
        <q-btn
          v-if="cursor"
          v-bind="inline"
          :disable="loading"
          :label="$t('networkEditor.more')"
          @click="loadOptions(true)"
        />
        <p v-if="bounded" class="text-grey-8">{{ $t('networkEditor.bounded') }}</p>
        <template v-for="{ id, options, rules } in scopes" :key="id">
          <q-select
            :model-value="loaded(options, draft[id])"
            v-bind="{ ...control, ...refusal(PLACES[id]) }"
            clearable
            emit-value
            map-options
            :options="options"
            :loading="loading"
            :label="$t(`networkEditor.scopes.${id}`)"
            :rules="rules"
            lazy-rules
            reactive-rules
            @update:model-value="(chosen: string | null) => (draft[id] = chosen ?? '')"
          />
          <q-btn
            v-if="id === 'space'"
            v-bind="inline"
            icon="add"
            :label="$t('networkEditor.createSpace')"
            @click="creatingScope = true"
          />
        </template>

        <template v-if="shareable">
          <q-select
            v-model="draft.sharing"
            v-bind="control"
            emit-value
            map-options
            :options="useOptions"
            :label="$t('networkEditor.use')"
          />
          <template v-if="grouped">
            <q-select
              v-model="draft.groupMode"
              v-bind="control"
              emit-value
              map-options
              :options="groupModes"
              :label="$t('networkEditor.groupMode')"
            />
            <q-select
              v-if="joinsGroup"
              :model-value="loaded(groupOptions, draft.group)"
              v-bind="control"
              emit-value
              map-options
              :options="groupOptions"
              :loading="loading"
              :label="$t('networkEditor.group')"
              :hint="$t('networkEditor.membership')"
              :rules="choiceRequired"
              lazy-rules
              @update:model-value="(chosen: string) => (draft.group = chosen)"
            />
            <q-input
              v-else
              v-model="draft.groupName"
              v-bind="{ ...control, ...refusal('group_name') }"
              maxlength="160"
              :label="$t('networkEditor.groupName')"
              :rules="required"
              lazy-rules
            />
          </template>
          <q-input
            v-if="needsVrid"
            v-model.number="draft.vrid"
            v-bind="{ ...control, ...refusal('vrid') }"
            type="number"
            :label="$t('networkEditor.vrid')"
            :rules="within(1, 255)"
            lazy-rules
          />
          <p v-if="item && sharing === VRRP" class="text-grey-8">
            {{ $t('networkEditor.conversion') }}
          </p>
          <p v-if="leavesGroup && draft.kind === K.IP_ADDRESS" class="text-grey-8">
            {{ $t('networkEditor.leaving') }}
          </p>
        </template>
        <p v-if="reviewOnly" class="text-grey-8">{{ $t('networkEditor.preparation') }}</p>

        <q-card
          v-if="needsReview"
          flat
          bordered
          tag="section"
          :aria-label="$t('networkEditor.context.region')"
        >
          <q-card-section class="q-gutter-y-md">
            <p>{{ $t('networkEditor.context.hint') }}</p>
            <q-list separator>
              <q-item class="q-px-none"
                ><q-item-section class="text-break">{{
                  draft.name || draft.cidr
                }}</q-item-section></q-item
              >
              <q-item
                v-for="reference in contextItems"
                :key="key(reference.target)"
                class="q-px-none"
              >
                <q-item-section class="text-break">
                  <q-item-label>{{ title(reference) }}</q-item-label>
                  <q-item-label caption>{{ reference.target?.assetId }}</q-item-label>
                </q-item-section>
              </q-item>
            </q-list>
            <q-btn
              outline
              rounded
              no-caps
              color="primary"
              :loading="reviewing"
              :label="$t('networkEditor.context.review')"
              @click="reviewContext"
            />
            <p v-if="reviewed" role="status">{{ $t('networkEditor.context.reviewed') }}</p>
          </q-card-section>
        </q-card>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn v-bind="inline" :label="$t('networkEditor.cancel')" @click="emit('close')" />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy || (!needsReview && revision === undefined)"
          :label="$t(`networkEditor.submit.${reviewOnly ? 'prepare' : item ? 'edit' : 'allocate'}`)"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
  <AssetEditor
    v-if="creatingScope"
    :initial-kind="K.ADDRESS_SPACE"
    :definitions="definitions"
    :working="working"
    :view="view"
    @close="creatingScope = false"
    @saved="scopeSaved"
  />
</template>
