<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import {
  call,
  model,
  AssetKind,
  enumLabel,
  key,
  input,
  requestMessage,
  type AssetRef,
} from './api';
import PlacementSearch from './PlacementSearch.vue';
import { present } from '@/services/present';

const props = defineProps<{
  replacement: model.PhysicalReplacement;
  editable: boolean;
  items: model.Item[];
  remaining: number;
}>();
const emit = defineEmits<{
  change: [pairs: model.PhysicalEndpointMapping[]];
  selected: [item: model.Item];
}>();
const { t } = useI18n();

const Decision = model.PhysicalMappingDecision;
const PAGE_SIZE = 25;
const MAX_CHANNEL = 4096;
const control = { outlined: true, dense: true };
const button = { rounded: true, noCaps: true, color: 'primary' };

const opened = ref(false);
const inventory = ref<model.Page>();
const inventoryBusy = ref(false);
const inventoryError = ref('');
let generation = 0;
async function loadPorts(cursor?: string) {
  if (!props.replacement.previous || inventoryBusy.value) return;
  const turn = ++generation;
  inventoryBusy.value = true;
  inventoryError.value = '';
  try {
    const reply = await call({
      oneofKind: 'query',
      query: model.Query.create(
        present({
          roots: [props.replacement.previous],
          kinds: [AssetKind.PORT],
          view: model.View.HARDWARE,
          columns: ['name'],
          levelOnly: true,
          limit: PAGE_SIZE,
          cursor,
        }),
      ),
    });
    if (reply.oneofKind !== 'page') throw Error(t('endpointMappings.coverage.unavailable'));
    if (turn === generation) inventory.value = reply.page;
  } catch (e) {
    if (turn === generation) inventoryError.value = requestMessage(e);
  } finally {
    if (turn === generation) inventoryBusy.value = false;
  }
}
watch(opened, (shown) => {
  if (shown && !inventory.value) void loadPorts();
});
watch(
  () => key(props.replacement.previous),
  () => {
    generation++;
    inventory.value = undefined;
    inventoryBusy.value = false;
    if (opened.value) void loadPorts();
  },
);

const byPort = computed(() => {
  const result = new Map<string, model.PhysicalEndpointMapping[]>();
  for (const pair of props.replacement.endpoints) {
    const id = key(pair.previous);
    const known = result.get(id);
    if (known) known.push(pair);
    else result.set(id, [pair]);
  }
  return result;
});
function coverage(item: model.Item) {
  const pairs = byPort.value.get(key(item.target));
  if (!pairs) return t('endpointMappings.coverage.unmapped');
  if (pairs.some((p) => p.previousChannel !== undefined))
    return t('endpointMappings.coverage.channels', { count: pairs.length });
  return enumLabel(Decision, pairs[0]!.decision);
}

const old = ref<model.Item>();
const incoming = ref<model.Item>();
const oldChannel = ref('');
const incomingChannel = ref('');
const decision = ref(Decision.UNRESOLVED);
const decisions = computed(() => [
  { value: Decision.UNRESOLVED, label: t('endpointMappings.decision.unresolved') },
  { value: Decision.ACCEPTED, label: t('endpointMappings.decision.accepted') },
  { value: Decision.REJECTED, label: t('endpointMappings.decision.rejected') },
]);
const error = ref('');
/** A new value empties both port searches. */
const selectionEpoch = ref(0);
const channelRules = [
  (value: string) =>
    value === '' ||
    (/^[1-9][0-9]{0,3}$/.test(value) && Number(value) <= MAX_CHANNEL) ||
    t('endpointMappings.errors.channel', { max: MAX_CHANNEL }),
];
function channel(value: string) {
  return value === '' ? undefined : Number(value);
}

const page = ref(0);
const rows = computed(() =>
  props.replacement.endpoints.slice(page.value * PAGE_SIZE, (page.value + 1) * PAGE_SIZE),
);
watch([() => key(props.replacement.previous), () => key(props.replacement.replacement)], () => {
  old.value = undefined;
  incoming.value = undefined;
  page.value = 0;
  oldChannel.value = '';
  incomingChannel.value = '';
  selectionEpoch.value++;
});

