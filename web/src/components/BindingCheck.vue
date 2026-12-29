<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import {
  call,
  model,
  key,
  requestMessage,
  RelationKind,
  enumLabel,
  type AssetRef,
  type Relation,
} from './api';
import { present } from '@/services/present';

const props = defineProps<{ target: AssetRef; working: model.WorkingContext }>();
const emit = defineEmits<{ configure: [check: model.EvaluateRequirements] }>();
const { t } = useI18n();

const bindings = ref<Relation[]>();
const selected = ref<string | null>(null);
const busy = ref(false);
const error = ref('');
const next = ref<string>();
const options = computed(() =>
  (bindings.value ?? []).map((binding, index) => ({
    value: binding.relationId,
    label: t('bindingCheck.binding', {
      number: index + 1,
      kind: enumLabel(RelationKind, binding.kind),
      revision: binding.revision.toString(),
    }),
  })),
);
let generation = 0;

watch(
  () => [key(props.target), props.working.expected],
  () => {
    generation++;
    bindings.value = undefined;
    selected.value = null;
    next.value = undefined;
    busy.value = false;
  },
);

async function load(cursor?: string) {
  if (busy.value) return;
  const turn = ++generation;
  busy.value = true;
  error.value = '';
  try {
    const result = await call(
      {
        oneofKind: 'read',
        read: model.Read.create(present({ target: props.target, relationsCursor: cursor })),
      },
      props.working,
    );
    if (result.oneofKind !== 'detail') throw Error(t('bindingCheck.unavailable'));
    if (turn !== generation) return;
    bindings.value = result.detail.relations;
    selected.value = null;
    next.value = result.detail.relationsNext;
  } catch (e) {
    if (turn === generation) error.value = requestMessage(e);
  } finally {
    if (turn === generation) busy.value = false;
  }
}
function configure() {
  const relation = bindings.value?.find((r) => r.relationId === selected.value);
  if (!relation) return;
  const { relationId, revision, from, to, kind } = relation;
  emit(
    'configure',
    model.EvaluateRequirements.create({
      anchor: props.target,
      nodes: [
        {
          expression: {
            oneofKind: 'binding',
            binding: present({ relationId, revision, from, to, kind }),
          },
        },
      ],
      root: 0,
    }),
  );
}
</script>

<template>
  <q-expansion-item header-class="q-px-none" :label="$t('bindingCheck.title')">
    <div class="q-gutter-y-sm">
      <p>{{ $t('bindingCheck.hint') }}</p>
      <div class="row q-gutter-sm">
        <q-btn
          outline
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="$t('bindingCheck.load')"
          @click="load()"
        />
        <q-btn
          v-if="next"
          flat
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="$t('bindingCheck.next')"
          @click="load(next)"
        />
      </div>
      <template v-if="bindings">
        <p v-if="!bindings.length">{{ $t('bindingCheck.none') }}</p>
        <q-select
          v-else
          v-model="selected"
          outlined
          dense
          emit-value
          map-options
          :label="$t('bindingCheck.required')"
          :options="options"
        />
        <q-btn
          outline
          rounded
          no-caps
          color="primary"
          :disable="!selected"
          :label="$t('bindingCheck.use')"
          @click="configure"
        />
      </template>
      <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
        error
      }}</q-banner>
    </div>
  </q-expansion-item>
</template>
