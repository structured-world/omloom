import { useI18n } from 'vue-i18n';
import { softwareFields } from '@/components/software-fields';

/** The built-in software and lifecycle fields with their names. */
export function useSoftwareFields() {
  const { t } = useI18n();
  return (allowed?: string[]) =>
    softwareFields(allowed).map((field) => ({ ...field, name: t(`fields.${field.id}`) }));
}
