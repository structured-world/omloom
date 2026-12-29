<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import {
  call,
  model,
  key,
  label,
  display,
  enumLabel,
  requestMessage,
  RelationKind,
  type AssetRef,
  type Relation,
} from './api';
import { useExclusive } from '@/composables/use-exclusive';
import { useRules } from '@/composables/use-rules';
import { present } from '@/services/present';

const props = defineProps<{ target: AssetRef; working: model.WorkingContext }>();
const emit = defineEmits<{ close: []; saved: [] }>();
const { t } = useI18n();
const { chosen: choiceRequired } = useRules();
const { busy, error, exclusively } = useExclusive();

const control = { outlined: true, dense: true };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };
const primary = { unelevated: true, rounded: true, noCaps: true, color: 'primary' };

const step = ref<'scope' | 'connections' | 'choose' | 'review'>('scope');
const bounds = ref<AssetRef[]>(props.working.roots);
const anchor = ref<model.Item>();
const search = ref('');
const next = ref<string>();
const items = ref<model.Item[]>([]);
const chosen = ref<model.Item | null>(null);
const kinds = ref<RelationKind[]>([]);
const kind = ref<RelationKind | null>(null);
const anchorFrom = ref(true);
const editing = ref<Relation>();
const removing = ref(false);
const revision = ref<bigint>();
const existing = ref<model.Detail>();
const connectionPage = ref<string>();

const name = (item: model.Item | null | undefined) =>
  display(item?.fields.find((field) => field.name === 'name')) ||
  item?.target?.assetId.slice(-8) ||
  '';
const endpointLabel = (item: model.Item) => `${name(item)} · ${label(item.kind)}`;
const relationLabel = (value: RelationKind) => enumLabel(RelationKind, value).replaceAll('_', ' ');

const kindOptions = computed(() =>
  kinds.value.map((value) => ({ value, label: relationLabel(value) })),
);
const roots = computed(() => {
  const targets = [
    props.target,
    chosen.value?.target,
    editing.value?.from,
    editing.value?.to,
  ].filter((target): target is AssetRef => !!target);
  return [...new Map(targets.map((target) => [key(target), target])).values()];
});
const ends = computed(() =>
  anchorFrom.value
    ? { from: anchor.value, to: chosen.value }
    : { from: chosen.value, to: anchor.value },
);
const direction = computed(() =>
  anchorFrom.value
    ? { from: props.target, to: chosen.value?.target }
    : { from: chosen.value?.target, to: props.target },
);
const connections = computed(() =>
  (existing.value?.relations ?? []).map((relation) => ({ relation, other: otherEnd(relation) })),
);
const action = computed(() => (removing.value ? 'remove' : editing.value ? 'change' : 'add'));

function otherEnd(relation: Relation) {
  const other = key(key(relation.from) === key(props.target) ? relation.to : relation.from);
  return existing.value?.related.find((item) => key(item.target) === other);
}

onMounted(async () => {
  try {
    const reply = await call(
      { oneofKind: 'read', read: model.Read.create({ target: props.target }) },
      model.WorkingContext.create({ roots: bounds.value, focus: props.target }),
    );
    if (reply.oneofKind !== 'detail') throw Error(t('relationEditor.errors.context'));
    anchor.value = reply.detail.item;
  } catch (e) {
    error.value = requestMessage(e);
  }
});

async function readResources(cursor?: string) {
  step.value = 'choose';
  const reply = await call({
    oneofKind: 'query',
    query: model.Query.create(
      present({ roots: bounds.value, limit: 50, columns: ['name'], search: search.value, cursor }),
    ),
  });
  if (reply.oneofKind !== 'page') throw Error(t('relationEditor.errors.resources'));
  items.value = reply.page.items.filter((item) => key(item.target) !== key(props.target));
  next.value = reply.page.next;
}
async function prepare() {
  if (!chosen.value?.target) throw Error(t('relationEditor.errors.endpoint'));
  const reply = await call(
    { oneofKind: 'prepare', prepare: model.Prepare.create(present(direction.value)) },
    model.WorkingContext.create({ roots: roots.value }),
  );
  if (reply.oneofKind !== 'actions') throw Error(t('relationEditor.errors.review'));
  // Removal reviews the existing edge, even when its target no longer qualifies for new placement.
  kinds.value =
    removing.value && editing.value ? [editing.value.kind] : reply.actions.relationships;
  revision.value = reply.actions.revision;
  if (kind.value !== null && !kinds.value.includes(kind.value)) kind.value = null;
  step.value = 'review';
}

