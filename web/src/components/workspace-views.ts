import { model } from './api';

/** The presentations of the inventory in the order they are offered. */
export const workspaceViews = [
  { view: model.View.OVERVIEW, name: 'overview', icon: 'o_dashboard' },
  { view: model.View.NETWORK, name: 'network', icon: 'o_lan' },
  { view: model.View.HARDWARE, name: 'hardware', icon: 'o_dns' },
  { view: model.View.VIRTUALIZATION, name: 'virtualization', icon: 'o_memory' },
  { view: model.View.SERVICES, name: 'services', icon: 'o_layers' },
] as const;
