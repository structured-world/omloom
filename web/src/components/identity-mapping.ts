import {
  AssetKind,
  display,
  enumLabel,
  RelationKind,
  type Field,
  type model,
  type Relation,
} from './api';

type Side = 'left' | 'right';
/** What a person decided about one pair of records that describe the same resource. */
export interface IdentityDraft {
  pair: model.HostIdentityComparison;
  keep?: Side;
  /** The value kept for each field of the record that retires. */
  fields: Record<string, 'retained' | 'duplicate'>;
  /** The label kept for each source of the record that retires. */
  sources: Record<string, string>;
  attachments: string[];
}

const PHYSICAL = [
  RelationKind.HAS_PORT,
  RelationKind.CARRIES,
  RelationKind.INSTALLED_IN,
  RelationKind.CONNECTED_TO,
  RelationKind.ON,
];
const DOMAIN_FIELDS = ['cidr', 'address_space', 'link_scope', 'routing_context'] as const;

export function draftOf(pair: model.HostIdentityComparison, keep?: Side): IdentityDraft {
  const draft: IdentityDraft = { pair, fields: {}, sources: {}, attachments: [] };
  if (keep) retain(draft, keep);
  return draft;
}
/** Earlier decisions were about the other record, so they start again. */
export function retain(draft: IdentityDraft, keep: Side) {
  draft.keep = keep;
  draft.fields = {};
  draft.attachments = [];
  draft.sources = Object.fromEntries(
    (duplicateOf(draft)?.sources ?? []).map((source) => [source, source]),
  );
}
export function duplicateOf(draft: IdentityDraft): model.HostIdentitySubject | undefined {
  return draft.keep === 'left' ? draft.pair.right : draft.pair.left;
}
export function retainedOf(draft: IdentityDraft): model.HostIdentitySubject | undefined {
  return draft.keep === 'left' ? draft.pair.left : draft.pair.right;
}
/** Physical attachments and participations move only when a person confirms them. */
export function attachmentsOf(subject: model.HostIdentitySubject | undefined): Relation[] {
  return subject?.relations.filter((relation) => PHYSICAL.includes(relation.kind)) ?? [];
}
export function relationName(kind: RelationKind): string {
  return enumLabel(RelationKind, kind).replaceAll('_', ' ');
}
export function isNetworkIdentity(kind: AssetKind | undefined): boolean {
  return kind === AssetKind.PREFIX || kind === AssetKind.L2_DOMAIN;
}

/** A reference to another resource by its name; the exact reference stays available. */
export function domainDisplay(
  subject: model.HostIdentitySubject | undefined,
  field: Field,
): string {
  const name = subject?.domainLabels.find((value) => value.name === field.name);
  if (!name || field.value.oneofKind !== 'text') return display(field);
  const reference = field.value.text;
  return `${display(name)} (${reference.slice(0, reference.indexOf('/')).slice(-8)})`;
}

export interface PrefixChange {
  id: (typeof DOMAIN_FIELDS)[number];
  before: { shown: string; exact: string } | undefined;
  after: { shown: string; exact: string } | undefined;
  /** A name is shown, so the exact reference has to be readable too. */
  named: boolean;
}
export function prefixChanges(draft: IdentityDraft): PrefixChange[] {
  const destination = retainedOf(draft);
  const source = duplicateOf(draft);
  return DOMAIN_FIELDS.map((id) => {
    const before = destination?.domainFields.find((field) => field.name === id);
    // A successful preview checks compatibility; domain facts only fill missing values.
    const after = before ?? source?.domainFields.find((field) => field.name === id);
    const owner = before ? destination : source;
    return {
      id,
      before: before && { shown: domainDisplay(destination, before), exact: display(before) },
      after: after && { shown: domainDisplay(owner, after), exact: display(after) },
      named: [destination, owner].some((subject) =>
        subject?.domainLabels.some((field) => field.name === id),
      ),
    };
  });
}
