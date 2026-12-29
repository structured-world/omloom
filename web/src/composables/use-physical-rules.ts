import { useI18n } from 'vue-i18n';
import { requestMessage } from '@/components/api';
import { LAST_CHANNEL, MAX_CHANNELS, parseChannels } from '@/components/channel-list';
import {
  micrometres,
  nonnegativeMicrometres,
  signedMicrometres,
} from '@/components/physical-units';
import { halfUnits, RackGridError } from '@/components/rack-grid';

const MEASUREMENTS = {
  length: micrometres,
  margin: nonnegativeMicrometres,
  coordinate: signedMicrometres,
};
const MAX_QUANTITY = (1n << 63n) - 1n;

/** Checks of measurements and counts that physical forms share. */
export function usePhysicalRules() {
  const { t } = useI18n();
  /** Says what is wrong with positions and sizes that are valid only one by one. */
  function explain(failure: unknown) {
    if (failure instanceof RackGridError) return t(`physical.rack.${failure.reason}`);
    if (failure instanceof RangeError) return t('physical.rules.tooLarge');
    return requestMessage(failure);
  }
  const accepts = (read: (value: string) => bigint, refusal: (failure: unknown) => string) => [
    (value: string | null) => {
      try {
        read(value ?? '');
        return true;
      } catch (failure) {
        return refusal(failure);
      }
    },
  ];
  const measurement = (kind: keyof typeof MEASUREMENTS) =>
    accepts(MEASUREMENTS[kind], (failure) =>
      t(failure instanceof RangeError ? 'physical.rules.tooLarge' : `physical.rules.${kind}`),
    );
  return {
    explain,
    length: measurement('length'),
    margin: measurement('margin'),
    coordinate: measurement('coordinate'),
    rackUnit: accepts(halfUnits, explain),
    /** Empty means unknown; zero is a recorded value. */
    quantity: [
      (value: string | null) => {
        if (!value) return true;
        if (!/^(0|[1-9]\d*)$/.test(value)) return t('physical.rules.quantity');
        return BigInt(value) <= MAX_QUANTITY || t('physical.rules.quantityTooLarge');
      },
    ],
    channels: [
      (value: string | null) =>
        parseChannels(value ?? '') !== undefined ||
        t('physical.rules.channels', { most: MAX_CHANNELS, last: LAST_CHANNEL }),
    ],
  };
}
