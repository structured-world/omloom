<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { call, model, display, key, label } from './api';
import { useExclusive } from '@/composables/use-exclusive';

const MIN_SEARCH = 2;

const props = defineProps<{
  account: model.Item;
  /** The recorded binding to remove and the name of its resource; without it, a new one is chosen. */
  removal?: { link: model.AccountLink; name: string } | undefined;
  save: (link: model.AccountLink) => Promise<void>;
}>();
const emit = defineEmits<{ close: [] }>();
const { t } = useI18n();
const { busy, error, exclusively } = useExclusive();

const control = { outlined: true, dense: true };
const { MANAGED_RESOURCE, SERVICE, ENDPOINT, CONSUMER } = model.AccountLinkKind;
const roleName = (kind: model.AccountLinkKind) =>
  t(`account.bindings.roles.${model.AccountLinkKind[kind]}`);
const roles = [MANAGED_RESOURCE, SERVICE, ENDPOINT, CONSUMER].map((value) => ({
  value,
  label: roleName(value),
}));

const search = ref('');
const matches = ref<model.Item[]>();
const matchOptions = computed(
  () =>
    matches.value?.map((value) => ({
      value,
      label: t('account.bindings.match', { name: name(value), kind: label(value.kind) }),
    })) ?? [],
);
const chosen = ref<model.Item>();
const role = ref(MANAGED_RESOURCE);
const reviewing = ref(!!props.removal);
const link = computed(
  () =>
    props.removal?.link ??
    model.AccountLink.create({
      kind: role.value,
      ...(chosen.value?.target && { target: chosen.value.target }),
    }),
);
const resource = computed(() => props.removal?.name ?? name(chosen.value));
const title = computed(() =>
  t(reviewing.value ? 'account.bindings.reviewTitle' : 'account.bindings.add'),
);

function name(item: model.Item | undefined) {
  return (
    display(item?.fields.find((field) => field.name === 'name')) || item?.target?.assetId || ''
  );
}
function find() {
  return exclusively(async () => {
    const text = search.value.trim();
    if (text.length < MIN_SEARCH)
      throw Error(t('account.bindings.searchLength', { least: MIN_SEARCH }));
    const result = await call({
      oneofKind: 'query',
      query: model.Query.create({ search: text, limit: 10, columns: ['name'] }),
    });
    if (result.oneofKind !== 'page') throw Error(t('account.unavailable'));
    matches.value = result.page.items.filter(
      (item) => key(item.target) !== key(props.account.target),
    );
    chosen.value = undefined;
  });
}
function back() {
  error.value = '';
  if (props.removal) emit('close');
  else reviewing.value = false;
}
async function submit() {
  if (reviewing.value) await exclusively(() => props.save(link.value));
  else if (chosen.value) reviewing.value = true;
}
</script>

<template>
  <Dialog :title="title" @close="emit('close')">
    <q-form @submit="submit">
      <q-card-section class="q-gutter-y-md">
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <template v-if="reviewing">
          <section :aria-label="$t('account.bindings.context')" class="text-break">
            <h3>{{ $t('account.bindings.context') }}</h3>
            <p>{{ $t('account.bindings.pair', { account: name(account), resource }) }}</p>
            <p class="q-mb-none">
              {{
                $t(removal ? 'account.bindings.removing' : 'account.bindings.adding', {
                  role: roleName(link.kind),
                })
              }}
            </p>
          </section>
          <p class="text-grey-8">{{ $t('account.bindings.reviewHint') }}</p>
        </template>
        <template v-else>
          <p class="text-grey-8">{{ $t('account.bindings.hint') }}</p>
          <q-input
            v-model="search"
            v-bind="control"
            maxlength="256"
            :label="$t('account.bindings.search')"
            @keydown.enter.prevent="find"
          >
            <template #after>
              <q-btn
                flat
                rounded
                no-caps
                color="primary"
                :disable="busy"
                :label="$t('account.bindings.find')"
                @click="find"
              />
            </template>
          </q-input>
          <p v-if="matches && !matches.length" class="text-grey-8">
            {{ $t('account.bindings.noMatches') }}
          </p>
          <q-option-group
            v-else-if="matches"
            v-model="chosen"
            :options="matchOptions"
            class="text-break"
            :aria-label="$t('account.bindings.search')"
          />
          <q-select
            v-model="role"
            v-bind="control"
            emit-value
            map-options
            :options="roles"
            :label="$t('account.bindings.role')"
          />
        </template>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          v-if="reviewing"
          outline
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="$t('account.back')"
          @click="back"
        />
        <q-btn
          v-else
          flat
          rounded
          no-caps
          color="primary"
          :label="$t('account.close')"
          @click="emit('close')"
        />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          :color="removal ? 'negative' : 'primary'"
          :disable="busy || (!reviewing && !chosen)"
          :label="
            $t(
              !reviewing
                ? 'account.bindings.review'
                : removal
                  ? 'account.bindings.confirmRemoval'
                  : 'account.bindings.save',
            )
          "
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
