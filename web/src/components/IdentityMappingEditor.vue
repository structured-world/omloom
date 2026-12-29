<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { AssetKind, display, identityName, label } from './api';
import { factName } from './equipment-fields';
import {
  attachmentsOf,
  duplicateOf,
  relationName,
  retain,
  retainedOf,
  type IdentityDraft,
} from './identity-mapping';
import { useRules } from '@/composables/use-rules';

const props = defineProps<{
  number: number;
  network: boolean;
  removable: boolean;
  disable: boolean;
}>();
const emit = defineEmits<{ remove: [] }>();
const draft = defineModel<IdentityDraft>({ required: true });
const { t } = useI18n();
const rules = useRules();

const control = computed(() => ({ outlined: true, dense: true, disable: props.disable }));
const selection = computed(() => ({
  ...control.value,
  emitValue: true,
  mapOptions: true,
  lazyRules: true,
}));
const duplicate = computed(() => duplicateOf(draft.value));
const retained = computed(() => retainedOf(draft.value));
const attachments = computed(() => attachmentsOf(duplicate.value));
const identities = computed(() =>
  (['left', 'right'] as const).map((value) => {
    const subject = draft.value.pair[value];
    return { value, label: identityName(subject?.item, subject?.domainFields) };
  }),
);
const values = (name: string) => [
  {
    value: 'retained',
    label: t('identityCorrection.mapping.useRetained', {
      value: display(retained.value?.item?.fields.find((field) => field.name === name)),
    }),
  },
  {
    value: 'duplicate',
    label: t('identityCorrection.mapping.useDuplicate', {
      value: display(duplicate.value?.item?.fields.find((field) => field.name === name)),
    }),
  },
];
function keepRetained() {
  for (const field of duplicate.value?.item?.fields ?? [])
    draft.value.fields[field.name] = 'retained';
}
</script>

<template>
  <q-card
    tag="section"
    flat
    bordered
    class="text-break"
    :aria-label="$t('identityCorrection.mapping.label', { number })"
  >
    <q-card-section class="q-gutter-y-md">
      <h4>{{ label(draft.pair.left?.item?.kind ?? AssetKind.UNSPECIFIED) }}</h4>
      <q-select
        :model-value="draft.keep"
        v-bind="selection"
        :label="$t('identityCorrection.mapping.retained')"
        :options="identities"
        :rules="rules.chosen"
        @update:model-value="retain(draft, $event)"
      />
      <template v-if="draft.keep">
        <p>
          {{
            $t('identityCorrection.mapping.outcome', {
              duplicate: identityName(duplicate?.item),
              retained: identityName(retained?.item),
            })
          }}
        </p>
        <template v-if="duplicate?.item?.fields.length">
          <div>
            <q-btn
              outline
              rounded
              no-caps
              color="primary"
              :disable="disable"
              :label="$t('identityCorrection.mapping.keepAll')"
              @click="keepRetained"
            />
          </div>
          <q-select
            v-for="field in duplicate.item.fields"
            :key="field.name"
            v-model="draft.fields[field.name]"
            v-bind="selection"
            :label="$t('identityCorrection.mapping.value', { field: factName(field.name) })"
            :options="values(field.name)"
            :rules="rules.chosen"
          />
        </template>
        <template v-if="duplicate?.sources.length">
          <q-input
            v-for="source in duplicate.sources"
            :key="source"
            v-model="draft.sources[source]"
            v-bind="control"
            maxlength="80"
            :label="$t('identityCorrection.mapping.source', { source })"
          />
          <p class="text-grey-8">{{ $t('identityCorrection.mapping.sourceHint') }}</p>
        </template>
        <div v-if="attachments.length" class="column">
          <q-checkbox
            v-for="relation in attachments"
            :key="relation.relationId"
            v-model="draft.attachments"
            :val="relation.relationId"
            :disable="disable"
            :label="
              $t(
                network
                  ? 'identityCorrection.mapping.participation'
                  : 'identityCorrection.mapping.attachment',
                {
                  kind: relationName(relation.kind),
                  from: relation.from?.assetId,
                  to: relation.to?.assetId,
                },
              )
            "
          />
        </div>
      </template>
      <div v-if="removable">
        <q-btn
          flat
          rounded
          no-caps
          color="negative"
          :disable="disable"
          :label="$t('identityCorrection.mapping.remove')"
          @click="emit('remove')"
        />
      </div>
    </q-card-section>
  </q-card>
</template>
