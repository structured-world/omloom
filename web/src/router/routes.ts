import type { RouteRecordRaw } from 'vue-router';

// The selected view, scope and object live in the query, so one page keeps
// open drafts while a person moves between them.
const routes: RouteRecordRaw[] = [
  { path: '/:pathMatch(.*)*', component: () => import('@/pages/WorkspacePage.vue') },
];

export default routes;