function name(target: AssetRef | undefined, onChannel: number | undefined) {
  const item = props.items.find((i) => key(i.target) === key(target));
  const port = item
    ? input(item.fields.find((f) => f.name === 'name'))
    : t('endpointMappings.nameUnavailable');
  return onChannel === undefined
    ? port
    : t('endpointMappings.onChannel', { name: port, channel: onChannel });
}
function select(side: 'previous' | 'replacement', item?: model.Item) {
  if (side === 'previous') old.value = item;
  else incoming.value = item;
  if (item) emit('selected', item);
}
function apply() {
  error.value = '';
  const previous = old.value?.target;
  const unresolved = decision.value === Decision.UNRESOLVED;
  if (!previous) {
    error.value = t('endpointMappings.errors.previous');
    return;
  }
  if (!unresolved && !incoming.value?.target) {
    error.value = t('endpointMappings.errors.incoming');
    return;
  }
  const pairs = [...props.replacement.endpoints];
  const previousChannel = channel(oldChannel.value);
  const replacementChannel = unresolved ? undefined : channel(incomingChannel.value);
  const replacement = unresolved ? undefined : incoming.value?.target;
  const index = pairs.findIndex(
    (p) => key(p.previous) === key(previous) && p.previousChannel === previousChannel,
  );
  if (index === -1 && props.remaining === 0) {
    error.value = t('endpointMappings.errors.limit');
    return;
  }
  const others = pairs.filter((_, i) => i !== index);
  if (
    others.some(
      (p) =>
        key(p.previous) === key(previous) &&
        (p.previousChannel === undefined || previousChannel === undefined),
    )
  ) {
    error.value = t('endpointMappings.errors.mixed');
    return;
  }
  if (
    decision.value === Decision.ACCEPTED &&
    others.some(
      (p) =>
        p.decision === Decision.ACCEPTED &&
        key(p.replacement) === key(replacement) &&
        (p.replacementChannel === undefined ||
          replacementChannel === undefined ||
          p.replacementChannel === replacementChannel),
    )
  ) {
    error.value = t('endpointMappings.errors.allocated');
    return;
  }
  const pair = model.PhysicalEndpointMapping.create(
    present({
      previous,
      replacement,
      decision: decision.value,
      previousChannel,
      replacementChannel,
    }),
  );
  if (index === -1) pairs.push(pair);
  else pairs[index] = pair;
  emit('change', pairs);
  old.value = undefined;
  incoming.value = undefined;
  selectionEpoch.value++;
}
function remove(index: number) {
  emit(
    'change',
    props.replacement.endpoints.filter((_, i) => i !== index),
  );
  page.value = 0;
}
</script>

