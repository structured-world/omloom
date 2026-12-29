<script setup lang="ts">
import { ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { call, model } from './api';
import { useFieldErrors } from '@/composables/use-field-errors';

const props = defineProps<{
  query: model.Query;
  identity: model.Identity;
  existing?: model.SavedView | undefined;
  layoutBlocked: boolean;
}>();
const emit = defineEmits<{ close: []; saved: [viewId: string | undefined, query: model.Query] }>();
const { t } = useI18n();

const name = ref(props.existing?.name ?? '');
const audiences = ref([...(props.existing?.audiences ?? [])]);
const editors = ref([...(props.existing?.editors ?? [])]);
/** The person has seen exactly this definition and its audience. */
const reviewed = ref(false);
const busy = ref(false);
const error = ref('');
const required = [(value: string) => !!value || t('viewEditor.nameRequired')];
const NAME = 'view.name';
const { fieldErrors, refuse, clear } = useFieldErrors(() => [NAME]);

watch(audiences, (selected) => {
  editors.value = editors.value.filter((team) => selected.includes(team));
});
watch(
  [name, audiences, editors],
  () => {
    reviewed.value = false;
  },
  { flush: 'sync' },
);

async function save(publish: boolean) {
  if (props.layoutBlocked || busy.value) return;
  const { existing, query } = props;
  busy.value = true;
  error.value = '';
  try {
    await call({
      oneofKind: 'saveView',
      saveView: model.SaveView.create({
        view: model.SavedView.create({
          ...existing,
          name: name.value,
          query,
          audiences: audiences.value,
          editors: editors.value,
        }),
        publish,
      }),
    });
    if (audiences.value.length && !publish) reviewed.value = true;
    else emit('saved', existing?.id, query);
  } catch (e) {
    error.value = refuse(e);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <Dialog :title="$t('viewEditor.title')" @close="emit('close')">
    <q-form @submit="save(reviewed)">
      <q-card-section class="q-gutter-y-md">
        <p class="text-grey-8">{{ $t('viewEditor.hint') }}</p>
        <q-input
          v-model="name"
          outlined
          dense
          maxlength="100"
          :disable="busy"
          :label="$t('viewEditor.name')"
          :rules="required"
          lazy-rules
          :error="fieldErrors[NAME] ? true : null"
          :error-message="fieldErrors[NAME]"
          @update:model-value="clear(NAME)"
        />
        <div
          role="group"
          class="column items-start text-break"
          :aria-label="$t('viewEditor.audience')"
        >
          <div class="text-weight-medium">{{ $t('viewEditor.audience') }}</div>
          <p v-if="!audiences.length">{{ $t('viewEditor.personal') }}</p>
          <q-checkbox
            v-for="team in identity.teams"
            :key="team"
            v-model="audiences"
            :val="team"
            :label="team"
            :disable="busy"
          />
        </div>
        <div
          v-if="audiences.length"
          role="group"
          class="column items-start text-break"
          :aria-label="$t('viewEditor.editors')"
        >
          <div class="text-weight-medium">{{ $t('viewEditor.editors') }}</div>
          <q-checkbox
            v-for="team in audiences"
            :key="team"
            v-model="editors"
            :val="team"
            :label="$t('viewEditor.editor', { team })"
            :disable="busy"
          />
        </div>
        <q-banner v-if="reviewed" rounded class="bg-info text-dark">{{
          $t('viewEditor.review', { teams: audiences.join(', ') })
        }}</q-banner>
        <p v-if="layoutBlocked" role="status">{{ $t('viewEditor.layoutBlocked') }}</p>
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
          :label="$t('viewEditor.cancel')"
          @click="emit('close')"
        />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="layoutBlocked || busy"
          :label="$t(`viewEditor.${reviewed ? 'publish' : audiences.length ? 'preview' : 'save'}`)"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
