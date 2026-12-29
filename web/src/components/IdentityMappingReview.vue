<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { AssetKind, display, identityName } from './api';
import { duplicateOf, prefixChanges, retainedOf, type IdentityDraft } from './identity-mapping';

const props = defineProps<{ draft: IdentityDraft; number: number; network: boolean }>();
const { t } = useI18n();

const duplicate = computed(() => duplicateOf(props.draft));
const retained = computed(() => retainedOf(props.draft));
const outcome = computed(() => ({
  duplicate: identityName(duplicate.value?.item, duplicate.value?.domainFields),
  retained: identityName(retained.value?.item, retained.value?.domainFields),
}));
const changes = computed(() =>
  retained.value?.item?.kind === AssetKind.PREFIX ? prefixChanges(props.draft) : [],
);
const allocation = computed(() => {
  const owns = (fields: { name: string }[] | undefined) =>
    fields?.some((field) => field.name === 'address_space');
  if (owns(duplicate.value?.domainFields)) return 'moves';
  return owns(retained.value?.domainFields) ? 'stays' : 'none';
});
const decisions = computed(() =>
  (duplicate.value?.item?.fields ?? []).map(({ name }) => {
    const choice = props.draft.fields[name] ?? 'retained';
    const owner = choice === 'duplicate' ? duplicate.value : retained.value;
    return t(`identityCorrection.review.${choice}`, {
      field: name,
      value: display(owner?.item?.fields.find((field) => field.name === name)),
    });
  }),
);
const unknown = computed(() => t('identityCorrection.unknown'));
</script>

<template>
  <q-card
    tag="section"
    flat
    bordered
    class="text-break"
    :aria-label="$t('identityCorrection.review.label', { number })"
  >
    <q-card-section class="q-gutter-y-md">
      <h4>{{ $t('identityCorrection.review.layer', { number }) }}</h4>
      <p>{{ $t('identityCorrection.mapping.outcome', outcome) }}</p>
      <section v-if="changes.length" :aria-label="$t('identityCorrection.prefix.label')">
        <h5>{{ $t('identityCorrection.prefix.title') }}</h5>
        <q-list bordered separator class="rounded-borders">
          <q-item v-for="change in changes" :key="change.id">
            <q-item-section>
              <q-item-label caption>{{
                $t(`identityCorrection.prefix.fields.${change.id}`)
              }}</q-item-label>
              <q-item-label>{{
                $t('identityCorrection.prefix.before', { value: change.before?.shown ?? unknown })
              }}</q-item-label>
              <q-item-label>{{
                $t('identityCorrection.prefix.after', { value: change.after?.shown ?? unknown })
              }}</q-item-label>
              <q-expansion-item
                v-if="change.named"
                dense
                header-class="q-px-none"
                :label="$t('identityCorrection.prefix.exact')"
              >
                <q-item-label>{{
                  $t('identityCorrection.prefix.before', { value: change.before?.exact ?? unknown })
                }}</q-item-label>
                <q-item-label>{{
                  $t('identityCorrection.prefix.after', { value: change.after?.exact ?? unknown })
                }}</q-item-label>
              </q-expansion-item>
            </q-item-section>
          </q-item>
        </q-list>
        <p class="q-mt-sm">{{ $t(`identityCorrection.prefix.allocation.${allocation}`) }}</p>
      </section>
      <q-list dense>
        <q-item v-for="decision in decisions" :key="decision" class="q-px-none"
          ><q-item-section>{{ decision }}</q-item-section></q-item
        >
        <q-item v-for="(after, before) in draft.sources" :key="before" class="q-px-none"
          ><q-item-section>{{
            $t('identityCorrection.review.source', { before, after })
          }}</q-item-section></q-item
        >
        <q-item class="q-px-none"
          ><q-item-section>{{
            $t(
              network
                ? 'identityCorrection.review.participations'
                : 'identityCorrection.review.attachments',
              { count: draft.attachments.length },
            )
          }}</q-item-section></q-item
        >
      </q-list>
    </q-card-section>
  </q-card>
</template>
