import { AssetKind as K } from './api';

const ADDRESSED: readonly number[] = [K.SERVICE, K.INTERFACE];
const EXECUTED: readonly number[] = [K.WORKLOAD, K.CONTAINER];

/** Listed with its addresses. */
export const isAddressed = (kind: number) => ADDRESSED.includes(kind);
/** Listed with the party responsible for it. */
export const isExecuted = (kind: number) => EXECUTED.includes(kind);
/** The row of such a resource names its place itself, whatever the list is grouped by. */
export const showsPlace = (kind: number) => isAddressed(kind) || isExecuted(kind);