<template>
  <q-card flat bordered class="endpoint-mappings q-my-md">
    <q-expansion-item
      v-model="opened"
      :label="$t('endpointMappings.title', { count: replacement.endpoints.length })"
    >
      <div v-if="opened" class="q-pa-md q-gutter-y-md">
        <p>{{ $t('endpointMappings.hint') }}</p>
        <section class="q-gutter-y-sm" :aria-label="$t('endpointMappings.coverage.region')">
          <q-banner v-if="inventoryError" role="alert" rounded class="bg-negative text-white">{{
            inventoryError
          }}</q-banner>
          <template v-if="inventory">
            <p>
              {{ $t('endpointMappings.coverage.total', { count: inventory.total.toString() }) }}
            </p>
            <q-list separator>
              <q-item v-for="item in inventory.items" :key="key(item.target)" class="q-px-none">
                <q-item-section class="text-break">
                  <q-item-label class="text-weight-medium">{{
                    input(item.fields.find((f) => f.name === 'name'))
                  }}</q-item-label>
                  <q-item-label caption>{{ coverage(item) }}</q-item-label>
                </q-item-section>
              </q-item>
            </q-list>
          </template>
          <div
            v-else-if="inventoryBusy"
            role="status"
            :aria-label="$t('endpointMappings.coverage.loading')"
          >
            <q-skeleton type="text" />
            <q-skeleton v-for="row in 2" :key="row" type="QToolbar" class="q-mb-sm" />
          </div>
          <div class="row q-gutter-sm">
            <q-btn
              v-bind="button"
              outline
              :disable="inventoryBusy"
              :label="$t('endpointMappings.coverage.first')"
              @click="loadPorts()"
            />
            <q-btn
              v-if="inventory?.next"
              v-bind="button"
              outline
              :disable="inventoryBusy"
              :label="$t('endpointMappings.coverage.next')"
              @click="loadPorts(inventory.next)"
            />
          </div>
        </section>

        <!-- The ports above must be in place first: they would push a field already in use out of sight. -->
        <q-form
          v-if="
            editable &&
            replacement.previous &&
            replacement.replacement &&
            (inventory || inventoryError)
          "
          class="q-gutter-y-md"
          :aria-label="$t('endpointMappings.decision.title')"
          @submit="apply"
        >
          <section :aria-label="$t('endpointMappings.decision.previousPort')">
            <div class="text-weight-medium">{{ $t('endpointMappings.decision.previousPort') }}</div>
            <PlacementSearch
              :key="selectionEpoch"
              kind="port"
              :roots="[replacement.previous]"
              direct
              @select="select('previous', $event)"
            />
          </section>
          <q-input
            v-model="oldChannel"
            v-bind="control"
            stack-label
            inputmode="numeric"
            maxlength="4"
            :label="$t('endpointMappings.decision.previousChannel')"
            :placeholder="$t('endpointMappings.decision.entirePort')"
            :rules="channelRules"
            lazy-rules
          />
          <section :aria-label="$t('endpointMappings.decision.incomingPort')">
            <div class="text-weight-medium">{{ $t('endpointMappings.decision.incomingPort') }}</div>
            <PlacementSearch
              :key="selectionEpoch"
              kind="port"
              :roots="[replacement.replacement]"
              direct
              @select="select('replacement', $event)"
            />
          </section>
          <q-input
            v-model="incomingChannel"
            v-bind="control"
            stack-label
            inputmode="numeric"
            maxlength="4"
            :label="$t('endpointMappings.decision.incomingChannel')"
            :placeholder="$t('endpointMappings.decision.entirePort')"
            :rules="channelRules"
            lazy-rules
          />
          <q-select
            v-model="decision"
            v-bind="control"
            emit-value
            map-options
            :label="$t('endpointMappings.decision.field')"
            :options="decisions"
          />
          <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
            error
          }}</q-banner>
          <q-btn
            v-bind="button"
            type="submit"
            unelevated
            :label="$t('endpointMappings.decision.apply')"
          />
        </q-form>

        <q-list v-if="rows.length" bordered separator class="rounded-borders">
          <q-item
            v-for="(pair, index) in rows"
            :key="`${key(pair.previous)}/${pair.previousChannel}`"
          >
            <q-item-section class="text-break">
              <q-item-label>{{
                $t('endpointMappings.pair', {
                  previous: name(pair.previous, pair.previousChannel),
                  incoming: pair.replacement
                    ? name(pair.replacement, pair.replacementChannel)
                    : $t('endpointMappings.unmapped'),
                  decision: enumLabel(Decision, pair.decision),
                })
              }}</q-item-label>
            </q-item-section>
            <q-item-section v-if="editable" side>
              <q-btn
                flat
                dense
                no-caps
                color="negative"
                :aria-label="
                  $t('endpointMappings.removeNumbered', { number: page * PAGE_SIZE + index + 1 })
                "
                :label="$t('endpointMappings.remove')"
                @click="remove(page * PAGE_SIZE + index)"
              />
            </q-item-section>
          </q-item>
        </q-list>
        <div v-if="replacement.endpoints.length > PAGE_SIZE" class="row q-gutter-sm">
          <q-btn
            v-bind="button"
            flat
            :disable="page === 0"
            :label="$t('endpointMappings.previousPage')"
            @click="page--"
          />
          <q-btn
            v-bind="button"
            flat
            :disable="(page + 1) * PAGE_SIZE >= replacement.endpoints.length"
            :label="$t('endpointMappings.nextPage')"
            @click="page++"
          />
        </div>
      </div>
    </q-expansion-item>
  </q-card>
</template>
