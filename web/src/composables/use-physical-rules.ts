import { useI18n } from 'vue-i18n';
import { LAST_CHANNEL, MAX_CHANNELS, parseChannels } from '@/components/channel-list';
import { micrometres, nonnegativeMicrometres, signedMicrometres } from '@/components/physical-units';

const MEASUREMENTS = { length: micrometres, margin: nonnegativeMicrometres, coordinate: signedMicrometres };
const MAX_QUANTITY = (1n << 63n) - 1n;

/** Checks of measurements and counts that physical forms share. */
export function usePhysicalRules() {
  const { t } = useI18n();
  const measurement = (kind: keyof typeof MEASUREMENTS) => [(value: string | null) => {
    try {
      MEASUREMENTS[kind](value ?? '');
      return true;
    } catch (failure) {
      return t(failure instanceof RangeError ? 'physical.rules.tooLarge' : `physical.rules.${kind}`);
    }
  }];
  return {
    length: measurement('length'),
    margin: measurement('margin'),
    coordinate: measurement('coordinate'),
    /** Empty means unknown; zero is a recorded value. */
    quantity: [(value: string | null) => {
      if (!value) return true;
      if (!/^(0|[1-9]\d*)$/.test(value)) return t('physical.rules.quantity');
      return BigInt(value) <= MAX_QUANTITY || t('physical.rules.quantityTooLarge');
    }],
    channels: [(value: string | null) => parseChannels(value ?? '') !== undefined || t('physical.rules.channels', { most: MAX_CHANNELS, last: LAST_CHANNEL })]
  };
}
