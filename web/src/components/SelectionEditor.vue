<script setup lang="ts">
import { ref } from 'vue';
import Dialog from './FormDialog.vue';

const props = defineProps<{
  title: string;
  options: { id: string; name: string }[];
  selected: string[];
  allowEmpty: boolean;
}>();
const emit = defineEmits<{ close: []; apply: [selected: string[]] }>();
const draft = ref([...props.selected]);
</script>

<template>
  <Dialog :title="title" @close="emit('close')">
    <q-form @submit="emit('apply', draft)">
      <q-card-section>
        <p class="text-grey-8">
          {{ $t(allowEmpty ? 'selectionEditor.emptyIncludesAll' : 'selectionEditor.oneRequired') }}
        </p>
        <div role="group" class="row text-break" :aria-label="title">
          <div v-for="{ id, name } in options" :key="id" class="col-12 col-sm-6">
            <q-checkbox v-model="draft" :val="id" :label="name" />
          </div>
        </div>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          v-if="allowEmpty"
          flat
          rounded
          no-caps
          color="primary"
          :label="$t('selectionEditor.clear')"
          @click="draft = []"
        />
        <q-btn
          flat
          rounded
          no-caps
          color="primary"
          :label="$t('selectionEditor.cancel')"
          @click="emit('close')"
        />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="!allowEmpty && !draft.length"
          :label="$t('selectionEditor.apply')"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
