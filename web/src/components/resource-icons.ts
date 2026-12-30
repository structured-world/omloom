import { AssetKind as K } from './api';

const ICONS: Partial<Record<K, string>> = {
  [K.SITE]: 'o_location_city',
  [K.LOCATION]: 'o_place',
  [K.RACK]: 'o_view_day',
  [K.DEVICE]: 'o_dns',
  [K.PORT]: 'o_settings_ethernet',
  [K.INTERFACE]: 'o_settings_ethernet',
  [K.LAG]: 'o_settings_ethernet',
  [K.VIRTUAL_MACHINE]: 'o_computer',
  [K.CABLE]: 'o_cable',
  [K.POWER_FEED]: 'o_power',
  [K.STORAGE]: 'o_storage',
  [K.CLUSTER]: 'o_hub',
  [K.SERVICE]: 'o_miscellaneous_services',
  [K.SOFTWARE_INSTALLATION]: 'o_terminal',
  [K.SOFTWARE_PRODUCT]: 'o_apps',
  [K.SOFTWARE_RELEASE]: 'o_new_releases',
  [K.WORKLOAD]: 'o_work_outline',
  [K.CONTAINER]: 'o_inventory_2',
  [K.PHYSICAL_COMPONENT]: 'o_memory',
  [K.PHYSICAL_POSITION]: 'o_crop_landscape',
  [K.ADDRESS_SPACE]: 'o_lan',
  [K.PREFIX]: 'o_lan',
  [K.VRF]: 'o_alt_route',
  [K.VLAN]: 'o_lan',
  [K.L2_DOMAIN]: 'o_lan',
  [K.IP_ADDRESS]: 'o_tag',
  [K.ADDRESS_GROUP]: 'o_tag',
  [K.ADDRESS_REFERENCE]: 'o_tag',
  [K.DOMAIN]: 'o_language',
  [K.PROVIDER_ACCOUNT]: 'o_account_circle',
};

/** A picture beside the name; the kind itself is always available as text. */
export function resourceIcon(kind: K): string {
  return ICONS[kind] ?? 'o_category';
}
