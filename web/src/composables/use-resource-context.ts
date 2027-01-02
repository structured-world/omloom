import { useI18n } from 'vue-i18n';
import {
  AssetKind as K,
  enumLabel,
  input,
  key,
  label,
  model,
  readsAsAnother,
  resourceName,
} from '@/components/api';
import { isNumbered } from '@/components/resource-place';
import { distinctPart } from '@/services/distinct-text';
import { nearestPlaces } from '@/services/nearest-places';
import { tellApart } from '@/services/told-apart';
import { tellSiblings, type Told } from '@/services/told-siblings';

/** What tells a resource from others of its name: all of it, and the few words that differ. */
export interface Distinction {
  full: string;
  brief: string;
  /** The person chose the resource where its identity was not shown. */
  unseen?: boolean;
}
/** What a choice brings along from where the identity was not shown, even when nothing told it. */
export const withoutIdentity = (words?: Distinction): Distinction => ({
  full: words?.full ?? '',
  brief: words?.brief ?? '',
  unseen: true,
});
/** Distinctions by the key of the resource. */
export type Distinctions = ReadonlyMap<string, Distinction>;

type Context = model.ItemContext | undefined;

/** Describes the owners in `contexts`, in the words that tell them from others of their name. */
export function ownerDistinctions(contexts: readonly Context[]): Distinctions {
  const owners = new Map<string, model.OwnerContext>();
  for (const context of contexts)
    for (const owner of [
      ...(context?.hostPlace ?? []),
      ...(context?.owners ?? []),
      ...(context?.alternativeOwners ?? []),
    ])
      owners.set(key(owner.target), owner);
  const listed = [...owners].map(([id, { target, name, description }]) => ({
    id,
    assetId: target?.assetId ?? '',
    name,
    words: description,
  }));
  const marks = tellApart(listed, (one, other) => one.name === other.name);
  const result = new Map<string, Distinction>();
  for (const [at, { id, name, words: full }] of listed.entries()) {
    if (!full) continue;
    const others = listed
      .filter((other) => other.id !== id && other.name === name && other.words)
      .map(({ words }) => words);
    // Equal words would only pretend to tell the owners apart.
    if (others.includes(full)) continue;
    const mark = marks[at];
    // The description reads like the identity of another one of its name.
    if (mark?.by === 'identity') result.set(id, { full: mark.words, brief: mark.words });
    else result.set(id, { full, brief: distinctPart(full, others) });
  }
  return result;
}

/** A listed resource with what is known around it. */
export interface ListedResource {
  key: string;
  item: model.Item;
  context: Context;
}
/**
 * What tells a resource from one without a name whose label reads like this name. That one is
 * listed far from here and perhaps not read yet, so the name alone decides.
 */
function ownMark({ item, context }: ListedResource): string {
  const name = resourceName(item);
  if (!readsAsAnother(name, item.target)) return '';
  const cidr = context?.prefixCidr;
  return cidr && !name.startsWith(`${cidr} (`) ? cidr : (item.target?.assetId.slice(-8) ?? '');
}
/** The words of a resource in its place, in full and as short as its neighbours allow. */
export const ownWords = ({ words, beside }: Pick<Told, 'words' | 'beside'>): Distinction => ({
  full: words,
  brief: distinctPart(words, beside),
});

/** Words for what surrounds a listed resource: its owners, addresses and responsible party. */
export function useResourceContext() {
  const { t } = useI18n();

  /** All known places around a resource, from the outermost; several owners are one step. */
  function placesOf(context: Context, distinctions: Distinctions): string[] {
    if (!context) return [];
    const namesOf = (owners: model.OwnerContext[]) =>
      owners.map((owner) => {
        const name = owner.name || label(owner.kind);
        const distinction = distinctions.get(key(owner.target));
        return distinction ? `${name} · ${distinction.brief}` : name;
      });
    if (context.alternativeOwners.length)
      return [
        t('workspace.resource.ownersShared', {
          names: namesOf(context.alternativeOwners).join(' · '),
        }),
      ];
    return namesOf([...context.hostPlace, ...context.owners]);
  }
  /**
   * The way from the enclosing host to the resource, with as much of what is around the
   * host as it takes to differ from the resources in `others`.
   */
  function contextPath(
    context: Context,
    others: readonly Context[],
    distinctions: Distinctions,
  ): string {
    const least = context?.alternativeOwners.length ? 1 : (context?.owners.length ?? 0);
    if (!least) return '';
    const places = (of: Context) => placesOf(of, distinctions);
    return nearestPlaces(places(context), others.map(places), least).join(' / ');
  }
  /** Resources of one name and what tells them apart, beside their places if those are shown. */
  function namesakes(entries: readonly ListedResource[], placesShown: boolean) {
    const owners = ownerDistinctions(entries.map(({ context }) => context));
    const siblings = entries.map((entry) => ({
      key: entry.key,
      assetId: entry.item.target?.assetId ?? '',
      kind: label(entry.item.kind),
      description: input(entry.item.fields.find(({ name }) => name === 'description')),
      mark: ownMark(entry),
      // An address space is no step of the way to a resource, so the path of an opened one could
      // not repeat it. Without places beside the rows, the words of the resource itself serve.
      places: placesShown || !isNumbered(entry.item.kind) ? placesOf(entry.context, owners) : [],
    }));
    const told = new Map(
      [...tellSiblings(siblings, placesShown)].map(([{ key: id, places }, it]) => [
        id,
        { ...it, places },
      ]),
    );
    return { owners, told, everywhere: siblings.map(({ places }) => places) };
  }

  function ownerCaption(context: model.ItemContext | undefined): string {
    if (!context) return t('workspace.resource.ownerNotLoaded');
    const owner = context.responsibility;
    if (!owner) return t('workspace.resource.ownershipRestricted');
    if (owner.party) return `${enumLabel(model.PartyKind, owner.party.kind)}: ${owner.party.name}`;
    if (owner.status === model.ResponsibilityStatus.UNKNOWN)
      return t('workspace.resource.ownerNotEstablished');
    return t('workspace.resource.owner', {
      status: enumLabel(model.ResponsibilityStatus, owner.status).replaceAll('_', ' '),
    });
  }

  /** Where a service listens or what an interface holds; empty while that is not known. */
  function knownAddresses(item: model.Item, context: Context): string {
    if (!context) return '';
    if (item.kind === K.SERVICE && context.endpoints.length) {
      const list = context.endpoints
        .map(
          ({ bind, port, protocol, family }) =>
            `${bind.includes(':') ? `[${bind}]` : bind}:${port}/${protocol}${bind === '*' ? ` (${family})` : ''}`,
        )
        .join(', ');
      return t('workspace.resource.endpoints', { list });
    }
    if (context.addresses.length)
      return t('workspace.resource.address', { list: context.addresses.join(', ') });
    return '';
  }
  function addresses(item: model.Item, context: Context): string {
    if (!context) return '';
    return knownAddresses(item, context) || t('workspace.resource.addressUnknown');
  }

  return { contextPath, namesakes, ownerCaption, knownAddresses, addresses };
}
