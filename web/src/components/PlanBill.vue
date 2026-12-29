<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { input, key, model, type AssetRef } from './api';
import { placementTarget } from './physical-plan';

const props = defineProps<{
  plan: model.PhysicalPlan;
  items: model.Item[];
  name: (target: AssetRef) => string | undefined;
  busy: boolean;
}>();
const emit = defineEmits<{ export: [] }>();
const { t } = useI18n();
const { PhysicalStepState: State } = model;

function used({ action }: model.PhysicalStep) {
  if (action.oneofKind === 'placement') return placementTarget(props.plan, action.placement);
  if (action.oneofKind === 'replacement') return action.replacement.replacement;
  return action.oneofKind === 'wiring' ? action.wiring.cable : undefined;
}
const lines = computed(() => {
  const found = new Map<string, { target: AssetRef; steps: model.PhysicalStep[] }>();
  const lineOf = (target: AssetRef) => {
    const line = found.get(key(target)) ?? { target, steps: [] };
    found.set(key(target), line);
    return line;
  };
  for (const step of props.plan.steps) {
    const target = used(step);
    if (target) lineOf(target).steps.push(step);
  }
  for (const { allocations } of props.plan.materials)
    for (const { item } of allocations) if (item) lineOf(item);
  return [...found.values()].map(({ target, steps }) => ({
    target,
    total: steps.length,
    reported: steps.filter((step) => step.state === State.RECORDED).length,
    reserved: steps.some((step) => step.state === State.RESERVED),
  }));
});
function describe(target: AssetRef) {
  const name = props.name(target) ?? t('physicalPlanner.nameUnavailable');
  const serial = props.items
    .find((item) => key(item.target) === key(target))
    ?.fields.find((field) => field.name === 'serial');
  return serial
    ? t('physicalPlanner.bill.serialized', { name, serial: input(serial) })
    : t('physicalPlanner.bill.single', { name });
}
</script>

<template>
  <section class="q-gutter-y-sm" :aria-label="$t('physicalPlanner.bill.region')">
    <h4 class="text-subtitle1 text-weight-medium q-my-none">
      {{ $t('physicalPlanner.bill.title') }}
    </h4>
    <p class="text-grey-8">{{ $t('physicalPlanner.bill.hint') }}</p>
    <q-list v-if="lines.length" separator>
      <q-item v-for="line in lines" :key="key(line.target)" class="q-px-none">
        <q-item-section class="text-break">
          <q-item-label>{{ describe(line.target) }}</q-item-label>
          <q-item-label v-if="line.total" caption>
            {{
              $t('physicalPlanner.bill.progress', { reported: line.reported, total: line.total })
            }}
            <template v-if="line.reserved">{{ $t('physicalPlanner.bill.reserved') }}</template>
          </q-item-label>
        </q-item-section>
      </q-item>
    </q-list>
    <q-btn
      v-if="plan.id"
      outline
      rounded
      no-caps
      color="primary"
      :disable="busy"
      :label="$t('physicalPlanner.bill.export')"
      @click="emit('export')"
    />
  </section>
</template>
