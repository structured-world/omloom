import {
  FieldType,
  EvaluateRequirements,
  RequirementGroupKind,
  type Request,
  type FieldRequirement,
  type Item,
  type Reply,
  type WorkingContext,
} from '../generated/omloom/v1/workspace';
import {
  AssetKind,
  NullValue,
  type Field,
  type AssetRef,
  type EquipmentAlternative,
  type EquipmentAlternatives,
  type EquipmentClaim,
  type EquipmentExclusion,
  type EquipmentReference,
  type QuantityRange,
} from '../generated/omloom/v1/contracts';
import { send as page } from '../services/workspace-client';
import { i18n } from '../services/i18n';
import { RefusedInput } from '../services/refused-input';
import { factName } from './equipment-fields';
import { softwareChoiceLabel } from './software-fields';
export * as model from '../generated/omloom/v1/workspace';
export {
  AssetKind,
  RelationKind,
  NullValue,
  OperationState,
  EffectOutcome,
} from '../generated/omloom/v1/contracts';
export type { Field, AssetRef, Relation } from '../generated/omloom/v1/contracts';

const { t } = i18n.global;

export async function call(
  command: Request['command'],
  working?: WorkingContext,
  abort?: AbortSignal,
): Promise<Reply['result']> {
  const response = await page(command, working, abort);
  if (
    command.oneofKind !== 'evaluateRequirements' ||
    command.evaluateRequirements.cursor !== undefined ||
    response.oneofKind !== 'requirementEvaluation'
  )
    return response;
  const evaluation = response.requirementEvaluation;
  // Publish only complete evidence. The server rejects continuations when
  // authority, values, freshness decisions or the question's context change.
  for (let pages = 0; evaluation.next !== undefined; pages++) {
    if (pages >= 2048) throw Error(t('request.evidenceCount'));
    const reply = await page(
      {
        oneofKind: 'evaluateRequirements',
        evaluateRequirements: { ...command.evaluateRequirements, cursor: evaluation.next },
      },
      working,
    );
    if (reply.oneofKind !== 'requirementEvaluation') throw Error(t('request.evidenceUnavailable'));
    for (const node of reply.requirementEvaluation.results) {
      const original = evaluation.results.find((result) => result.node === node.node);
      if (!original) throw Error(t('request.evidenceChanged'));
      original.evidence.push(...node.evidence);
    }
    const { next } = reply.requirementEvaluation;
    if (next === undefined) delete evaluation.next;
    else evaluation.next = next;
  }
  return response;
}
export function isAccessFailure(error: unknown) {
  return (
    error instanceof Error &&
    'code' in error &&
    (error.code === 'PERMISSION_DENIED' || error.code === 'NOT_FOUND')
  );
}
export async function evaluateFieldGroup(
  fields: FieldRequirement[],
  working: WorkingContext,
  options: {
    retryAnchors?: boolean;
    preferredAnchor?: string | undefined;
    onAccessFailure?: () => boolean | void;
  } = {},
) {
  const query = EvaluateRequirements.create({
    root: fields.length,
    nodes: [
      ...fields.map((field) => ({ expression: { oneofKind: 'field' as const, field } })),
      {
        expression: {
          oneofKind: 'group',
          group: {
            kind: RequirementGroupKind.ALL,
            minimum: 0,
            members: fields.map((_, index) => index),
          },
        },
      },
    ],
  });
  const preferred = options.preferredAnchor
    ? fields.find((field) => key(field.target) === options.preferredAnchor)?.target
    : undefined;
  const anchor = preferred ?? fields[0]?.target;
  if (anchor) query.anchor = anchor;
  let index = 0;
  let tried: Set<string> | undefined;
  for (;;) {
    try {
      const reply = await call(
        { oneofKind: 'evaluateRequirements', evaluateRequirements: query },
        working,
      );
      return { reply, anchor: key(query.anchor) };
    } catch (error) {
      if (
        !isAccessFailure(error) ||
        options.onAccessFailure?.() === false ||
        options.retryAnchors === false
      )
        throw error;
      // Only the anchor changes. Membership and the server's scope checks stay fixed.
      tried ??= new Set([key(query.anchor)]);
      while (index < fields.length && tried.has(key(fields[index]!.target))) index++;
      if (index === fields.length) throw error;
      const next = fields[index++]!.target;
      if (next) query.anchor = next;
      else delete query.anchor;
      tried.add(key(query.anchor));
    }
  }
}
/** Explains a failure, with every refused value that `isPlaced` does not say is explained elsewhere. */
export function requestMessage(
  error: unknown,
  isPlaced: (name: string) => boolean = () => false,
): string {
  if (!(error instanceof Error)) return t('request.failed');
  if ('code' in error && error.code === 'PERMISSION_DENIED') return t('request.denied');
  const corrections =
    error instanceof RefusedInput
      ? [...error.fields].filter(([name]) => !isPlaced(name)).map(([, description]) => description)
      : [];
  return [decoded(error.message), ...corrections].join(' ');
}
function decoded(message: string) {
  try {
    return decodeURIComponent(message);
  } catch {
    return message;
  }
}
export function text(name: string, value: string): Field {
  return { name, value: { oneofKind: 'text', text: value } };
}
export function typedField(name: string, type: FieldType, value: string, clear = false): Field {
  if (clear) return { name, value: { oneofKind: 'clear', clear: NullValue.NULL_VALUE } };
  if (type === FieldType.INTEGER) {
    if (!/^-?(0|[1-9][0-9]*)$/.test(value)) throw Error(t('values.integerRequired'));
    const integer = BigInt(value);
    if (integer < -9223372036854775808n || integer > 9223372036854775807n)
      throw Error(t('values.integerRange'));
    return { name, value: { oneofKind: 'integer', integer } };
  }
  if (type === FieldType.BOOLEAN) {
    if (value !== 'true' && value !== 'false') throw Error(t('values.flagRequired'));
    return { name, value: { oneofKind: 'flag', flag: value === 'true' } };
  }
  return text(name, value);
}
export function display(field: Field | undefined): string {
  if (field?.value.oneofKind === 'clear') return t('values.cleared');
  if (field?.value.oneofKind === 'text' && field.value.text === '') return t('values.empty');
  return field ? softwareChoiceLabel(field.name, input(field)) : '';
}
export function resourceName(item: Item | undefined, domain: Field[] | string = []): string {
  return (
    input(item?.fields.find((field) => field.name === 'name')) ||
    input(item?.fields.find((field) => field.name === 'cidr')) ||
    (typeof domain === 'string' ? domain : input(domain.find((field) => field.name === 'cidr')))
  );
}
export function identityName(item: Item | undefined, domain: Field[] | string = []): string {
  const name = input(item?.fields.find((field) => field.name === 'name'));
  if (name) return name;
  if (!item?.target) return '';
  return `${resourceName(item, domain) || label(item.kind)} (${item.target.assetId.slice(-8)})`;
}
/** Whether a given name reads like the label that another resource without a name gets above. */
export function readsAsAnother(name: string, target: AssetRef | undefined): boolean {
  const end = / \(([0-9a-f]{8})\)$/.exec(name)?.[1];
  return end !== undefined && end !== target?.assetId.slice(-8);
}
/** Quotes keep the parts of an opaque reference apart. */
function referenceLabel({ issuer, key, basis }: EquipmentReference): string {
  return t('values.claim.reference', {
    issuer: JSON.stringify(issuer),
    key: JSON.stringify(key),
    basis: JSON.stringify(basis),
  });
}
function quantityLabel(name: string, { lower, upper, scale, unit }: QuantityRange): string {
  const number = (n: bigint) => {
    const digits = n.toString().padStart(scale + 1, '0');
    return scale ? `${digits.slice(0, -scale)}.${digits.slice(-scale)}` : digits;
  };
  const bays = name === 'drive_bays';
  const shown = bays ? t('values.claim.bays') : unit;
  if (lower === undefined)
    return t('values.claim.atMost', {
      upper: upper === undefined ? '?' : number(upper),
      unit: shown,
    });
  if (upper === undefined)
    return t(bays ? 'values.claim.atLeastBays' : 'values.claim.atLeast', {
      lower: number(lower),
      unit: shown,
    });
  if (lower === upper) return t('values.claim.exact', { lower: number(lower), unit: shown });
  return t('values.claim.range', { lower: number(lower), upper: number(upper), unit: shown });
}
function sameAlternative(
  a: EquipmentAlternative | EquipmentExclusion,
  b: EquipmentAlternative | EquipmentExclusion,
) {
  if (a.reference && b.reference)
    return (
      a.reference.issuer === b.reference.issuer &&
      a.reference.key === b.reference.key &&
      a.reference.basis === b.reference.basis
    );
  return a.reference === undefined && b.reference === undefined && a.value === b.value;
}
function alternativesLabel(name: string, set: EquipmentAlternatives): string {
  const named = ({ value, reference }: EquipmentAlternative | EquipmentExclusion) =>
    reference ? `${value} [${referenceLabel(reference)}]` : value;
  const possible = set.candidates.map((candidate) => {
    const value = named(candidate);
    if (candidate.probabilityPpm !== undefined)
      return t('values.claim.probability', { value, percent: candidate.probabilityPpm / 10000 });
    if (candidate.scorePpm !== undefined)
      return t('values.claim.score', { value, score: candidate.scorePpm / 1000000 });
    return value;
  });
  const excluded = set.excluded.map((value) =>
    t('values.claim.excludedValue', {
      value: named(value),
      reason: value.reason,
      coverage: value.coverage,
    }),
  );
  const parts = [
    set.exhaustive
      ? t('values.claim.complete')
      : t('values.claim.incomplete', { fact: factName(name) }),
  ];
  if (excluded.length) parts.unshift(t('values.claim.excluded', { values: excluded.join('; ') }));
  if (possible.length) parts.unshift(t('values.claim.possible', { values: possible.join(', ') }));
  if (set.residualPpm !== undefined)
    parts.push(t('values.claim.residual', { percent: set.residualPpm / 10000 }));
  if (set.domain) parts.push(t('values.claim.domain', { domain: set.domain }));
  if (set.calibrationBasis)
    parts.push(t('values.claim.calibration', { basis: set.calibrationBasis }));
  if (
    set.candidates.some((candidate) =>
      set.excluded.some((value) => sameAlternative(candidate, value)),
    )
  )
    parts.push(t('values.claim.conflict'));
  return parts.join(' · ');
}
function claimLabel(name: string, { assertion }: EquipmentClaim): string {
  if (assertion.oneofKind === 'quantity') return quantityLabel(name, assertion.quantity);
  if (assertion.oneofKind === 'model')
    return t('values.claim.knownReference', { reference: referenceLabel(assertion.model) });
  if (assertion.oneofKind === 'alternatives')
    return alternativesLabel(name, assertion.alternatives);
  return t('values.claim.unresolved');
}
export function input(field: Field | undefined): string {
  if (!field) return '';
  const v = field.value;
  if (!v || !v.oneofKind) return '';
  if (v.oneofKind === 'clear') return '';
  if (v.oneofKind === 'text') return v.text;
  if (v.oneofKind === 'integer') return String(v.integer);
  if (v.oneofKind === 'equipment')
    return t('values.claim.withBasis', {
      value: claimLabel(field.name, v.equipment),
      basis: v.equipment.basis,
    });
  return String(v.flag);
}
export function key(target: AssetRef | undefined): string {
  return target ? `${target.assetId}/${target.incarnation}` : '';
}
export function enumLabel(names: Record<number, string>, value: number): string {
  const name = names[value];
  return name === undefined ? t('values.unknownNumber', { value }) : name.toLowerCase();
}
export function label(kind: number): string {
  return (
    AssetKind[kind]?.replace('ASSET_KIND_', '').toLowerCase().replaceAll('_', ' ') ??
    t('values.unavailable')
  );
}
export const kinds = Object.values(AssetKind).filter(
  (k): k is AssetKind => typeof k === 'number' && k !== AssetKind.UNSPECIFIED,
);
