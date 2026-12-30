import { useI18n } from 'vue-i18n';
import { AssetKind as K, enumLabel, label, model } from '@/components/api';
import { nearestPlaces } from '@/services/nearest-places';

/** Words for what surrounds a listed resource: its owners, addresses and responsible party. */
export function useResourceContext() {
  const { t } = useI18n();

  const namesOf = (owners: model.OwnerContext[]) =>
    owners.map((owner) => owner.name || label(owner.kind));

  /** All known places around a resource, from the outermost; several owners are one step. */
  function placesOf(context: model.ItemContext | undefined): string[] {
    if (!context) return [];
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
    context: model.ItemContext | undefined,
    others: readonly (model.ItemContext | undefined)[] = [],
  ): string {
    const least = context?.alternativeOwners.length ? 1 : (context?.owners.length ?? 0);
    if (!least) return '';
    return nearestPlaces(placesOf(context), others.map(placesOf), least).join(' / ');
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

  function addresses(item: model.Item, context: model.ItemContext | undefined): string {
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
    return t('workspace.resource.addressUnknown');
  }

  return { placesOf, contextPath, ownerCaption, addresses };
}
