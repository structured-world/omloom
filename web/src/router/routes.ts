import type { RouteRecordRaw } from 'vue-router';

// The selected view, scope and object live in the query, so one page keeps
// open drafts while a person moves between them.
const routes: RouteRecordRaw[] = [
  {
    path: '/',
    component: () => import('@/layouts/MainLayout.vue'),
    children: [{ path: '', component: () => import('@/pages/WorkspacePage.vue') }],
  },
  { path: '/:catchAll(.*)*', component: () => import('@/pages/ErrorNotFound.vue') },
];

export default routes;
