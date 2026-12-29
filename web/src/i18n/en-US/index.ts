import account from './account';
import addressBinding from './address-binding';
import addressPrefix from './address-prefix';
import assetEditor from './asset-editor';
import availability from './availability';
import bindingCheck from './binding-check';
import bulkEditor from './bulk-editor';
import commonFact from './common-fact';
import endpointMappings from './endpoint-mappings';
import equipmentField from './equipment-field';
import exportDialog from './export-dialog';
import fields from './fields';
import filterEditor from './filter-editor';
import hostNetwork from './host-network';
import identityCandidate from './identity-candidate';
import importEditor from './import-editor';
import locatorInput from './locator-input';
import memberEditor from './member-editor';
import networkEditor from './network-editor';
import observeHypervisor from './observe-hypervisor';
import ownerRequest from './owner-request';
import physicalMaterials from './physical-materials';
import placement from './placement';
import powerPaths from './power-paths';
import relationEditor from './relation-editor';
import requirements from './requirements';
import responsibility from './responsibility';
import rules from './rules';
import schemaEditor from './schema-editor';
import segmentEditor from './segment-editor';
import segmentPanel from './segment-panel';
import selectedRequirements from './selected-requirements';
import selectionEditor from './selection-editor';
import typedValue from './typed-value';
import viewEditor from './view-editor';
import vmPlacement from './vm-placement';
import workspace from './workspace';

export default {
  account,
  addressBinding,
  addressPrefix,
  assetEditor,
  availability,
  bindingCheck,
  bulkEditor,
  commonFact,
  endpointMappings,
  equipmentField,
  exportDialog,
  fields,
  filterEditor,
  hostNetwork,
  identityCandidate,
  importEditor,
  locatorInput,
  memberEditor,
  networkEditor,
  observeHypervisor,
  ownerRequest,
  physicalMaterials,
  placement,
  powerPaths,
  relationEditor,
  requirements,
  responsibility,
  rules,
  schemaEditor,
  segmentEditor,
  segmentPanel,
  selectedRequirements,
  selectionEditor,
  typedValue,
  viewEditor,
  vmPlacement,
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
