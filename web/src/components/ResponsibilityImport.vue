<script setup lang="ts">
import { ref } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { call, model, key } from './api';
import { useExclusive } from '@/composables/use-exclusive';
import { useRules } from '@/composables/use-rules';

/** The server refuses a larger request. */
const MAX_BYTES = 256 * 1024;

const props = defineProps<{ context: () => Promise<model.WorkingContext> }>();
const emit = defineEmits<{ close: []; saved: [] }>();
const { t } = useI18n();
const { required } = useRules();
const { busy, error, exclusively } = useExclusive();

const json = ref('');
const preview = ref<model.ResponsibilityTransferState>();
let reviewed: { transfer: model.ResponsibilityTransfer; working: model.WorkingContext } | undefined;

function parse() {
  if (new TextEncoder().encode(json.value).length > MAX_BYTES)
    throw Error(t('responsibility.transfer.tooLarge'));
  try {
    return model.ResponsibilityTransfer.fromJson(JSON.parse(json.value));
  } catch (e) {
    throw Error(
      t('responsibility.transfer.malformed', { reason: e instanceof Error ? e.message : '' }),
      { cause: e },
    );
  }
}
async function send(
  transfer: model.ResponsibilityTransfer,
  action: model.ResponsibilityAction,
  working: model.WorkingContext,
) {
  const entries = transfer.entries.map((entry) => ({ ...entry, action }));
  const result = await call(
    { oneofKind: 'responsibilityTransfer', responsibilityTransfer: { entries } },
    working,
  );
  if (result.oneofKind !== 'responsibilityTransfer') throw Error(t('responsibility.unavailable'));
  return result.responsibilityTransfer;
}
function review() {
  return exclusively(async () => {
    const transfer = parse();
    const working = await props.context();
    preview.value = await send(transfer, model.ResponsibilityAction.PREVIEW, working);
    reviewed = { transfer, working };
  });
}
function apply() {
  return exclusively(async () => {
    if (!reviewed) return;
    try {
      await send(reviewed.transfer, model.ResponsibilityAction.APPLY, reviewed.working);
    } catch (e) {
      preview.value = undefined;
      throw e;
    }
    emit('saved');
  });
}
</script>

<template>
  <Dialog :title="$t('responsibility.import')" @close="emit('close')">
    <q-form @submit="preview ? apply() : review()">
      <q-card-section class="q-gutter-y-md">
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <p class="text-grey-8">{{ $t('responsibility.transfer.hint') }}</p>
        <template v-if="preview">
          <p>{{ $t('responsibility.transfer.validated', { count: preview.entries.length }) }}</p>
          <q-list separator>
            <q-item
              v-for="(entry, i) in preview.entries"
              :key="key(entry.item?.target) || i"
              class="q-px-none"
            >
              <q-item-section class="text-break">
                <q-item-label>{{ entry.item?.target?.assetId }}</q-item-label>
                <q-item-label
                  v-for="value in entry.effective.filter((e) => e.party)"
                  :key="value.facet"
                  caption
                  >{{
                    $t('responsibility.editor.effective', {
                      facet: $t(`responsibility.facets.${model.ResponsibilityFacet[value.facet]}`),
                      value: value.party?.name,
                    })
                  }}</q-item-label
                >
              </q-item-section>
            </q-item>
          </q-list>
        </template>
        <q-input
          v-else
          v-model="json"
          outlined
          dense
          type="textarea"
          rows="12"
          :maxlength="MAX_BYTES"
          :label="$t('responsibility.transfer.json')"
          :rules="required"
          lazy-rules
        />
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          v-if="preview"
          outline
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="$t('responsibility.back')"
          @click="preview = undefined"
        />
        <q-btn
          v-else
          flat
          rounded
          no-caps
          color="primary"
          :label="$t('responsibility.cancel')"
          @click="emit('close')"
        />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="$t(preview ? 'responsibility.transfer.apply' : 'responsibility.transfer.review')"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
