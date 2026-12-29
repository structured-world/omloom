import { i18n } from '../services/i18n';

const equipment = [
  'manufacturer',
  'family',
  'generation',
  'model',
  'variant',
  'drive_bays',
  'drive_bus',
  'height',
  'width',
  'depth',
  'weight',
  'power_rating',
] as const;
export const equipmentFields: string[] = [...equipment];
const isEquipment = (name: string): name is (typeof equipment)[number] =>
  equipmentFields.includes(name);

/** Names a fact inside a sentence. A field the catalog does not know keeps the words of its identifier. */
export function factName(name: string): string {
  return isEquipment(name) ? i18n.global.t(`values.facts.${name}`) : name.replaceAll('_', ' ');
}
