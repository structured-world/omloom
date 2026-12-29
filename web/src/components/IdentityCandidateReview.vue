<script setup lang="ts">
import { computed } from 'vue';
import { display, key, label, type AssetRef, type Field, type model } from './api';
import { factName } from './equipment-fields';

const props = defineProps<{ finding: model.HostFinding; candidates: model.Item[] }>();
const emit = defineEmits<{ confirm: [value: model.Item] }>();

const names = computed(() => [
  ...new Set(
    [...props.finding.fields, ...props.candidates.flatMap((candidate) => candidate.fields)].map(
      (field) => field.name,
    ),
  ),
]);
const value = (fields: Field[], name: string) => fields.find((field) => field.name === name);
const address = (target: AssetRef) =>
  `#/?asset=${encodeURIComponent(target.assetId)}&incarnation=${encodeURIComponent(target.incarnation)}`;
</script>

<template>
  <section :aria-label="$t('identityCandidate.label')">
    <h4>{{ $t('identityCandidate.title') }}</h4>
    <p>{{ $t('identityCandidate.hint') }}</p>
    <div class="row q-col-gutter-md">
      <div v-for="candidate in candidates" :key="key(candidate.target)" class="col-12 col-sm-6">
        <q-card tag="article" flat bordered class="text-break">
          <q-card-section class="q-gutter-y-sm">
            <h5>
              {{
                $t('identityCandidate.candidate', {
                  kind: label(candidate.kind),
                  name: display(value(candidate.fields, 'name')),
                })
              }}
            </h5>
            <p>
              {{
                $t('identityCandidate.exact', {
                  id: candidate.target?.assetId,
                  incarnation: candidate.target?.incarnation,
                })
              }}
            </p>
            <a
              v-if="candidate.target"
              :href="address(candidate.target)"
              target="_blank"
              rel="noopener"
              >{{ $t('identityCandidate.inspect') }}</a
            >
            <q-list dense>
              <q-item v-for="name in names" :key="name" class="q-px-none">
                <q-item-section>
                  <q-item-label class="text-weight-medium">{{ factName(name) }}</q-item-label>
                  <q-item-label>{{
                    $t('identityCandidate.observed', {
                      value: value(finding.fields, name)
                        ? display(value(finding.fields, name))
                        : $t('identityCandidate.unknown'),
                    })
                  }}</q-item-label>
                  <q-item-label>{{
                    $t('identityCandidate.declared', {
                      value: value(candidate.fields, name)
                        ? display(value(candidate.fields, name))
                        : $t('identityCandidate.unavailable'),
                    })
                  }}</q-item-label>
                </q-item-section>
              </q-item>
            </q-list>
          </q-card-section>
          <q-card-actions>
            <q-btn
              outline
              rounded
              no-caps
              color="primary"
              :label="$t('identityCandidate.confirm')"
              @click="emit('confirm', candidate)"
            />
          </q-card-actions>
        </q-card>
      </div>
    </div>
  </section>
</template>
