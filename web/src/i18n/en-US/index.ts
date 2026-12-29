import addressPrefix from './address-prefix';
import assetEditor from './asset-editor';
import commonFact from './common-fact';
import equipmentField from './equipment-field';
import observeHypervisor from './observe-hypervisor';
import physicalMaterials from './physical-materials';
import placement from './placement';
import workspace from './workspace';

export default {
  addressPrefix,
  assetEditor,
  commonFact,
  equipmentField,
  observeHypervisor,
  physicalMaterials,
  placement,
  workspace,
  dialog: {
    close: 'Close dialog'
  },
  live: {
    changed: 'The inventory changed after this page was read.',
    changedDuringInput: 'The inventory changed. Your input is kept; review it before saving.',
    connectionLost: 'Connection lost. This page may be out of date. Reconnecting…',
    show: 'Show current inventory'
  }
};
