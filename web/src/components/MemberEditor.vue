<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { call, model, display, key, AssetKind, type AssetRef } from './api';
import { useExclusive } from '@/composables/use-exclusive';
import { useRules, wholeNumber, type NumberInput } from '@/composables/use-rules';
import { present } from '@/services/present';

const props = defineProps<{
  detail: model.Detail;
  working: model.WorkingContext;
  removal?: model.Participant | undefined;
}>();
const emit = defineEmits<{ close: []; saved: [] }>();
const { t } = useI18n();
const { chosen: choiceRequired, within } = useRules();

const control = { outlined: true, dense: true };

const items = ref<model.Item[]>([]);
const next = ref<string>();
const loaded = ref(false);
const selected = ref<string | null>(null);
const priority = ref<NumberInput>(null);
const search = ref('');
const bounds = ref([...props.working.roots]);
const reviewed = ref<model.WorkingContext>();
const { busy, error, exclusively } = useExclusive();

const chosen = computed(() => items.value.find((item) => key(item.target) === selected.value));
const options = computed(() =>
  items.value.map((item) => ({
    value: key(item.target),
    label: `${title(item)} · ${item.target?.assetId.slice(-8)}`,
  })),
);
const context = computed(() =>
  [props.detail.item, props.detail.group, chosen.value].filter((item) => !!item),
);
const submitLabel = computed(() =>
  t(
    `memberEditor.${props.removal ? 'removal' : 'assignment'}.${reviewed.value ? 'confirm' : 'review'}`,
  ),
);
const isVrrp = props.detail.item?.fields.some(
  (field) => field.name === 'sharing' && display(field) === 'SHARED_USE_VRRP',
);

let generation = 0;
watch(
  [selected, priority],
  () => {
    generation++;
    reviewed.value = undefined;
  },
  { flush: 'sync' },
);

function title(item: model.Item) {
  return display(item.fields.find((field) => field.name === 'name'));
}

function load(cursor?: string) {
  return exclusively(async () => {
    reviewed.value = undefined;
    if (props.removal) {
      const reply = await call(
        {
          oneofKind: 'read',
          read: model.Read.create(present({ target: props.removal.interface })),
        },
        model.WorkingContext.create(present({ focus: props.removal.interface })),
      );
      if (reply.oneofKind !== 'detail' || !reply.detail.item)
        throw Error(t('memberEditor.errors.interface'));
      items.value = [reply.detail.item];
      selected.value = key(reply.detail.item.target);
      return;
    }
    const reply = await call({
      oneofKind: 'query',
      query: model.Query.create(
        present({
          roots: bounds.value,
          limit: 100,
          columns: ['name'],
          kinds: [AssetKind.INTERFACE],
          search: search.value,
          cursor,
        }),
      ),
    });
    if (reply.oneofKind !== 'page') throw Error(t('memberEditor.errors.interfaces'));
    items.value = reply.page.items;
    next.value = reply.page.next;
    selected.value = null;
    loaded.value = true;
  });
}
function widen() {
  bounds.value = [];
  return load();
}
onMounted(() => load());

function review() {
  return exclusively(async () => {
    reviewed.value = undefined;
    const turn = ++generation;
    if (!props.detail.item?.target || !chosen.value?.target)
      throw Error(t('memberEditor.errors.choose'));
    const roots = context.value
      .map((item) => item.target)
      .filter((target): target is AssetRef => !!target);
    const working = model.WorkingContext.create({
      roots: [...new Map(roots.map((target) => [key(target), target])).values()],
    });
    const reply = await call(
      { oneofKind: 'prepare', prepare: model.Prepare.create({ view: model.View.NETWORK }) },
      working,
    );
    if (reply.oneofKind !== 'actions') throw Error(t('memberEditor.errors.review'));
    if (turn === generation)
      reviewed.value = model.WorkingContext.create({
        ...working,
        expected: reply.actions.revision,
      });
  });
}
function save(working: model.WorkingContext) {
  return exclusively(async () => {
    const { detail, removal } = props;
    await call(
      {
        oneofKind: 'member',
        member: model.Member.create(
          present({
            address: detail.item?.target,
            expected: detail.item?.revision,
            expectedGroup: detail.group?.revision,
            interface: chosen.value?.target,
            priority: removal ? undefined : wholeNumber(priority.value),
            remove: !!removal,
          }),
        ),
      },
      working,
    );
    emit('saved');
  });
}
function submit() {
  return reviewed.value ? save(reviewed.value) : review();
}
</script>

<template>
  <Dialog
    :title="$t(`memberEditor.${removal ? 'removal' : 'assignment'}.title`)"
    @close="emit('close')"
  >
    <q-form @submit="submit">
      <q-card-section class="q-gutter-y-md">
        <p class="text-grey-8">{{ $t('memberEditor.hint') }}</p>
        <p v-if="detail.group" class="text-grey-8">{{ $t('memberEditor.groupHint') }}</p>
        <p v-if="removal">{{ $t('memberEditor.removal.hint') }}</p>
        <template v-else>
          <p>
            {{
              $t(bounds.length ? 'memberEditor.withinSelection' : 'memberEditor.acrossInventory')
            }}
          </p>
          <q-btn
            v-if="bounds.length"
            outline
            rounded
            no-caps
            color="primary"
            :disable="busy"
            :label="$t('memberEditor.widen')"
            @click="widen"
          />
          <q-input
            v-model="search"
            v-bind="control"
            maxlength="256"
            :label="$t('memberEditor.search')"
            @keydown.enter.prevent="load()"
          >
            <template #after>
              <q-btn
                flat
                rounded
                no-caps
                color="primary"
                :disable="busy"
                :label="$t('memberEditor.find')"
                @click="load()"
              />
            </template>
          </q-input>
          <q-select
            v-model="selected"
            v-bind="control"
            clearable
            emit-value
            map-options
            :options="options"
            :loading="busy"
            :label="$t('memberEditor.interface')"
            :hint="loaded && !items.length ? $t('memberEditor.none') : undefined"
            :rules="choiceRequired"
            lazy-rules
          />
          <q-btn
            v-if="next"
            flat
            rounded
            no-caps
            color="primary"
            :disable="busy"
            :label="$t('memberEditor.next')"
            @click="load(next)"
          />
          <q-input
            v-if="isVrrp"
            v-model.number="priority"
            v-bind="control"
            type="number"
            :label="$t('memberEditor.priority')"
            :rules="within(1, 255)"
            lazy-rules
          />
        </template>
        <section v-if="reviewed" :aria-label="$t('memberEditor.context.region')">
          <p>{{ $t('memberEditor.context.hint') }}</p>
          <q-list separator>
            <q-item v-for="(item, i) in context" :key="key(item.target) || i" class="q-px-none">
              <q-item-section class="text-break">
                <q-item-label>{{ title(item) }}</q-item-label>
                <q-item-label caption>{{ item.target?.assetId }}</q-item-label>
              </q-item-section>
            </q-item>
          </q-list>
        </section>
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
          :label="$t('memberEditor.cancel')"
          @click="emit('close')"
        />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy || !chosen"
          :label="submitLabel"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
