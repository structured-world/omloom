import { useI18n } from 'vue-i18n';
import { AssetKind as K, enumLabel, key, label, model, type AssetRef } from '@/components/api';
import { distinctPart } from '@/services/distinct-text';
import { nearestPlaces } from '@/services/nearest-places';

/** What tells a resource from others of its name: all of it, and the few words that differ. */
export interface Distinction {
  full: string;
  brief: string;
}
/** Distinctions by the key of the resource. */
export type Distinctions = ReadonlyMap<string, Distinction>;

type Context = model.ItemContext | undefined;

/** Describes the owners in `contexts` that share their name with another owner there. */
export function ownerDistinctions(contexts: readonly Context[]): Distinctions {
  const owners = new Map<string, model.OwnerContext>();
  for (const context of contexts)
    for (const owner of [
      ...(context?.hostPlace ?? []),
      ...(context?.owners ?? []),
      ...(context?.alternativeOwners ?? []),
    ])
      if (owner.description) owners.set(key(owner.target), owner);
  const result = new Map<string, Distinction>();
  for (const [id, { name, description: full }] of owners) {
    const others = [...owners]
      .filter(([other, owner]) => other !== id && owner.name === name)
      .map(([, owner]) => owner.description);
    // Equal words would only pretend to tell the owners apart.
    if (!others.includes(full)) result.set(id, { full, brief: distinctPart(full, others) });
  }
  return result;
}

/**
 * What tells a listed resource from others that are called the same: its place where that
 * differs from all of `others`, else the end of its identity. Without others nothing.
 */
export function apartFrom(
  target: AssetRef | undefined,
  place: string,
  others: readonly string[],
): string {
  if (!others.length) return '';
  return place && !others.includes(place) ? place : (target?.assetId.slice(-8) ?? '');
}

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

  return { placesOf, contextPath, ownerCaption, knownAddresses, addresses };
}
