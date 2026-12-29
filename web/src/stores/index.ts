import { defineStore } from '#q-app';
import { createPinia } from 'pinia';

// Memory only: reads, drafts and access data never enter browser storage.
export default defineStore(() => createPinia());
