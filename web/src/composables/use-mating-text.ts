import { useI18n } from 'vue-i18n';
import { model } from '@/components/api';

const LABELS: Record<string, string> = {
  mating: 'physical.mating.title',
  'mating.profile.issuer': 'physical.mating.issuer',
  'mating.profile.key': 'physical.mating.contract',
  'mating.profile.basis': 'physical.mating.basis',
  'mating.role': 'physical.mating.side',
};

/** Names the fields of a mating declaration in a draft and the values it holds. */
export function useMatingText() {
  const { t } = useI18n();
  const { PhysicalMatingRole: Role } = model;
  const side = (role: model.PhysicalMatingRole) =>
    role === Role.UNSPECIFIED ? '' : t(`physical.mating.sides.${Role[role]}`);

  function matingLabel(path: string) {
    const known = LABELS[path];
    return known && t(known);
  }
  function matingText(path: string, value: unknown) {
    if (path === 'mating.role') return side(value as model.PhysicalMatingRole);
    if (path !== 'mating' || value === undefined) return undefined;
    const { profile, role } = value as model.PhysicalMating;
    return [profile?.issuer, profile?.key, profile?.basis, side(role)].filter(Boolean).join(' · ');
  }
  return { matingLabel, matingText };
}