const load = (cursor?: string) => exclusively(() => readResources(cursor));
function widen() {
  bounds.value = [];
  return load();
}
function readConnections(cursor?: string) {
  return exclusively(async () => {
    const reply = await call(
      {
        oneofKind: 'read',
        read: model.Read.create(present({ target: props.target, relationsCursor: cursor })),
      },
      model.WorkingContext.create({ roots: bounds.value }),
    );
    if (reply.oneofKind !== 'detail') throw Error(t('relationEditor.errors.connections'));
    existing.value = reply.detail;
    connectionPage.value = cursor;
    step.value = 'connections';
  });
}
function start() {
  editing.value = undefined;
  removing.value = false;
  chosen.value = null;
  anchorFrom.value = true;
  kind.value = null;
  return load();
}
function review(relation: Relation, remove: boolean) {
  return exclusively(async () => {
    editing.value = relation;
    removing.value = remove;
    anchorFrom.value = key(relation.from) === key(props.target);
    chosen.value = otherEnd(relation) ?? null;
    kind.value = relation.kind;
    await (remove ? prepare() : readResources());
  });
}
function reverse() {
  return exclusively(async () => {
    anchorFrom.value = !anchorFrom.value;
    await prepare();
  });
}
function save() {
  return exclusively(async () => {
    if (revision.value === undefined || kind.value === null)
      throw Error(t('relationEditor.errors.reviewFirst'));
    await call(
      {
        oneofKind: 'relation',
        relation: model.Relationship.create({
          relation: present({
            relationId: editing.value?.relationId ?? '',
            authorityId: '',
            revision: editing.value?.revision ?? 0n,
            ...direction.value,
            kind: kind.value,
          }),
          remove: removing.value,
        }),
      },
      model.WorkingContext.create({ roots: roots.value, expected: revision.value }),
    );
    emit('saved');
  });
}
function submit() {
  if (step.value === 'choose') return exclusively(prepare);
  return step.value === 'review' ? save() : start();
}
function back() {
  if (step.value !== 'review') step.value = 'scope';
  else if (removing.value) void readConnections();
  else step.value = 'choose';
}
</script>

