import account from './account';
import addressBinding from './address-binding';
import addressDelta from './address-delta';
import addressPrefix from './address-prefix';
import assetEditor from './asset-editor';
import availability from './availability';
import bindingCheck from './binding-check';
import bulkEditor from './bulk-editor';
import cableEnds from './cable-ends';
import commonFact from './common-fact';
import containerRecording from './container-recording';
import containerRecreation from './container-recreation';
import endpointMappings from './endpoint-mappings';
import equipmentField from './equipment-field';
import exportDialog from './export-dialog';
import fields from './fields';
import filterEditor from './filter-editor';
import hostImport from './host-import';
import hostNetwork from './host-network';
import identityCandidate from './identity-candidate';
import identityCorrection from './identity-correction';
import identityEvidence from './identity-evidence';
import importEditor from './import-editor';
import locatorInput from './locator-input';
import memberEditor from './member-editor';
import networkEditor from './network-editor';
import networkTopology from './network-topology';
import observeHypervisor from './observe-hypervisor';
import ownerRequest from './owner-request';
import physical from './physical';
import physicalFacts from './physical-facts';
import physicalMaterials from './physical-materials';
import physicalOffers from './physical-offers';
import physicalPlanner from './physical-planner';
import physicalPositions from './physical-positions';
import physicalScene from './physical-scene';
import placement from './placement';
import powerPaths from './power-paths';
import receivedDevice from './received-device';
import relationEditor from './relation-editor';
import replacementReview from './replacement-review';
import requirements from './requirements';
import resourceDetails from './resource-details';
import responsibility from './responsibility';
import rules from './rules';
import schemaEditor from './schema-editor';
import segmentEditor from './segment-editor';
import segmentPanel from './segment-panel';
import selectedRequirements from './selected-requirements';
import selectionEditor from './selection-editor';
import typedValue from './typed-value';
import values from './values';
import viewEditor from './view-editor';
import vmPlacement from './vm-placement';
import workspace from './workspace';

export default {
  account,
  addressBinding,
  addressDelta,
  addressPrefix,
  assetEditor,
  availability,
  bindingCheck,
  bulkEditor,
  cableEnds,
  commonFact,
  containerRecording,
  containerRecreation,
  endpointMappings,
  equipmentField,
  exportDialog,
  fields,
  filterEditor,
  hostImport,
  hostNetwork,
  identityCandidate,
  identityCorrection,
  identityEvidence,
  importEditor,
  locatorInput,
  memberEditor,
  networkEditor,
  networkTopology,
  observeHypervisor,
  ownerRequest,
  physical,
  physicalFacts,
  physicalMaterials,
  physicalOffers,
  physicalPlanner,
  physicalPositions,
  physicalScene,
  placement,
  powerPaths,
  receivedDevice,
  relationEditor,
  replacementReview,
  requirements,
  resourceDetails,
  responsibility,
  rules,
  schemaEditor,
  segmentEditor,
  segmentPanel,
  selectedRequirements,
  selectionEditor,
  typedValue,
  values,
  viewEditor,
  vmPlacement,
  workspace,
  dialog: {
    close: 'Close dialog',
  },
  notFound: {
    title: 'Page not found',
    hint: 'This address does not name a page of the workspace.',
    open: 'Open the workspace',
  },
  live: {
    changed: 'The inventory changed after this page was read.',
    changedDuringInput: 'The inventory changed. Your input is kept; review it before saving.',
    connectionLost: 'Connection lost. This page may be out of date. Reconnecting…',
    show: 'Show current inventory',
    recorded: {
      hint: 'These fields were also changed elsewhere. Saving records your values.',
      value: '{field} is now recorded as: {value}',
      empty: 'not recorded',
      yes: 'Yes',
      no: 'No',
      use: 'Use recorded value',
      useFor: 'Use recorded value for {field}',
    },
  },
  request: {
    failed: 'The request could not be completed.',
    denied: 'This request is unavailable or outside your current permissions.',
    evidenceCount: 'The evidence continuation exceeds the supported source count.',
    evidenceUnavailable: 'The remaining evidence is unavailable. Retry the check.',
    evidenceChanged: 'The evidence no longer matches this question. Retry the check.',
  },
};
