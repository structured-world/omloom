<script setup lang="ts">
import { useLiveInventory } from '@/composables/useLiveInventory';

useLiveInventory();
</script>

<template>
  <router-view />
</template>