<template>
  <Dialog :title="$t('relationEditor.title')" @close="emit('close')">
    <q-form @submit="submit">
      <q-card-section class="q-gutter-y-md">
        <p class="text-weight-medium text-break">
          {{ $t('relationEditor.current', { name: name(anchor) }) }}
        </p>
        <p class="text-grey-8">{{ $t('relationEditor.hint') }}</p>

        <p v-if="step === 'scope'">
          {{
            $t(bounds.length ? 'relationEditor.withinSelection' : 'relationEditor.acrossInventory')
          }}
        </p>

        <template v-else-if="step === 'connections'">
          <p v-if="!connections.length">{{ $t('relationEditor.empty') }}</p>
          <q-list v-else separator>
            <q-item
              v-for="{ relation, other } in connections"
              :key="relation.relationId"
              class="q-px-none"
            >
              <q-item-section class="text-break">
                <q-item-label>{{ name(other) }}</q-item-label>
                <q-item-label caption>{{ relationLabel(relation.kind) }}</q-item-label>
                <div class="row q-gutter-x-sm">
                  <q-btn
                    v-bind="inline"
                    :disable="busy"
                    :label="$t('relationEditor.change')"
                    @click="review(relation, false)"
                  />
                  <q-btn
                    v-bind="inline"
                    color="negative"
                    :disable="busy"
                    :label="$t('relationEditor.remove')"
                    @click="review(relation, true)"
                  />
                </div>
              </q-item-section>
            </q-item>
          </q-list>
          <div v-if="connectionPage || existing?.relationsNext" class="row q-gutter-sm">
            <q-btn
              v-if="connectionPage"
              v-bind="inline"
              :disable="busy"
              :label="$t('relationEditor.first')"
              @click="readConnections()"
            />
            <q-btn
              v-if="existing?.relationsNext"
              v-bind="inline"
              :disable="busy"
              :label="$t('relationEditor.next')"
              @click="readConnections(existing.relationsNext)"
            />
          </div>
        </template>

        <template v-else-if="step === 'choose'">
          <p>
            {{
              bounds.length
                ? $t('relationEditor.selection', bounds.length)
                : $t('relationEditor.inventory')
            }}
          </p>
          <q-btn
            v-if="bounds.length"
            v-bind="inline"
            :disable="busy"
            :label="$t('relationEditor.widen')"
            @click="widen"
          />
          <q-input
            v-model="search"
            v-bind="control"
            maxlength="256"
            :label="$t('relationEditor.search')"
            @keydown.enter.prevent="load()"
          >
            <template #after>
              <q-btn
                v-bind="inline"
                :disable="busy"
                :label="$t('relationEditor.find')"
                @click="load()"
              />
            </template>
          </q-input>
          <q-select
            v-model="chosen"
            v-bind="control"
            :options="items"
            :option-label="endpointLabel"
            :option-value="(item: model.Item) => key(item.target)"
            :loading="busy"
            :disable="!items.length"
            :label="$t('relationEditor.endpoint')"
          />
          <q-btn
            v-if="next"
            v-bind="inline"
            :disable="busy"
            :label="$t('relationEditor.nextResources')"
            @click="load(next)"
          />
        </template>

        <template v-else>
          <p class="text-break">
            {{ $t('relationEditor.context', { current: name(anchor), other: name(chosen) }) }}
          </p>
          <p v-if="editing" class="text-grey-8">{{ $t('relationEditor.bothEndpoints') }}</p>
          <q-list dense>
            <q-item v-for="end in ['from', 'to'] as const" :key="end">
              <q-item-section class="text-break">
                <q-item-label caption>{{ $t(`relationEditor.${end}`) }}</q-item-label>
                <q-item-label>{{ name(ends[end]) }}</q-item-label>
              </q-item-section>
            </q-item>
          </q-list>
          <q-btn
            v-if="!removing"
            v-bind="inline"
            icon="o_swap_vert"
            :disable="busy"
            :label="$t('relationEditor.reverse')"
            @click="reverse"
          />
          <q-select
            v-model="kind"
            v-bind="control"
            emit-value
            map-options
            :options="kindOptions"
            :disable="removing"
            :label="$t('relationEditor.relationship')"
            :rules="choiceRequired"
            lazy-rules
          />
          <p v-if="!kinds.length" role="status">{{ $t('relationEditor.unsupported') }}</p>
          <p v-if="removing">{{ $t('relationEditor.removalHint') }}</p>
        </template>

        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn v-bind="inline" :label="$t('relationEditor.close')" @click="emit('close')" />
        <template v-if="step === 'scope'">
          <q-btn
            outline
            rounded
            no-caps
            color="primary"
            :disable="busy"
            :label="$t('relationEditor.existing')"
            @click="readConnections()"
          />
          <q-btn
            type="submit"
            v-bind="primary"
            :disable="busy"
            :label="$t('relationEditor.choose')"
          />
        </template>
        <template v-else>
          <q-btn
            outline
            rounded
            no-caps
            color="primary"
            :disable="busy"
            :label="$t('relationEditor.back')"
            @click="back"
          />
          <q-btn
            v-if="step === 'connections'"
            type="submit"
            v-bind="primary"
            :disable="busy"
            :label="$t('relationEditor.add')"
          />
          <q-btn
            v-else-if="step === 'choose'"
            type="submit"
            v-bind="primary"
            :disable="busy || !chosen"
            :label="$t('relationEditor.review')"
          />
          <q-btn
            v-else
            type="submit"
            v-bind="primary"
            :color="removing ? 'negative' : 'primary'"
            :disable="busy || !kinds.length"
            :label="$t(`relationEditor.save.${action}`)"
          />
        </template>
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
