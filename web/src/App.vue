<script setup lang="ts">
import { useLiveInventory } from '@/composables/use-live-inventory';

useLiveInventory();
</script>

<template>
  <router-view />
</template>
