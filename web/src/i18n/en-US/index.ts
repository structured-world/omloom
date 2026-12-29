import addressPrefix from './address-prefix';
import assetEditor from './asset-editor';
import availability from './availability';
import bindingCheck from './binding-check';
import commonFact from './common-fact';
import endpointMappings from './endpoint-mappings';
import equipmentField from './equipment-field';
import exportDialog from './export-dialog';
import identityCandidate from './identity-candidate';
import importEditor from './import-editor';
import observeHypervisor from './observe-hypervisor';
import physicalMaterials from './physical-materials';
import placement from './placement';
import powerPaths from './power-paths';
import requirements from './requirements';
import segmentPanel from './segment-panel';
import selectedRequirements from './selected-requirements';
import selectionEditor from './selection-editor';
import viewEditor from './view-editor';
import workspace from './workspace';

export default {
  addressPrefix,
  assetEditor,
  availability,
  bindingCheck,
  commonFact,
  endpointMappings,
  equipmentField,
  exportDialog,
  identityCandidate,
  importEditor,
  observeHypervisor,
  physicalMaterials,
  placement,
  powerPaths,
  requirements,
  segmentPanel,
  selectedRequirements,
  selectionEditor,
  viewEditor,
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
