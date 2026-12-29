<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import TypedValue from './TypedValue.vue';
import { model, requestMessage, typedField } from './api';
import { useSoftwareFields } from '@/composables/use-software-fields';
import { useRules } from '@/composables/use-rules';
import { present } from '@/services/present';

const props = defineProps<{
  definitions: model.Definition[];
  predicates: model.Predicate[];
  responsibility?: model.ResponsibilityFilter | undefined;
}>();
const emit = defineEmits<{ close: []; apply: [model.Predicate[], model.ResponsibilityFilter?] }>();
const { t } = useI18n();
const { required } = useRules();
const softwareFields = useSoftwareFields();

const BUILT_IN = ['name', 'dns_name', 'description', 'serial'] as const;
const FACETS = [
  model.ResponsibilityFacet.CLAIMED_OWNER,
  model.ResponsibilityFacet.OPERATOR,
  model.ResponsibilityFacet.BENEFICIARY,
  model.ResponsibilityFacet.ACCOUNT_CONTROLLER,
];
const control = { outlined: true, dense: true };

const byResponsibility = ref(false);
const facet = ref(props.responsibility?.facet ?? model.ResponsibilityFacet.CLAIMED_OWNER);
const issuer = ref(props.responsibility?.issuer ?? '');
const subject = ref(props.responsibility?.subject ?? '');
const selected = ref('name');
const value = ref('');
const cleared = ref(false);
const error = ref('');

const facets = computed(() =>
  FACETS.map((option) => ({
    value: option,
    label: t(`responsibility.facets.${model.ResponsibilityFacet[option]}`),
  })),
);
const fields = computed(() => [
  ...BUILT_IN.map((id) => ({ id, name: t(`fields.${id}`), type: model.FieldType.TEXT })),
  ...softwareFields(),
  ...props.definitions.filter((definition) => !definition.retired),
]);
/** Company fields come last in a long list, so typing narrows it. */
const sought = ref('');
const offered = computed(() =>
  fields.value.filter(({ name }) => name.toLowerCase().includes(sought.value.toLowerCase())),
);
function seek(text: string, update: (change: () => void) => void) {
  update(() => {
    sought.value = text;
  });
}
const field = computed(() => fields.value.find(({ id }) => id === selected.value));

watch(selected, () => {
  value.value = '';
});

function apply() {
  if (byResponsibility.value) {
    emit(
      'apply',
      props.predicates,
      model.ResponsibilityFilter.create({
        facet: facet.value,
        issuer: issuer.value,
        subject: subject.value,
      }),
    );
    return;
  }
  try {
    if (!field.value) throw Error(t('filterEditor.unavailable'));
    const generation = props.definitions.find(({ id }) => id === selected.value)?.generation;
    const predicate = model.Predicate.create(
      present({
        field: selected.value,
        value: typedField(selected.value, field.value.type, value.value, cleared.value),
        definitionGeneration: generation,
      }),
    );
    emit('apply', [...props.predicates, predicate], props.responsibility);
  } catch (e) {
    error.value = requestMessage(e);
  }
}
</script>

<template>
  <Dialog :title="$t('filterEditor.title')" @close="emit('close')">
    <q-form @submit="apply">
      <q-card-section class="q-gutter-y-md">
        <q-checkbox v-model="byResponsibility" :label="$t('filterEditor.byResponsibility')" />
        <template v-if="byResponsibility">
          <q-select
            v-model="facet"
            v-bind="control"
            emit-value
            map-options
            :options="facets"
            :label="$t('filterEditor.facet')"
          />
          <q-input
            v-model="issuer"
            v-bind="control"
            maxlength="256"
            :label="$t('filterEditor.issuer')"
            :rules="required"
            lazy-rules
          />
          <q-input
            v-model="subject"
            v-bind="control"
            maxlength="256"
            :label="$t('filterEditor.subject')"
            :rules="required"
            lazy-rules
          />
          <p class="text-grey-8">{{ $t('filterEditor.responsibilityHint') }}</p>
        </template>
        <template v-else>
          <q-select
            v-model="selected"
            v-bind="control"
            use-input
            hide-selected
            fill-input
            input-debounce="0"
            emit-value
            map-options
            option-value="id"
            option-label="name"
            :options="offered"
            :label="$t('filterEditor.field')"
            @filter="seek"
          >
            <template #no-option>
              <q-item
                ><q-item-section class="text-grey-8">{{
                  $t('filterEditor.noField')
                }}</q-item-section></q-item
              >
            </template>
          </q-select>
          <q-checkbox v-model="cleared" :label="$t('filterEditor.cleared')" />
          <TypedValue
            v-if="field && !cleared"
            :key="selected"
            v-model="value"
            required
            :field="field"
            :label="$t('filterEditor.equals')"
          />
        </template>
        <p class="text-grey-8">{{ $t('filterEditor.hint') }}</p>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          flat
          rounded
          no-caps
          color="primary"
          :label="$t('filterEditor.cancel')"
          @click="emit('close')"
        />
        <q-btn
          v-if="responsibility"
          outline
          rounded
          no-caps
          color="primary"
          :label="$t('filterEditor.removeResponsibility')"
          @click="emit('apply', predicates)"
        />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :label="$t('filterEditor.apply')"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
