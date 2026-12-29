import { useI18n } from 'vue-i18n';

/** A number field holds text or nothing until a number was typed into it. */
export type NumberInput = number | string | null;

export function wholeNumber(value: NumberInput): number | undefined {
  return typeof value === 'number' && Number.isInteger(value) ? value : undefined;
}

/** Checks that forms share, with messages that say what to enter. */
export function useRules() {
  const { t } = useI18n();
  return {
    // Without any rule a field would keep the error that an earlier rule left.
    optional: [() => true],
    required: [(value: string | null) => !!value || t('rules.required')],
    chosen: [
      (value: string | number | null | undefined) =>
        (value !== '' && value !== null && value !== undefined) || t('rules.choose'),
    ],
    future: [(value: string | null) => Date.parse(value ?? '') > Date.now() || t('rules.future')],
    within: (least: number, most: number) => [
      (value: NumberInput) => {
        const entered = wholeNumber(value);
        return (
          (entered !== undefined && entered >= least && entered <= most) ||
          t('rules.range', { least, most })
        );
      },
    ],
  };
}
