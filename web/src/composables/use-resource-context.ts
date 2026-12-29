import { useI18n } from 'vue-i18n';
import { AssetKind as K, enumLabel, label, model } from '@/components/api';

/** Words for what surrounds a listed resource: its owners, addresses and responsible party. */
export function useResourceContext() {
  const { t } = useI18n();

  function contextPath(context: model.ItemContext | undefined): string {
    const names = (owners: model.OwnerContext[], separator: string) =>
      owners.map((owner) => owner.name || label(owner.kind)).join(separator);
    if (context?.alternativeOwners.length) {
      return t('workspace.resource.ownersShared', {
        names: names(context.alternativeOwners, ' · '),
      });
    }
    return names(context?.owners ?? [], ' / ');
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

  return { contextPath, ownerCaption, addresses };
}
