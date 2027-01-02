<script setup lang="ts">
import AddressAllocation from '@/components/AddressAllocation.vue';
import HostNetwork from '@/components/HostNetwork.vue';
import IdentityCandidates from '@/components/IdentityCandidates.vue';
import LocalResources from '@/components/LocalResources.vue';
import ResourceEvidence from '@/components/ResourceEvidence.vue';
import ResourceRelations from '@/components/ResourceRelations.vue';
import ResourceSummary from '@/components/ResourceSummary.vue';
import ResourceNavigator from '@/components/ResourceNavigator.vue';
import WorkspacePath from '@/components/WorkspacePath.vue';
import HostImportEditor from '@/components/HostImportEditor.vue';
import CategoryNav from '@/components/CategoryNav.vue';
import InventoryTable from '@/components/InventoryTable.vue';
import NetworkSelectors from '@/components/NetworkSelectors.vue';
import SelectedResources from '@/components/SelectedResources.vue';
import WorkspaceActions from '@/components/WorkspaceActions.vue';
import { workspaceViews } from '@/components/workspace-views';
import { useBackCloses } from '@/composables/use-back-closes';
import {
  isBranch,
  useResourceNavigator,
  type LevelView,
  type ResourceEntry,
  type Scope,
} from '@/composables/use-resource-navigator';
import {
  ownerDistinctions,
  type Distinction,
  type Distinctions,
} from '@/composables/use-resource-context';
import { useSoftwareFields } from '@/composables/use-software-fields';
import { useWorkspaceWidth } from '@/composables/use-workspace-width';
import { useI18n } from 'vue-i18n';
import CurrentAddresses from '@/components/CurrentAddresses.vue';
import HostIdentityEvidence from '@/components/HostIdentityEvidence.vue';
import HostIdentityCompare from '@/components/HostIdentityCompare.vue';
import SegmentEditor from '@/components/SegmentEditor.vue';
import SegmentPanel from '@/components/SegmentPanel.vue';
import VmPlacement from '@/components/VmPlacement.vue';
import ResponsibilityPanel from '@/components/ResponsibilityPanel.vue';
import AccountPanel from '@/components/AccountPanel.vue';
import OwnerRequestEditor from '@/components/OwnerRequestEditor.vue';
import ContainerRecording from '@/components/ContainerRecording.vue';
import ContainerRecreationPanel from '@/components/ContainerRecreationPanel.vue';
import RequirementsPanel from '@/components/RequirementsPanel.vue';
import SelectedRequirements from '@/components/SelectedRequirements.vue';
import PhysicalFacts from '@/components/PhysicalFacts.vue';
import PhysicalPositions from '@/components/PhysicalPositions.vue';
import CableEnds from '@/components/CableEnds.vue';
import AvailabilityAccess from '@/components/AvailabilityAccess.vue';
import PhysicalOffers from '@/components/PhysicalOffers.vue';
import { equipmentFields, factName } from '@/components/equipment-fields';
import { storeToRefs } from 'pinia';
import {
  ref,
  shallowRef,
  computed,
  watch,
  watchEffect,
  onMounted,
  onUnmounted,
  nextTick,
  defineAsyncComponent,
} from 'vue';
const PowerPathsPanel = defineAsyncComponent(() => import('@/components/PowerPathsPanel.vue'));
const PhysicalPlanner = defineAsyncComponent(() => import('@/components/PhysicalPlanner.vue'));
const PhysicalScene = defineAsyncComponent(() => import('@/components/PhysicalScene.vue'));
const loadTopology = () => import('@/components/NetworkTopology.vue');
const NetworkTopology = defineAsyncComponent(loadTopology);
const spatial = ref(false);
const selectMode = ref(false);
import { useRoute, useRouter } from 'vue-router';
import type { LocationQuery, LocationQueryRaw, LocationQueryValue } from 'vue-router';
import AssetEditor from '@/components/AssetEditor.vue';
import SchemaEditor from '@/components/SchemaEditor.vue';
import ImportEditor from '@/components/ImportEditor.vue';
import ViewEditor from '@/components/ViewEditor.vue';
import NetworkEditor from '@/components/NetworkEditor.vue';
import MemberEditor from '@/components/MemberEditor.vue';
import FilterEditor from '@/components/FilterEditor.vue';
import BulkEditor from '@/components/BulkEditor.vue';
import RelationEditor from '@/components/RelationEditor.vue';
import AddressBinding from '@/components/AddressBinding.vue';
import SelectionEditor from '@/components/SelectionEditor.vue';
import ExportDialog from '@/components/ExportDialog.vue';
import { downloadCsv } from '@/components/csv-download';
import { focusedControl } from '@/services/focused-control';
import { giveFocus, watchDeparture, type Departure } from '@/services/given-focus';
import { present } from '@/services/present';
import { isIdentityEnd } from '@/services/told-apart';
import type { TreeNode } from '@/services/resource-tree';
import { useLiveInventoryStore } from '@/stores/live-inventory';
import { useWorkspaceStore } from '@/stores/workspace';
import {
  call,
  model,
  label,
  input,
  display,
  resourceName as resourceTitle,
  identityName as identityTitle,
  key,
  kinds,
  AssetKind as K,
  text,
  isAccessFailure,
  requestMessage,
  type AssetRef,
  type Relation,
} from '@/components/api';
const router = useRouter();
const route = useRoute();
const { t } = useI18n();
const { phone, compact } = useWorkspaceWidth();
const workspace = useWorkspaceStore();
const { identity, definitions, views, loading, navigationOpen } = storeToRefs(workspace);
const ownerRequestContext = ref<{ account?: AssetRef; target?: AssetRef }>();
const recordingContainer = ref<model.Item>();
const recordedContainer = ref<{ workload: AssetRef; instance: AssetRef }>();
const recreationPanel = ref<InstanceType<typeof ContainerRecreationPanel>>();
const responsibilityPanel = ref<InstanceType<typeof ResponsibilityPanel>>();
const accountPanel = ref<InstanceType<typeof AccountPanel>>();
const recreationIndicators = ref(new Set<string>());
const recreationIndicatorsIncomplete = ref(false);
const page = ref(model.Page.create());
const detail = ref<model.Detail>();
const error = ref('');
const notice = ref('');
const topologyPage = ref(model.Page.create());
const detailStale = ref(false);
const detailLoading = ref(false);
/** A list has arrived and is on the screen; a repeated read replaces it without clearing it first. */
const listed = ref(false);
/** Another resource is on its way. The panels of the shown one stay in sight but take no input. */
const detailLeaving = computed(
  () =>
    loading.value &&
    key(detail.value?.item?.target) !==
      key({
        assetId: String(route.query.asset ?? ''),
        incarnation: String(route.query.incarnation ?? ''),
      }),
);
const networkCursor = ref<string>();
const networkLoading = ref(false);
/** What the person may do in the shown view. Controls that need it are disabled while a read runs. */
const actions = ref(model.Actions.create());
const participantRemoval = ref<model.Participant>();
const editor = ref<
  | ''
  | 'asset'
  | 'schema'
  | 'import'
  | 'host-import'
  | 'host-refresh'
  | 'view'
  | 'network'
  | 'bulk'
  | 'relation'
  | 'member'
  | 'filter'
  | 'kinds'
  | 'columns'
  | 'binding'
>('');
const editing = ref<model.Item>();
const initialKind = computed(() =>
  query.value.kinds.length === 1
    ? (query.value.kinds[0] as K)
    : {
        [model.View.OVERVIEW]: K.DEVICE,
        [model.View.NETWORK]: K.ADDRESS_REFERENCE,
        [model.View.HARDWARE]: K.DEVICE,
        [model.View.VIRTUALIZATION]: K.VIRTUAL_MACHINE,
        [model.View.SERVICES]: K.SERVICE,
      }[query.value.view],
);
const kindOptions = kinds.map((k) => ({ id: String(k), name: label(k) }));
const columnOptions = computed(() => {
  const options = [
    ...['name', 'dns_name', 'description', 'serial'].map((id) => ({ id, name: t(`fields.${id}`) })),
    ...equipmentFields.map((id) => ({ id, name: factName(id) })),
    ...softwareFields().filter((f) => !equipmentFields.includes(f.id)),
    ...definitions.value.filter((d) => !d.retired),
  ];
  for (const id of query.value.columns)
    if (!options.some((o) => o.id === id))
      options.push({ id, name: t('workspace.columns.unavailable', { id }) });
  return options;
});
/** Which row of the tree stands for a resource that is on several ways through it. */
interface TreeWay {
  tree: symbol;
  id: string;
  keys: readonly string[];
}
/** A list as it was when a card was opened from it, for a person who comes back to it. */
interface LeftList {
  query: string;
  cursor: LocationQueryValue | LocationQueryValue[] | undefined;
  members: SelectedMember[];
  revision: bigint | undefined;
  scroll: number;
  /** Undefined when the list takes care of the focus itself. */
  opener: { deref(): HTMLElement | undefined } | undefined;
  /** The row of the tree that opened the card; later cards may have moved the mark from it. */
  row: TreeWay | undefined;
  /** Finds the row again when another read has drawn it anew. */
  target: string;
}
/** One inspection can lead through several lists, and Back passes each of them again. */
const MAX_LEFT_LISTS = 16;
/** The latest one is last. */
let leftLists: LeftList[] = [];
/** The address of a branch that was chosen anew and not returned to: it starts without old marks. */
let chosenAddress = '';
/** The list on the screen as it was left; another page of it when its own is no longer there. */
function leftList(): LeftList | undefined {
  if (route.fullPath === chosenAddress) return undefined;
  const same = leftLists.filter((left) => left.query === loadedQuery);
  return same.findLast((left) => left.cursor === route.query.cursor) ?? same.at(-1);
}
/** The marks of a list at the step of the history where it was left. */
interface LeftMarks {
  query: string;
  members: SelectedMember[];
  revision: bigint | undefined;
  /** Finds what led from the card of this step to another one, when that is not in the card. */
  opener: (() => HTMLElement | undefined) | undefined;
}
const MAX_LEFT_MARKS = 64;
/** The opener of the step to another card that is being taken. */
let cardOpener: LeftMarks['opener'];
/** By the step of the history: the same branch chosen twice is two visits with their own marks. */
const leftMarks = new Map<number, LeftMarks>();
const historyStep = () => Number(router.options.history.state.position);
let currentStep = historyStep();
/** The marks of the step that the history has returned to. */
let returnedMarks: LeftMarks | undefined;
/** Those of them that wait for their rows. */
let awaitedMarks: LeftMarks | undefined;
onUnmounted(
  router.afterEach((to, from, failure) => {
    if (failure) return;
    leftMarks.delete(currentStep);
    leftMarks.set(currentStep, {
      query: loadedQuery,
      // A list that is left before its rows arrive has not lost its marks.
      members: awaitedMarks?.members ?? [...members.value],
      revision: awaitedMarks ? awaitedMarks.revision : selectionRevision.value,
      // Forward takes the former way again.
      opener: to.fullPath === historyTarget ? returnedMarks?.opener : cardOpener,
    });
    for (const oldest of leftMarks.keys()) {
      if (leftMarks.size <= MAX_LEFT_MARKS) break;
      leftMarks.delete(oldest);
    }
    currentStep = historyStep();
    returnedMarks = to.fullPath === historyTarget ? leftMarks.get(currentStep) : undefined;
    // A branch and its own card can share a query but have separate selections.
    // Paging within one list keeps the selection across pages.
    if (from.query.asset !== to.query.asset || from.query.incarnation !== to.query.incarnation) {
      awaitedMarks = undefined;
      // These rows are already here. A later response must respect any edits since Back.
      if (returnedMarks?.query === loadedQuery) {
        members.value = returnedMarks.members;
        selectionRevision.value = returnedMarks.revision;
      }
    }
  }),
);
const powerReview = ref<{ query: model.EvaluateRequirements; roots: string }>();
const powerCorrection = ref<string>();
function rememberPower(query?: model.EvaluateRequirements) {
  if (query) powerReview.value = { query, roots: working.value.roots.map(key).join('|') };
  else if (key(powerReview.value?.query.anchor) === key(detail.value?.item?.target))
    powerReview.value = undefined;
}
const restoredPower = computed(() =>
  key(powerReview.value?.query.anchor) === key(detail.value?.item?.target) &&
  powerReview.value?.roots === working.value.roots.map(key).join('|')
    ? powerReview.value?.query
    : undefined,
);
async function inspectPower(target: AssetRef, correct: boolean) {
  if (correct) powerCorrection.value = key(target);
  await openTargetInOwnScope(target);
}
const softwareFields = useSoftwareFields();
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const summary = ref<InstanceType<typeof ResourceSummary>>();
const detailHeading = computed(() => summary.value?.heading);
/** The card is below the way to it, and not beside the list. */
const cardBelowWay = () => window.matchMedia('(max-width: 1349px)').matches;
/**
 * The name of the card and its way out are both on the screen. So is the way above the card,
 * which alone tells it from one of the same name, unless the two do not fit together.
 */
function cardHeadShown() {
  const box = summary.value?.head?.getBoundingClientRect();
  if (!box || box.top < 0 || box.bottom > window.innerHeight) return false;
  const top = pathBar.value?.top() ?? 0;
  // A scroll to the way can stop at a fraction of a pixel below its edge.
  return !cardBelowWay() || top > -1 || box.bottom - top > window.innerHeight;
}
/** Puts the person at the card that they have opened. */
function goToCard() {
  giveFocus(detailHeading.value, { preventScroll: true });
  showCardHead();
}
/** A card already in view does not move. */
function showCardHead() {
  if (cardHeadShown()) return;
  if (!cardBelowWay()) return summary.value?.head?.scrollIntoView({ block: 'nearest' });
  if (phone.value) window.scrollTo(0, 0);
  // What is above the way can leave no room for the card.
  if (!cardHeadShown()) pathBar.value?.bringToTop();
}
type SelectedMember = { target: AssetRef; title: string };
const members = ref<SelectedMember[]>([]);
const selectionRevision = ref<bigint>();
const latestExportRevision = ref(0n);
let refreshSelectionOnLoad: SelectedMember[] | undefined;
const selected = computed({
  get: () => members.value.map((member) => key(member.target)),
  set: (keys: string[]) => {
    const remaining = members.value.filter((member) => keys.includes(key(member.target)));
    const added = keys.filter((id) => !remaining.some((member) => key(member.target) === id));
    if (added.length && remaining.length && selectionStale.value) {
      error.value = t('workspace.errors.selectionStale');
      return;
    }
    if (keys.length > 100) {
      error.value = t('workspace.errors.selectionLimit');
      return;
    }
    if (!remaining.length) selectionRevision.value = added.length ? page.value.revision : undefined;
    for (const id of added) {
      const item = page.value.items.find((item) => key(item.target) === id);
      if (item?.target) remaining.push({ target: item.target, title: identityName(item) });
    }
    members.value = remaining;
  },
});
const search = ref('');
const selectionStale = computed(
  () =>
    members.value.length > 0 &&
    (selectionRevision.value !== page.value.revision ||
      page.value.revision < latestExportRevision.value),
);
function observeExportRevision(revision: bigint) {
  if (revision > latestExportRevision.value) latestExportRevision.value = revision;
}
const exportColumns = computed(() =>
  query.value.columns.length ? [...query.value.columns] : ['name'],
);
const exportPrefixCidr = computed(
  () =>
    [model.View.OVERVIEW, model.View.NETWORK].includes(query.value.view) &&
    query.value.includeContext,
);
const exportOptions = computed(() => [
  ...columnOptions.value,
  ...exportColumns.value
    .filter((id) => !columnOptions.value.some((option) => option.id === id))
    .map((id) => ({ id, name: factName(id) })),
]);
const exportSettings = ref(false);
const exportBusy = ref(false);
let exportRequest: AbortController | undefined;
function invalidateExport() {
  exportRequest?.abort();
  exportRequest = undefined;
  exportBusy.value = false;
  exportSettings.value = false;
}
watch(members, invalidateExport, { flush: 'sync' });
onUnmounted(invalidateExport);
const factReview = ref<{
  items: model.Item[];
  working: model.WorkingContext;
  findings?: model.FieldRequirement[] | undefined;
}>();
function reviewSelectedFacts() {
  factReview.value = {
    items: selectedItems.value.map((item) => model.Item.create(item)),
    working: model.WorkingContext.create(enclosing.value),
  };
}
function reviewFindings(findings: model.FieldRequirement[]) {
  if (detail.value?.item?.kind === K.DEVICE)
    factReview.value = {
      items: [model.Item.create(detail.value.item)],
      working: model.WorkingContext.create(enclosing.value),
      findings: findings.map((f) => model.FieldRequirement.create(f)),
    };
}
const identityPair = ref<{ left: AssetRef; right: AssetRef; working: model.WorkingContext }>();
const placementVm = ref<AssetRef>();
const segmentDraft = ref<{
  subjects: model.Item[];
  membership?: model.SegmentMembership | undefined;
}>();
function recordSegment(subjects: model.Item[], membership?: model.SegmentMembership) {
  segmentDraft.value = { subjects: subjects.map((i) => model.Item.create(i)), membership };
}
async function placementSaved(vm: AssetRef, host: AssetRef) {
  placementVm.value = undefined;
  await router.push({
    path: '/',
    query: {
      view: String(model.View.VIRTUALIZATION),
      scope: [host.assetId],
      scopeInc: [host.incarnation],
      asset: vm.assetId,
      incarnation: vm.incarnation,
    },
  });
}
const resolvedAlias = ref<model.ResolvedIdentity>();
const comparable = computed(() => {
  const items = page.value.items.filter((item) => selected.value.includes(key(item.target)));
  return (
    items.length === 2 &&
    allSelectedVisible.value &&
    items.every(
      (item) =>
        item.target &&
        [
          K.DEVICE,
          K.VIRTUAL_MACHINE,
          K.SOFTWARE_INSTALLATION,
          K.INTERFACE,
          K.PREFIX,
          K.L2_DOMAIN,
        ].includes(item.kind),
    ) &&
    (items.every((item) => item.kind === K.PREFIX) ||
      items.every((item) => item.kind === K.L2_DOMAIN) ||
      items.every((item) => ![K.PREFIX, K.L2_DOMAIN].includes(item.kind)))
  );
});
function compareIdentity() {
  const items = page.value.items.filter((item) => selected.value.includes(key(item.target)));
  const scope = branch.value && !route.query.asset ? enclosing.value : working.value;
  if (comparable.value && items[0]?.target && items[1]?.target)
    identityPair.value = {
      left: items[0].target,
      right: items[1].target,
      working: model.WorkingContext.create(scope),
    };
}
function compareCandidate(right: AssetRef) {
  const left = detail.value?.item?.target;
  if (left)
    identityPair.value = { left, right, working: model.WorkingContext.create(enclosing.value) };
}
async function resolveIdentityReference() {
  if (typeof route.query.asset !== 'string' || typeof route.query.incarnation !== 'string') return;
  try {
    const value = await call(
      {
        oneofKind: 'resolveIdentity',
        resolveIdentity: model.ResolveIdentity.create({
          original: { assetId: route.query.asset, incarnation: route.query.incarnation },
        }),
      },
      enclosing.value,
    );
    if (value.oneofKind !== 'resolvedIdentity') throw Error(t('workspace.errors.resolution'));
    resolvedAlias.value = value.resolvedIdentity;
  } catch (e) {
    error.value = requestMessage(e);
  }
}
function parameters(name: string): string[] {
  const value = route.query[name];
  if (value === undefined) return [];
  return (Array.isArray(value) ? value : [value]).map(String);
}
function roots(): AssetRef[] {
  const ids = parameters('scope');
  const incarnations = parameters('scopeInc');
  if (ids.length !== incarnations.length) return [{ assetId: '', incarnation: '' }];
  return ids.map((assetId, index) => ({ assetId, incarnation: incarnations[index]! }));
}
const sites = computed((): AssetRef[] => {
  const ids = parameters('site');
  const incarnations = parameters('siteInc');
  if (ids.length !== incarnations.length) return [{ assetId: '', incarnation: '' }];
  return ids.map((assetId, index) => ({ assetId, incarnation: incarnations[index]! }));
});
const routeView = computed((): model.View => Number(route.query.view ?? model.View.OVERVIEW));
const topologyMode = computed(
  () => routeView.value === model.View.NETWORK && route.query.networkTable !== '1',
);
const topology = computed(() => topologyMode.value && !route.query.asset);
const neighborhoodRoot = computed((): AssetRef | undefined => {
  if (routeView.value !== model.View.NETWORK) return undefined;
  const { networkRoot, networkRootInc } = route.query;
  return typeof networkRoot === 'string' && typeof networkRootInc === 'string'
    ? { assetId: networkRoot, incarnation: networkRootInc }
    : undefined;
});
/** The resource whose contents are listed. */
const branch = computed((): AssetRef | undefined => {
  const { branch, branchInc } = route.query;
  return typeof branch === 'string' && typeof branchInc === 'string'
    ? { assetId: branch, incarnation: branchInc }
    : undefined;
});
const neighborhoodScope = computed(() =>
  model.WorkingContext.create(present({ roots: roots(), focus: branch.value })),
);
const neighborhoodQuestionContext = computed(() =>
  JSON.stringify([
    key(neighborhoodRoot.value),
    roots().map(key),
    key(branch.value),
    sites.value.map(key),
    route.query.unknownSite === '1',
  ]),
);
const neighborhoodQuestion = shallowRef<{
  context: string;
  query: model.EvaluateRequirements;
  label: string;
}>();
watch(neighborhoodQuestionContext, () => {
  neighborhoodQuestion.value = undefined;
});
const initialNeighborhoodQuestion = computed(() => {
  const saved = neighborhoodQuestion.value;
  return neighborhoodRoot.value &&
    saved?.context === neighborhoodQuestionContext.value &&
    key(saved.query.anchor) === key(detail.value?.item?.target)
    ? saved
    : undefined;
});
function rememberNeighborhoodQuestion(
  value: { query: model.EvaluateRequirements; label: string } | undefined,
) {
  if (!neighborhoodRoot.value) return;
  if (value) neighborhoodQuestion.value = { ...value, context: neighborhoodQuestionContext.value };
  else if (initialNeighborhoodQuestion.value) neighborhoodQuestion.value = undefined;
}
async function exploreNeighborhood(target?: AssetRef) {
  if (!target) return;
  await change({
    view: String(model.View.NETWORK),
    networkTable: undefined,
    asset: undefined,
    incarnation: undefined,
    trail: undefined,
    networkRoot: target.assetId,
    networkRootInc: target.incarnation,
  });
}
async function closeNeighborhood() {
  await change({ networkRoot: undefined, networkRootInc: undefined });
}
/** The selection without what limits it to a part of the inventory. */
function unlimited(): LocationQuery {
  const selection = { ...route.query };
  for (const field of [
    'scope',
    'scopeInc',
    'site',
    'siteInc',
    'unknownSite',
    'project',
    'branch',
    'branchInc',
    'search',
    'kind',
    'filter',
    'cursor',
    'networkRoot',
    'networkRootInc',
  ])
    delete selection[field];
  return selection;
}
async function openNetworkBoundary(target: AssetRef) {
  const scope = { scope: [target.assetId], scopeInc: [target.incarnation] };
  await open(target, { ...unlimited(), ...scope }, route.query);
}
const unknownSite = computed(() => route.query.unknownSite === '1');
/** What the person has limited their work to; undefined while that is everything they may see. */
const scope = computed((): Scope | undefined => {
  const selected = roots();
  const sited = sites.value.length > 0 || unknownSite.value;
  if (!selected.length && !sited) return undefined;
  return {
    roots: selected,
    network: sited
      ? model.NetworkSelection.create({ sites: sites.value, unplaced: unknownSite.value })
      : undefined,
  };
});
/**
 * Opens what the search of everything has found. A record outside the scope opens without it,
 * and its address says so; the way back still holds the scope. `opener` finds the control to
 * return the focus to, since the header can have been drawn anew by then.
 */
async function openFound(
  { item, outside, key: id }: ResourceEntry,
  words: Distinctions,
  opener: () => HTMLElement | undefined,
) {
  const selection = outside ? unlimited() : route.query;
  const opening = open(item.target, selection, route.query, opener, undefined, outside);
  rememberWords(words, id);
  await opening;
}
/** The open card is the one that was opened from outside the scope, and not one reached from it. */
const outside = computed(() => !!route.query.asset && route.query.outside === route.query.asset);
/** The tree follows the scope and the view, never the filters of the list beside it. */
const navigator = useResourceNavigator(() => {
  const view = routeView.value;
  if (![model.View.OVERVIEW, model.View.NETWORK, model.View.HARDWARE].includes(view))
    return undefined;
  return model.Query.create(
    present({
      // Addresses are found through the places that hold them.
      view: view === model.View.NETWORK ? model.View.OVERVIEW : view,
      roots: roots(),
      levelOnly: true,
      columns: ['name', 'description'],
      sort: 'name',
      limit: 25,
      includeContext: true,
      omitHostLocal: true,
      network: scope.value?.network,
    }),
  );
});
/** The name under which a branch was chosen, until its own place has been read. */
const chosenBranch = shallowRef<{ id: string; name: string }>();
const pathOf = (target: AssetRef) =>
  [page.value.focusPath, detail.value?.path].find(
    (path) => key(path?.resources.at(-1)?.target) === key(target),
  );
function nameInPath(target: AssetRef) {
  const last = pathOf(target)?.resources.at(-1);
  if (last) return last.name || label(last.kind);
  return chosenBranch.value?.id === key(target) ? chosenBranch.value.name : '';
}
/** The open card, or the resource whose contents are listed. */
const place = computed(() => {
  const item = detail.value?.item;
  const target = item?.target ?? branch.value;
  if (!target) return undefined;
  const waiting = loading.value ? '…' : t('workspace.path.unavailable');
  return {
    target,
    name: item
      ? detailName.value || nameInPath(target) || label(item.kind)
      : nameInPath(target) || waiting,
    path: pathOf(target),
    card: !!item,
    contents: !!item && isBranch(item.kind),
    childless: !!item && !!detail.value?.childless,
  };
});
/** Paths of the current roots; those of an earlier selection are not shown for them. */
const rootPaths = computed(() => {
  const { rootPaths } = page.value;
  const current = query.value.roots;
  const fits = rootPaths.every(({ resources }, index) => {
    const last = resources.at(-1);
    return !last || key(last.target) === key(current[index]);
  });
  return fits && rootPaths.length === current.length ? rootPaths : [];
});
/** An empty list still has the resource itself to offer. */
const emptyOwner = computed(() => {
  if (place.value) return place.value;
  const last = rootPaths.value.length === 1 ? rootPaths.value[0]?.resources.at(-1) : undefined;
  return last?.target && { target: last.target, name: last.name || label(last.kind) };
});
const pathBar = ref<InstanceType<typeof WorkspacePath>>();
const results = ref<HTMLElement>();
/**
 * Where a person goes on after a chosen selection has arrived, unless they have gone on
 * themselves since they chose it. A page that they have moved meanwhile stays where it is.
 */
interface Arrival {
  route: string;
  since: Departure;
  go: (scrolled: boolean) => void;
}
let arrival: Arrival | undefined;
async function goThen(values: Parameters<typeof change>[0], go: Arrival['go']) {
  // Set first: the read starts as soon as the address changes.
  arrival = { route: '', since: watchDeparture(), go };
  const next = arrival;
  await change(values);
  next.route = route.fullPath;
}
function turnPage(cursor?: string) {
  return goThen({ cursor }, (scrolled) => {
    results.value?.focus({ preventScroll: true });
    if (!scrolled) results.value?.scrollIntoView({ block: 'start' });
  });
}
async function chooseBranch(target?: AssetRef, { name = '', stay = false, selection = {} } = {}) {
  const previous = route.fullPath;
  chosenBranch.value = target && { id: key(target), name };
  const values = {
    ...selection,
    branch: target?.assetId,
    branchInc: target?.incarnation,
    asset: undefined,
    incarnation: undefined,
    trail: undefined,
    origin: undefined,
    outside: undefined,
    localSearch: undefined,
    localKind: undefined,
    localFilter: undefined,
    localCursor: undefined,
    // Placed resources only: this filter would hide everything in the branch.
    ...(target && { unplaced: undefined }),
  };
  await (stay
    ? change(values)
    : goThen(values, (scrolled) => pathBar.value?.focus({ preventScroll: scrolled })));
  if (route.fullPath === previous) return;
  chosenAddress = route.fullPath;
  // The outgoing visit now owns its marks, even when the new list has the same query.
  awaitedMarks = undefined;
  if (members.value.length) selected.value = [];
}
/** Lists what the open card holds, under the conditions that its own list has now. */
function showContents() {
  const item = detail.value?.item;
  return chooseBranch(item?.target, {
    name: detailName.value,
    selection: {
      search: query.value.search || undefined,
      kind: query.value.kinds.length ? query.value.kinds.map(String) : undefined,
      filter: typeof route.query.localFilter === 'string' ? route.query.localFilter : undefined,
    },
  });
}
/** On a phone the tree takes the whole screen. */
const treeScreen = ref(false);
let treeChoice = false;
/** The place chosen in the search of the tree, to which the tree opens afterwards. */
let found = '';
/**
 * The words by which a person has told resources from their namesakes, for the path to
 * repeat. It shows them only while they still end the description that it has itself.
 */
const toldWords = shallowRef<Distinctions>(new Map());
const MAX_TOLD_WORDS = 256;
/**
 * Only the row of the `chosen` resource has just been seen. Not every namesake of what is around
 * it is in memory, so finding nothing there does not take back what has told an owner before,
 * and neither do other words when that was its identity. A chosen row without its identity does
 * not take that back either, since the person has seen it before.
 */
function rememberWords(words: Distinctions, chosen = '') {
  if (!words.size) return;
  const identifies = (id: string, distinction: Distinction | undefined) =>
    isIdentityEnd(id.slice(0, id.indexOf('/')), distinction?.full ?? '');
  const known = new Map(toldWords.value);
  for (const [id, found] of words) {
    const before = known.get(id);
    const losesIdentity = identifies(id, before) && !identifies(id, found);
    const weaker = id === chosen ? found.unseen && losesIdentity : !found.full || losesIdentity;
    const kept = weaker ? before : found;
    if (!kept) continue;
    known.delete(id);
    known.set(id, kept);
  }
  toldWords.value = new Map([...known].slice(-MAX_TOLD_WORDS));
}
/** Opens a resource with the words by which its own list has told it from its namesakes. */
function openListed(target: AssetRef | undefined, words?: Distinction) {
  const opening = open(target);
  // After the descriptions of owners on this page, which `open` remembers before it waits: the
  // chosen row can be one of them, and its own words are those that the person has just read.
  if (words) rememberWords(new Map([[key(target), words]]), key(target));
  return opening;
}
function chosenInTree({ item, key: id }: ResourceEntry, matched: boolean) {
  found = matched ? id : '';
  treeChoice = treeScreen.value;
  treeScreen.value = false;
  return item;
}
const treePane = ref<InstanceType<typeof ResourceNavigator>>();
const shownLevels = () => navigator.value?.matches.value ?? navigator.value?.levels;
/** Addresses left by a choice in the tree, with the row that was chosen there; the latest is last. */
const leftFromTree = new Map<string, TreeWay | undefined>();
const chosenRow = () => wayOf(shownLevels()?.active.value, shownLevels());
/**
 * The row is found by its way, as a branch that was closed and opened again has new nodes. In
 * a branch that stays closed its nearest shown owner stands for it. A search can be over.
 */
function markAgain(left: TreeWay | undefined) {
  const levels = shownLevels();
  if (!left || left.tree !== levels?.id) return;
  for (let end = left.keys.length; end > 0; end--) {
    const row = levels.tree.value.locate(left.keys.slice(0, end));
    if (typeof row === 'string') continue;
    if (levels.active.value !== row) levels.resume(row);
    return;
  }
}
/** By the step of the history, so that Back finds the row that was current there. */
const treeWays = new Map<number, TreeWay>();
/** The way that belongs to the address, which can be ahead of the card on the screen. */
const chosenWay = shallowRef<TreeWay>();
/** The way to the resource on the screen. */
const currentWay = shallowRef<TreeWay>();
function placeIn({ asset, incarnation, branch, branchInc }: LocationQuery) {
  const [assetId, inc] = asset ? [asset, incarnation] : [branch, branchInc];
  return typeof assetId === 'string' && typeof inc === 'string'
    ? key({ assetId, incarnation: inc })
    : '';
}
function keepWay(way: TreeWay | undefined) {
  const step = historyStep();
  chosenWay.value = way;
  treeWays.delete(step);
  if (way) treeWays.set(step, way);
  for (const oldest of treeWays.keys()) {
    if (treeWays.size <= MAX_LEFT_MARKS) break;
    treeWays.delete(oldest);
  }
}
/** Only for the resource at the address: another choice may have overtaken this one. */
function keepWayTo(way: TreeWay | undefined) {
  if (way && way.id === placeIn(route.query)) keepWay(way);
}
function wayOf(
  node: TreeNode<ResourceEntry> | undefined,
  levels = navigator.value?.levels,
): TreeWay | undefined {
  if (!node || !levels) return undefined;
  return { tree: levels.id, id: node.entry.key, keys: levels.tree.value.wayTo(node) };
}
onUnmounted(
  router.afterEach((to, from, failure) => {
    if (failure) return;
    if (to.fullPath === historyTarget) chosenWay.value = treeWays.get(historyStep());
    else keepWay(placeIn(to.query) === placeIn(from.query) ? chosenWay.value : undefined);
  }),
);
watchEffect(() => {
  const levels = navigator.value?.levels;
  const tree = levels?.tree.value;
  const id = key(place.value?.target);
  const fits = (way: TreeWay | undefined) =>
    !!tree && way?.id === id && way.tree === levels?.id && tree.locate(way.keys) !== 'gone';
  if (fits(chosenWay.value)) currentWay.value = chosenWay.value;
  else if (!fits(currentWay.value)) {
    // Opened from elsewhere: a single row stands for it, but nothing tells which one of several.
    const rows = tree && id ? tree.occurrences(id) : [];
    currentWay.value = rows.length === 1 ? wayOf(rows[0]) : undefined;
    // More rows of it can appear later, and the mark stays where it was.
    if (!chosenWay.value) keepWayTo(currentWay.value);
  }
});
/**
 * Opens the tree at its current row, or else on the way that the page shows to this place;
 * the row reached there is the current one from then on.
 */
function revealPlace(levels: LevelView | undefined) {
  if (currentWay.value) return levels?.revealWay(currentWay.value.keys);
  const shown = place.value?.path?.resources.map(({ target }) => key(target));
  if (!shown) return;
  levels?.reveal(shown, (node) => {
    if (!currentWay.value) keepWayTo(wayOf(node));
  });
}
async function browseFromTree(entry: ResourceEntry, words: Distinctions, matched: boolean) {
  const stay = !treeScreen.value;
  const address = route.fullPath;
  const row = chosenRow();
  const item = chosenInTree(entry, matched);
  rememberWords(words, entry.key);
  await chooseBranch(item.target, {
    name: identityTitle(item, entry.context?.prefixCidr),
    stay,
  });
  if (!matched) keepWayTo(row);
  if (route.fullPath === address) return;
  leftFromTree.set(address, row);
  for (const oldest of leftFromTree.keys()) {
    if (leftFromTree.size <= MAX_LEFT_LISTS) break;
    leftFromTree.delete(oldest);
  }
}
/** Continues in the tree where a branch was chosen, unless the person has the focus elsewhere. */
function returnToTree(address: string, options: FocusOptions) {
  if (document.activeElement !== document.body) return;
  markAgain(leftFromTree.get(address));
  if (treePane.value) treePane.value.focus(options);
  else if (phone.value) pathBar.value?.focusTree(options);
  else pathBar.value?.focus(options);
}
onUnmounted(
  router.afterEach((to, from, failure) => {
    if (failure) return;
    if (to.fullPath !== historyTarget) {
      // Another way out of this address: its list or its card takes the person back.
      leftFromTree.delete(from.fullPath);
      return;
    }
    // What had the focus can go away with the former list, so this waits for the next one.
    if (leftFromTree.has(to.fullPath))
      arrival = {
        route: to.fullPath,
        since: watchDeparture(),
        go: (scrolled) => returnToTree(to.fullPath, { preventScroll: scrolled }),
      };
  }),
);
async function openFromTree(entry: ResourceEntry, words: Distinctions, matched: boolean) {
  const row = chosenRow();
  const { target } = chosenInTree(entry, matched);
  const opening = open(target, route.query, route.query, undefined, row);
  // As from a list: the words of the tree come after those of the page beside it.
  rememberWords(words, entry.key);
  await opening;
  if (!matched) keepWayTo(row);
}
function openTreeScreen() {
  treeChoice = false;
  // An earlier choice that arrives now must not take the focus from the tree.
  arrival = undefined;
  treeScreen.value = true;
  if (!navigator.value?.matches.value) revealPlace(navigator.value?.levels);
}
/** Without a choice the focus goes back to the button that opened the tree. */
function treeScreenClosed() {
  if (!treeChoice) pathBar.value?.focusTree();
}
watch([navigator, () => navigator.value?.matches.value], ([tree, matches], [former, before]) => {
  if (tree !== former || matches || !before) return;
  const current = place.value;
  if (found && current?.path && found === key(current.target)) revealPlace(tree?.levels);
  found = '';
});
watch(phone, () => {
  treeScreen.value = false;
});
useBackCloses(treeScreen);
const MAX_LAYOUT_PINS = 64;
const savedPins = shallowRef<model.NetworkPin[]>([]);
const movedPins = ref(new Map<string, model.NetworkPin>());
const resetLayout = ref(false);
const layoutReady = ref(false);
const savedLayoutBlocked = computed(
  () =>
    query.value.view === model.View.NETWORK &&
    typeof route.query.saved === 'string' &&
    !layoutReady.value,
);
const pins = computed(() => {
  if (resetLayout.value) return [...movedPins.value.values()];
  if (!movedPins.value.size) return savedPins.value;
  const result = new Map(savedPins.value.map((pin) => [key(pin.target), pin]));
  for (const [id, pin] of movedPins.value) result.set(id, pin);
  return [...result.values()];
});
const savedQuery = computed(() =>
  model.Query.create({
    ...query.value,
    network: model.NetworkSelection.create(
      present({
        sites: sites.value,
        unplaced: unknownSite.value,
        layout:
          query.value.view === model.View.NETWORK &&
          (pins.value.length || route.query.networkTable === '1')
            ? model.NetworkLayout.create({
                table: route.query.networkTable === '1',
                pins: pins.value,
              })
            : undefined,
      }),
    ),
  }),
);
function pin(value: model.NetworkPin) {
  const id = key(value.target);
  if (
    pins.value.length < MAX_LAYOUT_PINS ||
    pins.value.some((previous) => key(previous.target) === id)
  ) {
    movedPins.value.set(id, value);
  } else notice.value = t('workspace.messages.layoutFull');
}
function clearPins() {
  movedPins.value.clear();
  resetLayout.value = true;
}
function replaceSavedPins(next: model.NetworkPin[]) {
  savedPins.value = next;
  if (resetLayout.value || movedPins.value.size === 0) return;
  // Stored pins own their slots. A local move of a stored card uses the same slot.
  const slots = new Set(next.map((pin) => key(pin.target)));
  for (const id of movedPins.value.keys()) {
    if (slots.has(id)) continue;
    if (slots.size === MAX_LAYOUT_PINS) {
      movedPins.value.delete(id);
      notice.value = t('workspace.messages.movesDropped');
    } else slots.add(id);
  }
}
function acceptLayout(next: model.NetworkPin[]) {
  savedPins.value = next;
  movedPins.value.clear();
  resetLayout.value = false;
}
const siteOptions = ref<model.Item[]>([]);
const siteNext = ref<string>();
const siteCursor = ref<string>();
const siteError = ref('');
const retrySiteCursor = ref<string>();
let siteRequest: AbortController | undefined;
async function loadSites(cursor?: string) {
  siteRequest?.abort();
  const request = new AbortController();
  siteRequest = request;
  siteError.value = '';
  retrySiteCursor.value = cursor;
  try {
    const reply = await call(
      {
        oneofKind: 'query',
        query: model.Query.create(
          present({
            view: model.View.HARDWARE,
            kinds: [K.SITE],
            columns: ['name'],
            sort: 'name',
            limit: 25,
            cursor,
          }),
        ),
      },
      undefined,
      request.signal,
    );
    if (siteRequest !== request || reply.oneofKind !== 'page') return;
    siteOptions.value = reply.page.items;
    siteNext.value = reply.page.next;
    siteCursor.value = cursor;
  } catch (e) {
    if (siteRequest === request && !request.signal.aborted) siteError.value = requestMessage(e);
  }
}
function chooseSite(value: string) {
  if (value === 'unknown') return change({ site: undefined, siteInc: undefined, unknownSite: '1' });
  const target = siteOptions.value.find((site) => key(site.target) === value)?.target;
  const next = target ? [...sites.value.filter((site) => key(site) !== key(target)), target] : [];
  if (next.length > 16) return;
  return change({
    site: next.map((site) => site.assetId),
    siteInc: next.map((site) => site.incarnation),
    unknownSite: undefined,
  });
}
function removeSite(target: AssetRef) {
  const next = sites.value.filter((site) => key(site) !== key(target));
  return change({
    site: next.map((site) => site.assetId),
    siteInc: next.map((site) => site.incarnation),
  });
}
let viewIntent = 0;
async function chooseProject(id: string) {
  const source = route.fullPath;
  const intent = ++viewIntent;
  const current = () => intent === viewIntent && source === route.fullPath;
  try {
    const view = id ? await currentView(id, current) : undefined;
    if (!current()) return;
    const roots = view?.query?.roots ?? [];
    if (id && !roots.length) throw Error(t('workspace.errors.project'));
    await change({
      scope: roots.map((root) => root.assetId),
      scopeInc: roots.map((root) => root.incarnation),
      project: id || undefined,
    });
  } catch (failure) {
    if (current()) error.value = requestMessage(failure);
  }
}
const query = computed(() =>
  model.Query.create(
    present({
      view: routeView.value,
      search: String((route.query.asset ? route.query.localSearch : route.query.search) ?? ''),
      kinds: parameters(route.query.asset ? 'localKind' : 'kind').map(Number),
      columns:
        route.query.columns === ''
          ? []
          : String(route.query.columns ?? 'name,description').split(','),
      sort: String(route.query.sort ?? 'name'),
      descending: route.query.desc === '1',
      unplaced: !route.query.asset && route.query.unplaced === '1',
      limit: 25,
      cursor:
        typeof (route.query.asset ? route.query.localCursor : route.query.cursor) === 'string'
          ? String(route.query.asset ? route.query.localCursor : route.query.cursor)
          : undefined,
      roots: roots(),
      network:
        sites.value.length || unknownSite.value || topology.value
          ? model.NetworkSelection.create({
              sites: sites.value,
              unplaced: unknownSite.value,
              includeTopology: topology.value,
            })
          : undefined,
      predicates: parsePredicates(route.query.asset ? 'localFilter' : 'filter'),
      focus:
        route.query.asset && route.query.incarnation
          ? { assetId: String(route.query.asset), incarnation: String(route.query.incarnation) }
          : branch.value,
      includeContext: true,
      omitHostLocal: true,
      levelOnly:
        (routeView.value === model.View.NETWORK && !!route.query.asset) ||
        (!String((route.query.asset ? route.query.localSearch : route.query.search) ?? '').trim() &&
          !route.query[route.query.asset ? 'localFilter' : 'filter'] &&
          !route.query.responsibility &&
          route.query.unplaced !== '1' &&
          (!!route.query.asset ||
            (routeView.value !== model.View.NETWORK && !sites.value.length && !unknownSite.value))),
      responsibility: parseResponsibility(),
    }),
  ),
);
type ScopeRestriction = 'site' | 'project' | 'branch';
const scopeRestrictions = computed(() => {
  const result: { id: ScopeRestriction; name: string }[] = [];
  if (sites.value.length || unknownSite.value)
    result.push({
      id: 'site',
      name: unknownSite.value
        ? t('workspace.network.unknownSite')
        : sites.value
            .map(
              (site) =>
                identityName(siteOptions.value.find((item) => key(item.target) === key(site))) ||
                t('workspace.network.selectedSite'),
            )
            .join(', '),
    });
  if (query.value.roots.length)
    result.push({
      id: 'project',
      name:
        views.value.find((view) => view.id === route.query.project)?.name ||
        t('workspace.network.selectedResources'),
    });
  if (branch.value)
    result.push({
      id: 'branch',
      name: nameInPath(branch.value) || t('workspace.recovery.branch'),
    });
  return result;
});
const scopeProbe = ref(new Map<ScopeRestriction, string>());
const scopeBusy = ref(false);
const scopeUndo = shallowRef<{ previous: LocationQuery; applied: string }>();
function relaxedQuery(id: ScopeRestriction) {
  const next = model.Query.create(query.value);
  delete next.cursor;
  if (id === 'site' && next.network)
    next.network = model.NetworkSelection.create({ ...next.network, sites: [], unplaced: false });
  if (id === 'project') next.roots = [];
  if (id === 'branch') delete next.focus;
  return next;
}
function remainingScope(id: ScopeRestriction) {
  return (
    scopeRestrictions.value
      .filter((value) => value.id !== id)
      .map((value) => value.name)
      .join(' · ') || t('workspace.recovery.everything')
  );
}
let scopeRequest: AbortController | undefined;
watch([() => route.fullPath, () => page.value.revision], () => {
  scopeRequest?.abort();
  scopeRequest = undefined;
  scopeBusy.value = false;
  scopeProbe.value = new Map();
});
async function checkScopeFilters() {
  scopeRequest?.abort();
  const operation = new AbortController();
  scopeRequest = operation;
  scopeBusy.value = true;
  const results = new Map<ScopeRestriction, string>();
  const options = scopeRestrictions.value.map((value) => ({
    id: value.id,
    query: relaxedQuery(value.id),
  }));
  for (const option of options) {
    try {
      const answer = await call(
        { oneofKind: 'queryPresence', queryPresence: option.query },
        undefined,
        operation.signal,
      );
      if (scopeRequest !== operation) return;
      if (
        answer.oneofKind !== 'queryPresence' ||
        answer.queryPresence.revision !== page.value.revision
      )
        results.set(option.id, t('workspace.recovery.changed'));
      else
        results.set(
          option.id,
          t(
            answer.queryPresence.present
              ? 'workspace.recovery.available'
              : 'workspace.recovery.stillEmpty',
          ),
        );
    } catch (failure) {
      if (scopeRequest !== operation) return;
      results.set(option.id, requestMessage(failure));
    }
  }
  if (scopeRequest === operation) {
    scopeProbe.value = results;
    scopeBusy.value = false;
    scopeRequest = undefined;
  }
}
async function relaxScope(id: ScopeRestriction) {
  const previous = { ...route.query };
  const next = { ...previous };
  const fields =
    id === 'site'
      ? ['site', 'siteInc', 'unknownSite']
      : id === 'project'
        ? ['project', 'scope', 'scopeInc']
        : ['branch', 'branchInc'];
  for (const field of [...fields, 'cursor']) delete next[field];
  const operation = new AbortController();
  scopeRequest?.abort();
  scopeRequest = operation;
  scopeBusy.value = true;
  try {
    const checked = await call(
      { oneofKind: 'queryPresence', queryPresence: relaxedQuery(id) },
      undefined,
      operation.signal,
    );
    if (scopeRequest !== operation) return;
    if (
      checked.oneofKind !== 'queryPresence' ||
      checked.queryPresence.revision !== page.value.revision
    )
      throw Error(t('workspace.errors.changed'));
    await router.push({ path: '/', query: next });
    scopeUndo.value = { previous, applied: route.fullPath };
  } catch (failure) {
    if (scopeRequest === operation) error.value = requestMessage(failure);
  } finally {
    if (scopeRequest === operation) {
      scopeBusy.value = false;
      scopeRequest = undefined;
    }
  }
}
async function undoScopeRelaxation() {
  const prior = scopeUndo.value;
  scopeUndo.value = undefined;
  if (prior) await router.push({ path: '/', query: prior.previous });
}
const working = computed(() =>
  model.WorkingContext.create(
    present({ roots: query.value.roots, focus: query.value.focus, expected: page.value.revision }),
  ),
);
/** A resource that is being left keeps its own context, so its panels stay as they are and read nothing in the next one. */
const detailWorking = computed<model.WorkingContext>((previous) =>
  detailLeaving.value && previous ? previous : working.value,
);
const visibleRecreationWorkloads = computed(() =>
  page.value.items.flatMap((item) =>
    item.kind === K.WORKLOAD && item.target ? [item.target] : [],
  ),
);
function setRecreationIndicators(targets: AssetRef[], incomplete: boolean) {
  recreationIndicators.value = new Set(targets.map(key));
  recreationIndicatorsIncomplete.value = incomplete;
}
const enclosing = computed(() =>
  model.WorkingContext.create({
    roots: branch.value && !route.query.asset ? [branch.value] : query.value.roots,
    expected: page.value.revision,
  }),
);
function parsePredicates(parameter: string): model.Predicate[] {
  if (!route.query[parameter]) return [];
  try {
    const json = JSON.parse(String(route.query[parameter]));
    return model.Query.fromJson({ predicates: json }).predicates;
  } catch {
    return [{ field: 'unavailable', value: text('unavailable', '') }];
  }
}
function parseResponsibility(): model.ResponsibilityFilter | undefined {
  if (!route.query.responsibility) return undefined;
  try {
    return model.ResponsibilityFilter.fromJson(JSON.parse(String(route.query.responsibility)));
  } catch {
    return model.ResponsibilityFilter.create();
  }
}
const conditionText = ({ field, value }: model.Predicate) =>
  `${definitions.value.find((d) => d.id === field)?.name ?? field} = ${display(value)}`;
const responsibilityText = ({ facet, issuer, subject }: model.ResponsibilityFilter) =>
  `${model.ResponsibilityFacet[facet]?.toLowerCase().replaceAll('_', ' ')}: ${issuer} / ${subject}`;
/** Everything that narrows the list, for a place that shows the list without its filters. */
const conditions = computed(() => {
  const { search, kinds, predicates, responsibility } = query.value;
  return [
    ...(search.trim() ? [`“${search.trim()}”`] : []),
    ...kinds.map((kind) => label(kind)),
    ...predicates.map(conditionText),
    ...(responsibility ? [responsibilityText(responsibility)] : []),
  ];
});
const activeView = computed(() => views.value.find((v) => v.id === route.query.saved));
const viewName = computed(() => workspaceViews.find(({ view }) => view === shown.value.view)?.name);
const currentTitle = computed(() =>
  t(viewName.value ? `workspace.views.${viewName.value}.title` : 'workspace.inventory.label'),
);
/** The spatial presentation exists only where resources have places. */
const spatialView = computed(() =>
  [model.View.OVERVIEW, model.View.HARDWARE].includes(shown.value.view),
);
const sceneShown = computed(() => spatial.value && spatialView.value);
/** On a phone the opened resource is a screen of its own. */
const detailOnly = computed(() => phone.value && !!detail.value?.item);
watchEffect(() => {
  workspace.detailOnly = detailOnly.value;
});
const projects = computed(() => views.value.filter((view) => view.query?.roots.length));
const emptyText = computed(() =>
  initialEmpty.value ? 'initial' : query.value.levelOnly ? 'level' : 'noMatch',
);
const initialEmpty = computed(
  () =>
    query.value.view === model.View.OVERVIEW &&
    !query.value.focus &&
    !query.value.roots.length &&
    !query.value.search &&
    !query.value.kinds.length &&
    !query.value.predicates.length &&
    !query.value.responsibility &&
    !query.value.unplaced,
);
const columnLabels = computed(() =>
  query.value.columns.map((id) => ({
    id,
    name: definitions.value.find((d) => d.id === id)?.name ?? factName(id),
  })),
);
const selectedItems = computed(() =>
  page.value.items.filter((i) => selected.value.includes(key(i.target))),
);
const allSelectedVisible = computed(
  () => !selectionStale.value && selectedItems.value.length === members.value.length,
);
const selectedDevices = computed(
  () =>
    allSelectedVisible.value &&
    selectedItems.value.length > 0 &&
    selectedItems.value.every((item) => item.kind === K.DEVICE),
);
const segmentable = computed(
  () =>
    allSelectedVisible.value &&
    selectedItems.value.length > 0 &&
    selectedItems.value.every(
      (item) =>
        item.kind === K.VIRTUAL_MACHINE &&
        rowContexts.value.get(key(item.target))?.recordSegment === true,
    ),
);
const rowContexts = computed(() => new Map(page.value.contexts.map((c) => [key(c.target), c])));
const grouping = computed(() => {
  if (query.value.kinds.length === 1 && query.value.kinds[0] === K.WORKLOAD) return 'party';
  return query.value.focus ? 'none' : 'owner';
});
/** How the page is laid out for the requested selection. */
function arrangement() {
  return {
    view: query.value.view,
    topologyMode: topologyMode.value,
    topology: topology.value,
    opened: !!route.query.asset,
    grouping: grouping.value,
    restricted: scopeRestrictions.value.length > 0,
    empty: emptyText.value,
  } as const;
}
/** The layout on the screen. It changes in one step with the data it was made for. */
const shown = shallowRef(arrangement());
function arrange() {
  shown.value = arrangement();
}
const rootKeys = ({ roots }: model.Query) => roots.map(key).join('|');
/** The place whose contents the listed rows are. */
const listedPlace = shallowRef({ roots: '', focus: '' });
/**
 * The page already names another place than the one its rows are from. They keep their room
 * until the new ones arrive, but are neither shown nor open to a choice: an equal name would
 * pass for a resource of the new place. A neighborhood has its own read.
 */
const rowsForeign = computed(() => {
  if (!listed.value || neighborhoodRoot.value) return false;
  const { roots, focus } = listedPlace.value;
  if (roots !== rootKeys(query.value)) return true;
  return focus !== key(query.value.focus);
});
const descriptions = computed(() => {
  const items = listed.value && !rowsForeign.value ? page.value.items : [];
  const description = (item: model.Item) =>
    input(item.fields.find(({ name }) => name === 'description'));
  return new Map(items.map((item) => [key(item.target), description(item)]));
});
/** Another view is on its way; the choices of the shown one no longer fit the request. */
const viewLeaving = computed(() => shown.value.view !== query.value.view);
/** Offered only while the panel that clarifies the changes is present. */
const recreationRows = computed(() =>
  recreationPanel.value
    ? { changed: recreationIndicators.value, incomplete: recreationIndicatorsIncomplete.value }
    : undefined,
);
function filterOwner({ issuer, subject }: model.PartyRef) {
  return filters(
    query.value.predicates,
    model.ResponsibilityFilter.create({
      facet: model.ResponsibilityFacet.CLAIMED_OWNER,
      issuer,
      subject,
    }),
  );
}
function sortBy(field: string, descending: boolean) {
  return change({ sort: field, desc: descending ? '1' : undefined });
}
const detailName = computed(() => resourceName(detail.value?.item));
function resourceName(item: model.Item | undefined) {
  return resourceTitle(item, rowContexts.value.get(key(item?.target))?.prefixCidr);
}
function identityName(item: model.Item | undefined) {
  return identityTitle(item, rowContexts.value.get(key(item?.target))?.prefixCidr);
}
/**
 * The card last asked for, or none, and what the person has done since. Once they have gone
 * elsewhere, its answer moves neither their focus nor the page. A return to the list also leaves
 * a page that they have moved, while a card that has opened still comes into view.
 */
let asked: { card: string | undefined; since: Departure } | undefined;
const departed = () => !!asked?.since.gone();
const scrolled = () => !!asked?.since.scrolled();
let generation = 0;
let loadedQuery = '';
let detailRefresh: Promise<void> = Promise.resolve();
let inventoryRequest: AbortController | undefined;
const topologyFailed = ref(false);
// An exact neighborhood has its own authorized read, independent of list pagination.
const topologyVisible = computed(
  () =>
    !shown.value.opened &&
    (!!neighborhoodRoot.value ||
      (shown.value.topologyMode && listed.value && !topologyFailed.value)),
);
/** In the background the shown data and actions stay until the new ones arrive. */
async function load({ background = false } = {}) {
  // Kept until a load finishes: a live refresh may supersede the one that was asked for.
  const refreshingMembers = refreshSelectionOnLoad;
  inventoryRequest?.abort();
  inventoryRequest = new AbortController();
  const signal = inventoryRequest.signal;
  const turn = ++generation;
  if (!background) {
    resolvedAlias.value = undefined;
    loading.value = true;
    error.value = '';
    failedRead.value = '';
    topologyFailed.value = false;
    // The neighborhood has its own read and does not wait for the list.
    if (neighborhoodRoot.value) arrange();
  } else backgroundTurn.value = turn;
  const signature = JSON.stringify(
    model.Query.toJson(model.Query.create(present({ ...query.value, cursor: undefined }))),
  );
  if (signature !== loadedQuery) {
    selected.value = [];
    invalidateExport();
    search.value = query.value.search;
    loadedQuery = signature;
    awaitedMarks = returnedMarks?.query === signature ? returnedMarks : undefined;
  }
  const target =
    route.query.asset && route.query.incarnation
      ? { assetId: String(route.query.asset), incarnation: String(route.query.incarnation) }
      : undefined;
  if (!background) {
    detailLoading.value = !!target;
    // Another list under the same card is no new question about the card.
    if (asked?.card !== key(target)) asked = { card: key(target), since: watchDeparture() };
  }
  /** A form that was opened during this read outweighs its answer. */
  let yielded = false;
  const showDetail = (next: model.Detail) => {
    detail.value = next;
    detailLoading.value = false;
    detailStale.value = false;
    networkCursor.value = undefined;
  };
  const firstDetail = target && read(target, { signal });
  const requested = model.Query.create({
    ...query.value,
    columns: topology.value ? ['name'] : query.value.columns,
  });
  const pageRead = call({ oneofKind: 'query', query: requested }, undefined, signal);
  // The two are read at once. A change between them can leave the resource older than the
  // list, and no later report would replace it, so it is read again after the list.
  const detailRead =
    firstDetail &&
    Promise.all([firstDetail, pageRead.catch(() => undefined)]).then(([next, listed]) =>
      listed?.oneofKind === 'page' && next.revision < listed.page.revision
        ? read(target, { signal })
        : next,
    );
  let shownFirst: model.Detail | undefined;
  const detailLoad = detailRead
    ? detailRead
        .then((next) => {
          if (turn === generation && !background && next !== shownFirst) showDetail(next);
        })
        .catch((e) => {
          if (turn !== generation) return;
          detailLoading.value = false;
          // A retry asks anew; until then a live answer still minds where the person has gone.
          if (asked) asked.card = undefined;
          const code = (e as { code?: string }).code;
          const unavailable =
            code === 'PERMISSION_DENIED' || code === 'NOT_FOUND' || code === 'ABORTED';
          detailStale.value = !unavailable && key(detail.value?.item?.target) === key(target);
          if (!detailStale.value) detail.value = undefined;
          error.value = requestMessage(e);
        })
    : Promise.resolve();
  // A save waits for the resource alone, never for the list.
  detailRefresh = firstDetail
    ? firstDetail.then(
        (next) => {
          if (turn === generation && !background) {
            shownFirst = next;
            showDetail(next);
          }
        },
        () => detailLoad,
      )
    : detailLoad;
  try {
    // The code of the map arrives with its first data, so the map does not appear after its frame.
    const [result] = await Promise.all([pageRead, topology.value ? loadTopology() : undefined]);
    // A background read replaces the resource and the list together, so they never disagree.
    const nextDetail = background ? await detailRead?.catch(() => undefined) : undefined;
    if (turn !== generation) return;
    if (background && (refreshHeld.value || inventory.openForms)) {
      yielded = true;
      // The same revision is read again once the form is closed or the list returns to its start.
      requestedRevision = 0n;
      return;
    }
    if (result.oneofKind !== 'page') throw Error(t('workspace.errors.inventory'));
    // The card can arrive before its list. A shorter list then moves the page under the card.
    const keepCardHead = !background && !!target && cardHeadShown() && !departed();
    page.value = result.page;
    // Asked for after the change, or it would run before the new rows are drawn.
    if (keepCardHead) void nextTick(showCardHead);
    listedPlace.value = { roots: rootKeys(requested), focus: key(requested.focus) };
    listed.value = true;
    if (awaitedMarks) {
      members.value = awaitedMarks.members;
      selectionRevision.value = awaitedMarks.revision;
      awaitedMarks = undefined;
    }
    arrange();
    if (nextDetail) showDetail(nextDetail);
    inventory.read(result.page.revision);
    refreshFailed.value = false;
    if (failedRead.value) {
      if (error.value === failedRead.value) error.value = '';
      failedRead.value = '';
      topologyFailed.value = false;
    }
    if (refreshingMembers === members.value && page.value.revision >= latestExportRevision.value) {
      selectionRevision.value = page.value.revision;
    }
    if (topology.value) topologyPage.value = result.page;
    if (!target) {
      detail.value = undefined;
      networkCursor.value = undefined;
    }
    if (!background && arrival) {
      const { route: awaited, since, go } = arrival;
      arrival = undefined;
      if (awaited === route.fullPath)
        void nextTick(() => {
          if (!since.gone()) go(since.scrolled());
        });
    }
    const prepared = await call(
      { oneofKind: 'prepare', prepare: model.Prepare.create({ view: query.value.view }) },
      working.value,
    ).catch((e) => {
      if (turn === generation) error.value = requestMessage(e);
      return undefined;
    });
    if (turn !== generation) return;
    actions.value = prepared?.oneofKind === 'actions' ? prepared.actions : model.Actions.create();
  } catch (e) {
    if (turn === generation && (!background || isAccessFailure(e))) {
      if (isAccessFailure(e)) invalidateExport();
      page.value = model.Page.create();
      listed.value = false;
      actions.value = model.Actions.create();
      arrange();
      if (topology.value) {
        topologyPage.value = page.value;
        topologyFailed.value = true;
      }
      if (!target) detail.value = undefined;
      error.value = requestMessage(e);
      failedRead.value = error.value;
    } else if (turn === generation) refreshFailed.value = true;
  } finally {
    await detailLoad;
    if (backgroundTurn.value === turn) backgroundTurn.value = undefined;
    if (turn === generation) {
      loading.value = false;
      // A request made during this load belongs to the next one.
      if (!yielded && refreshSelectionOnLoad === refreshingMembers)
        refreshSelectionOnLoad = undefined;
      const left = leftList();
      if (!background && !target && topology.value && left && left === leftLists.at(-1)) {
        treePane.value?.applySearch();
        await nextTick();
        if (turn === generation) returnToOpener(left);
      }
    }
  }
}
async function read(
  target: AssetRef,
  {
    signal,
    ...cursors
  }: {
    relationsCursor?: string | undefined;
    networkCursor?: string | undefined;
    signal?: AbortSignal;
  } = {},
) {
  const working = model.WorkingContext.create(
    present({
      roots: query.value.roots,
      focus: query.value.view === model.View.NETWORK ? undefined : target,
    }),
  );
  const result = await call(
    { oneofKind: 'read', read: model.Read.create(present({ target, ...cursors })) },
    working,
    signal,
  );
  if (result.oneofKind !== 'detail') throw Error(t('workspace.errors.resource'));
  return result.detail;
}
async function networkEvidence(cursor?: string) {
  const current = detail.value;
  const target = current?.item?.target;
  if (!target || networkLoading.value) return;
  networkLoading.value = true;
  try {
    const next = await read(target, { networkCursor: cursor });
    if (detail.value === current) {
      detail.value = cursor
        ? present({ ...current, hostNetwork: next.hostNetwork, networkNext: next.networkNext })
        : next;
      networkCursor.value = cursor;
    }
  } catch (e) {
    error.value = requestMessage(e);
  } finally {
    networkLoading.value = false;
  }
}
async function nextRelations() {
  const current = detail.value;
  const target = current?.item?.target;
  if (!target || !current.relationsNext) return;
  try {
    const next = await read(target, { relationsCursor: current.relationsNext });
    if (detail.value === current)
      detail.value = present({
        ...current,
        relations: next.relations,
        related: next.related,
        relationsNext: next.relationsNext,
      });
  } catch (e) {
    error.value = requestMessage(e);
  }
}
const searchInventory = () => change({ search: search.value || undefined });
async function change(values: Record<string, string | string[] | undefined>) {
  if ('scope' in values && !('project' in values)) values.project = undefined;
  if ('scope' in values || 'site' in values || 'unknownSite' in values) {
    values.branch = undefined;
    values.branchInc = undefined;
  }
  const focused = 'asset' in values ? values.asset : route.query.asset;
  if (focused) {
    for (const [field, local] of [
      ['search', 'localSearch'],
      ['kind', 'localKind'],
      ['filter', 'localFilter'],
      ['cursor', 'localCursor'],
    ] as const) {
      if (field in values) {
        values[local] = values[field];
        delete values[field];
      }
    }
    await router.push({ path: '/', query: { ...route.query, localCursor: undefined, ...values } });
  } else await router.push({ path: '/', query: { ...route.query, cursor: undefined, ...values } });
}
async function selectedScope() {
  const targets = members.value.map((member) => member.target);
  await change({
    scope: targets.map((t) => t.assetId),
    scopeInc: targets.map((t) => t.incarnation),
    asset: undefined,
    incarnation: undefined,
    trail: undefined,
  });
}
async function filters(predicates: model.Predicate[], responsibility?: model.ResponsibilityFilter) {
  const json = model.Query.toJson(model.Query.create({ predicates }));
  if (!json || typeof json !== 'object' || Array.isArray(json))
    throw Error(t('workspace.errors.query'));
  editor.value = '';
  await change({
    filter: predicates.length ? JSON.stringify(json.predicates) : undefined,
    responsibility: responsibility
      ? JSON.stringify(model.ResponsibilityFilter.toJson(responsibility))
      : undefined,
  });
}
function openFromTopology(target: AssetRef) {
  // The neighborhood restores focus to its selected card after revalidation.
  return open(target, route.query, route.query, neighborhoodRoot.value ? null : undefined);
}
async function open(
  target: AssetRef | undefined,
  selection: LocationQuery = route.query,
  parent: LocationQuery = selection,
  opener: HTMLElement | (() => HTMLElement | undefined) | null = focusedControl() ?? null,
  row?: TreeWay,
  outside = false,
) {
  if (!target) return;
  // The inspected selection can outlive its route while the list reloads.
  const fromDetail = typeof parent.asset === 'string' && typeof parent.incarnation === 'string';
  if (
    fromDetail &&
    parent.asset === target.assetId &&
    parent.incarnation === target.incarnation &&
    key(detail.value?.item?.target) === key(target)
  ) {
    goToCard();
    return;
  }
  loading.value = true;
  rememberWords(ownerDistinctions(page.value.contexts));
  if (!fromDetail) {
    const held = opener instanceof HTMLElement ? new WeakRef(opener) : undefined;
    const left: LeftList = {
      query: loadedQuery,
      cursor: parent.cursor,
      members: [...members.value],
      revision: selectionRevision.value,
      scroll: window.scrollY,
      opener: typeof opener === 'function' ? { deref: opener } : held,
      row,
      target: key(target),
    };
    const others = leftLists.filter(
      ({ query, cursor }) => query !== left.query || cursor !== left.cursor,
    );
    leftLists = [...others, left].slice(-MAX_LEFT_LISTS);
  }
  const trail =
    selection.trail === undefined
      ? []
      : Array.isArray(selection.trail)
        ? selection.trail.map(String)
        : [String(selection.trail)];
  if (fromDetail && (parent.asset !== target.assetId || parent.incarnation !== target.incarnation))
    trail.push(JSON.stringify({ ...parent, trail: undefined }));
  cardOpener = fromDetail && typeof opener === 'function' ? opener : undefined;
  await router.push({
    path: '/',
    query: {
      ...selection,
      origin: selection.asset ? selection.origin : JSON.stringify({ ...parent, origin: undefined }),
      localSearch: undefined,
      localKind: undefined,
      localFilter: undefined,
      localCursor: undefined,
      trail: trail.length ? trail : undefined,
      // This tells about one way to a card, so it never stays for the next one.
      outside: outside ? target.assetId : undefined,
      asset: target.assetId,
      incarnation: target.incarnation,
    },
  });
  cardOpener = undefined;
}
async function openTargetInOwnScope(target: AssetRef) {
  const selection: LocationQuery = {
    ...route.query,
    scope: [target.assetId],
    scopeInc: [target.incarnation],
  };
  delete selection.search;
  delete selection.kind;
  delete selection.filter;
  delete selection.cursor;
  await open(target, selection, route.query);
}
async function openResolvedIdentity() {
  const original = resolvedAlias.value?.original;
  const canonical = resolvedAlias.value?.canonical?.target;
  if (!original || !canonical) return;
  const scope = roots().map((root) => (key(root) === key(original) ? canonical : root));
  await open(canonical, {
    ...route.query,
    scope: scope.map((root) => root.assetId),
    scopeInc: scope.map((root) => root.incarnation),
  });
}
/** An address by what it selects, whatever order its parameters were written in. */
function selectionAt(to: string | { path: string; query: LocationQueryRaw }) {
  const { path, query } = router.resolve(router.resolve(to).fullPath);
  return JSON.stringify([path, Object.entries(query).sort(([a], [b]) => (a < b ? -1 : 1))]);
}
/**
 * Returns to where the card was opened. When that is the previous step of the history, this
 * takes the step back; a new one would make the next Back open the closed card again.
 */
async function returnTo(query: LocationQueryRaw) {
  const to = { path: '/', query };
  const { back } = router.options.history.state;
  if (typeof back === 'string' && selectionAt(back) === selectionAt(to)) router.back();
  else await router.push(to);
}
async function closeDetail() {
  chosenAddress = '';
  const trail = parameters('trail');
  const parent = trail.pop();
  if (parent) {
    try {
      const restored = selectionState(parent);
      if (typeof restored.asset !== 'string' || typeof restored.incarnation !== 'string')
        throw Error(t('workspace.errors.parent'));
      await returnTo({ ...restored, trail: trail.length ? trail : undefined });
    } catch (e) {
      error.value = requestMessage(e);
    }
  } else if (typeof route.query.origin === 'string') {
    try {
      await returnTo(selectionState(route.query.origin));
    } catch (e) {
      error.value = requestMessage(e);
    }
  } else
    await returnTo({
      ...route.query,
      asset: undefined,
      incarnation: undefined,
      trail: undefined,
      localSearch: undefined,
      localKind: undefined,
      localFilter: undefined,
      localCursor: undefined,
    });
}
function returnToOpener(left: LeftList) {
  if (!left.opener || departed()) return;
  markAgain(left.row);
  const former = left.opener.deref();
  if (former?.isConnected) return giveFocus(former, { preventScroll: true });
  // The tree of a phone has closed since; the same resource in the list can be off the screen.
  const options = { preventScroll: scrolled() };
  if (left.row && phone.value) return pathBar.value?.focusTree(options);
  const link = linkInList(left.target);
  if (link) giveFocus(link, { preventScroll: true });
  // A search has taken the place of the row in the tree.
  else if (!left.row || !treePane.value?.focusSearch()) pathBar.value?.focus(options);
}
/** What opens a resource from its row, when the list on the screen has one. */
function linkInList(target: string) {
  const row = document.querySelector(`[data-resource="${CSS.escape(target)}"]`);
  return row?.querySelector<HTMLElement>('.resource-link, .resource-action.mono');
}
/** A card opened by its address has no opener; its own row is the nearest place to go on from. */
function focusAfterCard(target: string) {
  const { activeElement } = document;
  // The person is already somewhere else.
  if (activeElement && activeElement !== document.body) return;
  const link = linkInList(target);
  const options = { preventScroll: scrolled() };
  if (link) giveFocus(link, options);
  else pathBar.value?.focus(options);
}
watch(detail, async (value, previous) => {
  await nextTick();
  if (value && key(value.item?.target) !== key(previous?.item?.target) && !departed()) {
    const opener = returnedMarks?.opener?.();
    if (opener) {
      giveFocus(opener, { preventScroll: true });
      showCardHead();
    } else goToCard();
  }
  if (!value && previous && !error.value) {
    const left = leftList();
    if (left) {
      // A step back has its own marks already; those kept with the card may be older.
      if (returnedMarks?.query !== loadedQuery) {
        members.value = left.members;
        selectionRevision.value = left.revision;
      }
      // The rows that opened the card can be about to give way to those of a new search.
      treePane.value?.applySearch();
      await nextTick();
      if (departed()) return;
      returnToOpener(left);
      if (!scrolled()) window.scrollTo(0, left.scroll);
    } else if (!departed()) {
      if (!scrolled()) window.scrollTo(0, 0);
      focusAfterCard(key(previous.item?.target));
    }
  }
});
function selectionState(encoded: string): LocationQuery {
  const value: unknown = JSON.parse(encoded);
  if (
    !value ||
    typeof value !== 'object' ||
    Array.isArray(value) ||
    !Object.values(value).every(
      (v) =>
        typeof v === 'string' ||
        v === null ||
        (Array.isArray(v) && v.every((x) => typeof x === 'string' || x === null)),
    )
  )
    throw Error(t('workspace.errors.selection'));
  return value as LocationQuery;
}
function withoutContinuation(selection: LocationQuery, origin = true): LocationQuery {
  const next = { ...selection };
  delete next.cursor;
  delete next.localCursor;
  if (origin && next.origin !== undefined) {
    try {
      if (typeof next.origin !== 'string') throw Error(t('workspace.errors.selection'));
      next.origin = JSON.stringify(withoutContinuation(selectionState(next.origin), false));
    } catch {
      delete next.origin;
    }
  }
  return next;
}
function currentSelectionWithoutContinuation(): LocationQuery {
  const next = withoutContinuation(route.query);
  const trail = parameters('trail');
  if (trail.length) {
    const retained = trail.flatMap((value) => {
      try {
        return [JSON.stringify(withoutContinuation(selectionState(value)))];
      } catch {
        return [];
      }
    });
    if (retained.length) next.trail = retained;
    else delete next.trail;
  }
  return next;
}
async function saved(target?: AssetRef) {
  const source = route.fullPath;
  // A load still running read the inventory before this save; it must not end the wait.
  const turn = ++generation;
  loading.value = true;
  editor.value = '';
  notice.value = t('workspace.messages.saved');
  refreshNetworkNavigation();
  try {
    const next = currentSelectionWithoutContinuation();
    await workspace.readSession();
    if (source !== route.fullPath || turn !== generation) return;
    if (target && key(target) !== key(detail.value?.item?.target)) await open(target, next);
    else {
      const changed = router.resolve({ path: '/', query: next }).fullPath !== route.fullPath;
      await router.replace({ path: '/', query: next });
      if (!changed) void load();
    }
    // Route-driven and explicit reloads share the detail completion, not the list's lifetime.
    await nextTick();
    await detailRefresh;
    await nextTick();
  } catch (e) {
    if (source === route.fullPath && turn === generation) {
      error.value = requestMessage(e);
      loading.value = false;
    }
  }
}
/** These panels read on their own and stay in place, so a failed read is repeated from here. */
function refreshPanels() {
  void responsibilityPanel.value?.refresh();
  void accountPanel.value?.refresh();
}
async function reloadSelection() {
  refreshNetworkNavigation();
  refreshPanels();
  if (savedLayoutBlocked.value) layoutHistory.value++;
  const source = route.fullPath;
  const turn = generation;
  try {
    const next = currentSelectionWithoutContinuation();
    if (router.resolve({ path: '/', query: next }).fullPath !== route.fullPath)
      await router.replace({ path: '/', query: next });
    else await load();
  } catch (e) {
    if (source === route.fullPath && turn === generation) {
      error.value = requestMessage(e);
      loading.value = false;
    }
  }
}
async function refreshSelection() {
  if (page.value.revision >= latestExportRevision.value) {
    selectionRevision.value = page.value.revision;
    return;
  }
  // An expired cursor must be discarded before accepting a current list revision.
  refreshSelectionOnLoad = members.value;
  await reloadSelection();
}
function refreshInventory() {
  refreshNetworkNavigation();
  refreshPanels();
  return load();
}
function refreshNetworkNavigation() {
  if (query.value.view !== model.View.NETWORK) return;
  siteCursor.value = undefined;
  siteNext.value = undefined;
  void loadSites();
}
const inventory = useLiveInventoryStore();
const opened = ref(false);
const inventoryChanged = computed(() => opened.value && inventory.revision > page.value.revision);
// A page cursor belongs to one revision.
const refreshHeld = computed(() => !!route.query.cursor || !!route.query.localCursor);
/** The background load that is running; revisions that arrive meanwhile are read once after it. */
const backgroundTurn = ref<number>();
/** The message of a failed read that left nothing shown, until a read succeeds. */
const failedRead = ref('');
/** A background read failed, so what is shown stays older than the inventory. */
const refreshFailed = ref(false);
let requestedRevision = 0n;
let reconnected = false;
watch(
  [
    () => inventory.revision,
    () => inventory.connectionLost,
    () => inventory.openForms,
    loading,
    refreshHeld,
    opened,
    backgroundTurn,
  ],
  () => {
    // After a reconnect the same revision is read again if the earlier read failed.
    if (inventory.connectionLost) {
      requestedRevision = 0n;
      reconnected = true;
      return;
    }
    if (
      !inventoryChanged.value ||
      loading.value ||
      backgroundTurn.value !== undefined ||
      inventory.openForms ||
      refreshHeld.value ||
      inventory.revision === requestedRevision
    )
      return;
    // On a working connection a failed read is repeated only by the person.
    if (failedRead.value && !reconnected) return;
    reconnected = false;
    requestedRevision = inventory.revision;
    refreshNetworkNavigation();
    void load({ background: true });
  },
);
function create() {
  if (loading.value) return;
  editing.value = undefined;
  editor.value = 'asset';
}
function edit() {
  editing.value = detail.value?.item;
  editor.value = 'asset';
}
async function useView(v: model.SavedView) {
  const source = route.fullPath;
  const intent = ++viewIntent;
  const current = () => intent === viewIntent && source === route.fullPath;
  try {
    v = await currentView(v.id, current);
    if (!current()) return;
  } catch (failure) {
    if (current()) error.value = requestMessage(failure);
    return;
  }
  if (!v.query) return;
  const q = v.query;
  const json = model.Query.toJson(q);
  const filter =
    q.predicates.length && json && typeof json === 'object' && !Array.isArray(json)
      ? JSON.stringify(json.predicates)
      : undefined;
  acceptLayout(q.network?.layout?.pins ?? []);
  // A card has no filter of unplaced resources, so a view with one was saved in a branch.
  const inBranch = q.unplaced || (q.view === model.View.NETWORK && !q.levelOnly);
  const branchFocus = inBranch ? q.focus : undefined;
  const localFocus = branchFocus ? undefined : q.focus;
  await router.push({
    path: '/',
    query: {
      view: String(q.view),
      search: localFocus ? undefined : q.search || undefined,
      localSearch: localFocus ? q.search || undefined : undefined,
      columns: q.columns.join(','),
      sort: q.sort,
      desc: q.descending ? '1' : undefined,
      unplaced: q.unplaced ? '1' : undefined,
      kind: localFocus ? undefined : q.kinds.map(String),
      localKind: localFocus ? q.kinds.map(String) : undefined,
      scope: q.roots.map((t) => t.assetId),
      scopeInc: q.roots.map((t) => t.incarnation),
      filter: localFocus ? undefined : filter,
      localFilter: localFocus ? filter : undefined,
      responsibility: q.responsibility
        ? JSON.stringify(model.ResponsibilityFilter.toJson(q.responsibility))
        : undefined,
      asset: localFocus?.assetId,
      incarnation: localFocus?.incarnation,
      branch: branchFocus?.assetId,
      branchInc: branchFocus?.incarnation,
      site: q.network?.sites.map((s) => s.assetId),
      siteInc: q.network?.sites.map((s) => s.incarnation),
      unknownSite: q.network?.unplaced ? '1' : undefined,
      networkTable: q.network?.layout?.table ? '1' : undefined,
      saved: v.id,
    },
  });
}
async function currentView(id: string, current: () => boolean) {
  const result = await call({ oneofKind: 'views', views: {} });
  if (result.oneofKind !== 'views') throw Error(t('workspace.errors.views'));
  if (current()) views.value = result.views.items;
  const view = result.views.items.find((view) => view.id === id);
  if (!view) throw Error(t('workspace.errors.view'));
  return view;
}
async function exportCsv(exact: boolean) {
  if (exportBusy.value) return;
  if (
    exact &&
    (selectionRevision.value === undefined || !members.value.length || selectionStale.value)
  )
    return;
  const request = new AbortController();
  exportRequest = request;
  exportBusy.value = true;
  try {
    const selection: model.Export['selection'] = exact
      ? {
          oneofKind: 'selected',
          selected: model.ExportSelection.create(
            present({
              targets: members.value.map((member) => member.target),
              columns: exportColumns.value,
              expected: selectionRevision.value,
              includePrefixCidr: exportPrefixCidr.value,
            }),
          ),
        }
      : { oneofKind: 'query', query: model.Query.create(query.value) };
    const result = await call(
      { oneofKind: 'export', export: { selection, spreadsheet: true } },
      undefined,
      request.signal,
    );
    if (request.signal.aborted || exportRequest !== request) return;
    if (result.oneofKind !== 'download') throw Error(t('workspace.errors.export'));
    observeExportRevision(result.download.revision);
    downloadCsv(result.download.csv);
    if (result.download.incomplete) notice.value = t('workspace.messages.exportIncomplete');
  } catch (e) {
    if (!request.signal.aborted) error.value = requestMessage(e);
  } finally {
    if (exportRequest === request) {
      exportRequest = undefined;
      exportBusy.value = false;
    }
  }
}
function scopeToDetail() {
  const target = detail.value?.item?.target;
  return change({
    scope: target?.assetId,
    scopeInc: target?.incarnation,
    asset: undefined,
    incarnation: undefined,
    trail: undefined,
  });
}
function savedInPanel(message: 'factsSaved' | 'positionSaved' | 'cableEndSaved') {
  notice.value = t(`workspace.messages.${message}`);
  void load();
}
function removeParticipant(participant: model.Participant) {
  participantRemoval.value = participant;
  editor.value = 'member';
}
async function removeRelation(relation: Relation) {
  // Navigation can change the focus while this relationship is still visible.
  const roots = [relation.from, relation.to].filter((target): target is AssetRef => !!target);
  try {
    await call(
      { oneofKind: 'relation', relation: { relation, remove: true } },
      model.WorkingContext.create({ roots, expected: page.value.revision }),
    );
    await saved();
  } catch (e) {
    error.value = requestMessage(e);
  }
}
function allocate() {
  if (loading.value) return;
  editing.value = undefined;
  editor.value = 'network';
}
type Handlers<Name extends string> = Record<Name, () => unknown>;
const workspaceActions: Handlers<
  'scene' | 'refresh' | 'export' | 'importCsv' | 'importHost' | 'schema' | 'create'
> = {
  scene: () => {
    spatial.value = !spatial.value;
  },
  refresh: refreshInventory,
  export: () => exportCsv(false),
  importCsv: () => {
    editor.value = 'import';
  },
  importHost: () => {
    editor.value = 'host-import';
  },
  schema: () => {
    editor.value = 'schema';
  },
  create,
};
const selectionActions: Handlers<
  'download' | 'fields' | 'refresh' | 'scope' | 'devices' | 'compare' | 'segment' | 'bulk' | 'clear'
> = {
  download: () => exportCsv(true),
  fields: () => {
    exportSettings.value = true;
  },
  refresh: refreshSelection,
  scope: selectedScope,
  devices: reviewSelectedFacts,
  compare: compareIdentity,
  segment: () => recordSegment(selectedItems.value),
  bulk: () => {
    editor.value = 'bulk';
  },
  clear: () => {
    selected.value = [];
  },
};
function viewSaved(viewId: string | undefined, submitted: model.Query) {
  if (viewId && route.query.saved === viewId && savedQuery.value === submitted) {
    acceptLayout(submitted.network?.layout?.pins ?? []);
  }
  void saved();
}
const layoutHistory = ref(0);
let historyTarget: string | undefined;
onUnmounted(
  router.options.history.listen((to) => {
    historyTarget = router.resolve(to).fullPath;
    chosenAddress = '';
  }),
);
onUnmounted(
  router.afterEach((to, from, failure) => {
    if (to.fullPath !== historyTarget) return;
    historyTarget = undefined;
    // A pop can reopen the map without changing either the view or its saved ID.
    if (
      !failure &&
      topology.value &&
      (from.query.networkTable === '1' || from.query.asset) &&
      typeof to.query.saved === 'string' &&
      to.query.saved === from.query.saved &&
      to.query.view === from.query.view
    ) {
      layoutHistory.value++;
    }
  }),
);
watch(
  [() => route.query.saved, () => query.value.view === model.View.NETWORK, layoutHistory],
  async ([id, network], [previousId], cleanup) => {
    if (id !== previousId) acceptLayout([]);
    layoutReady.value = false;
    if (!network || typeof id !== 'string') return;
    let cancelled = false;
    cleanup(() => {
      cancelled = true;
    });
    const current = () => !cancelled && route.query.saved === id;
    try {
      const view = await currentView(id, current);
      if (!current()) return;
      replaceSavedPins(view.query?.network?.layout?.pins ?? []);
      layoutReady.value = true;
    } catch (failure) {
      if (current()) {
        savedPins.value = [];
        error.value = requestMessage(failure);
      }
    }
  },
  { immediate: true },
);
watch(
  () => route.fullPath,
  () => {
    viewIntent++;
  },
  { flush: 'sync' },
);
watch(
  [
    () => route.query.asset,
    () => route.query.incarnation,
    () => query.value.roots.map(key).join('|'),
    () => key(query.value.focus),
    () => query.value.view,
    () => route.query.saved,
  ],
  () => {
    ownerRequestContext.value = undefined;
    recordingContainer.value = undefined;
  },
);
watch(
  () => route.fullPath,
  () => {
    if (
      powerCorrection.value !==
      key(
        route.query.asset && route.query.incarnation
          ? { assetId: String(route.query.asset), incarnation: String(route.query.incarnation) }
          : undefined,
      )
    )
      powerCorrection.value = undefined;
  },
);
watch(
  () => route.fullPath,
  () => {
    // A failed start left no session, without which the page could only be looked at.
    if (opened.value && !identity.value) void begin();
    else void load();
  },
);
watch(
  () => query.value.view === model.View.NETWORK,
  (network) => {
    if (network) void loadSites();
    else siteRequest?.abort();
  },
  { immediate: true },
);
// The loading mark is shared with the next page, so nothing that this one started may change it.
onUnmounted(() => {
  generation++;
  inventoryRequest?.abort();
  siteRequest?.abort();
  loading.value = false;
});
async function begin() {
  const turn = generation;
  try {
    await workspace.readSession();
    // The page was left, or its address changed and is being read already.
    if (turn !== generation) return;
    await load();
  } catch (e) {
    error.value = requestMessage(e);
  } finally {
    opened.value = true;
  }
}
onMounted(begin);
defineExpose({
  selectView: (view: model.View) => change({ view: String(view), kind: undefined }),
  saveView: () => {
    editor.value = 'view';
  },
  openView: useView,
  refresh: refreshInventory,
  scope,
  openFound,
});
</script>
<template>
  <q-page class="workspace-gutter q-pb-xl">
    <ContainerRecreationPanel
      v-if="identity && !route.query.asset && !detail?.item"
      ref="recreationPanel"
      :working="working"
      :writable="identity.writable"
      :visible-workloads="visibleRecreationWorkloads"
      :refresh-current="reloadSelection"
      @indicators="setRecreationIndicators"
      @changed="saved()"
      @open="openTargetInOwnScope"
    />
    <div class="workspace-head row items-center justify-between q-col-gutter-sm">
      <!-- As wide as its text: actions that no longer fit beside it go to the next line. -->
      <div>
        <h1 :class="{ 'text-subtitle1': detailOnly }">{{ currentTitle }}</h1>
        <p v-if="viewName && $q.screen.width >= 1440" class="workspace-description">
          {{ $t(`workspace.views.${viewName}.description`) }}
        </p>
      </div>
      <div v-if="!detailOnly">
        <WorkspaceActions
          :identity="identity"
          :loading="loading"
          :exporting="exportBusy"
          :scene="spatialView ? spatial : undefined"
          @run="(action) => workspaceActions[action]()"
        />
      </div>
    </div>
    <WorkspacePath
      ref="pathBar"
      :roots="query.roots"
      :root-paths="rootPaths"
      :descriptions="descriptions"
      :path="place?.path"
      :words="toldWords"
      :current="place"
      :card="!!place?.card"
      :contents="!!place?.contents"
      :childless="!!place?.childless"
      :matching="conditions.length > 0"
      :navigable="phone && !!navigator"
      :outside="outside"
      @return="closeDetail"
      @navigate="openTreeScreen"
      @start="chooseBranch()"
      @browse="(target, name) => chooseBranch(target, { name })"
      @open="openListed"
      @contents="showContents"
      @clear="change({ scope: undefined, scopeInc: undefined })"
    />
    <Teleport v-if="navigator && !phone && navigationOpen" defer to="#workspace-tree">
      <ResourceNavigator
        ref="treePane"
        :navigator="navigator"
        :selected="key(place?.target)"
        :way="currentWay?.keys"
        :phone="false"
        actions="#workspace-tree-actions"
        @browse="browseFromTree"
        @open="openFromTree"
      />
    </Teleport>
    <!-- The dialog cannot know whether the person has chosen something, so the page moves the focus. -->
    <q-dialog
      v-model="treeScreen"
      maximized
      no-refocus
      :transition-duration="0"
      @hide="treeScreenClosed"
    >
      <q-card class="column no-wrap">
        <div class="row items-center no-wrap q-pr-sm">
          <q-btn
            class="col"
            flat
            no-caps
            align="left"
            icon="o_arrow_back"
            :label="$t('workspace.tree.close')"
            @click="treeScreen = false"
          />
          <div id="tree-screen-actions" />
        </div>
        <ResourceNavigator
          v-if="navigator"
          :navigator="navigator"
          :selected="key(place?.target)"
          :way="currentWay?.keys"
          phone
          actions="#tree-screen-actions"
          @browse="browseFromTree"
          @open="openFromTree"
        />
      </q-card>
    </q-dialog>
    <CategoryNav
      v-if="!detailOnly"
      :inert="viewLeaving"
      :view="shown.view"
      :kinds="query.kinds"
      @select="(kinds) => change({ kind: kinds.length ? kinds.map(String) : undefined })"
    />
    <q-btn
      v-if="sceneShown"
      class="q-mb-sm"
      outline
      rounded
      no-caps
      color="primary"
      :label="$t('workspace.messages.returnToTable')"
      @click="spatial = false"
    />
    <q-banner v-if="inventory.connectionLost" class="bg-warning text-dark" role="status">{{
      $t('live.connectionLost')
    }}</q-banner>
    <q-banner
      v-else-if="inventoryChanged && (refreshHeld || refreshFailed) && !failedRead"
      class="bg-info text-dark"
      role="status"
      >{{ $t('live.changed')
      }}<template #action
        ><q-btn flat no-caps :label="$t('live.show')" @click="reloadSelection" /></template
    ></q-banner>
    <q-banner v-if="notice" dense rounded inline-actions class="notice q-mb-md" role="status"
      >{{ notice
      }}<template #action
        ><q-btn
          flat
          round
          dense
          icon="o_close"
          :aria-label="$t('workspace.messages.dismiss')"
          @click="notice = ''" /></template
    ></q-banner>
    <q-banner v-if="error" rounded class="bg-negative text-white q-mb-md text-break" role="alert">
      {{ error }}
      <template #action>
        <q-btn
          flat
          rounded
          no-caps
          :label="$t('workspace.messages.reload')"
          @click="reloadSelection"
        />
        <q-btn
          v-if="route.query.asset && route.query.incarnation"
          flat
          rounded
          no-caps
          :label="$t('workspace.messages.locate')"
          @click="resolveIdentityReference"
        />
      </template>
    </q-banner>
    <section v-if="resolvedAlias?.canonical" :aria-label="$t('workspace.messages.corrected')">
      <p>
        {{
          $t('workspace.messages.correctedText', {
            original: resolvedAlias.original?.assetId ?? '',
            name: display(resolvedAlias.canonical.fields.find((v) => v.name === 'name')),
          })
        }}
      </p>
      <q-btn
        outline
        rounded
        no-caps
        color="primary"
        :label="$t('workspace.messages.openRetained')"
        @click="openResolvedIdentity"
      />
    </section>
    <div class="workspace-content" :class="{ split: !!detail?.item }">
      <PhysicalScene
        v-if="sceneShown"
        :items="rowsForeign ? [] : page.items"
        :focus="detail?.item"
        :working="working"
        :inactive="loading"
        @open="openListed"
      />
      <section
        v-show="!sceneShown && !detailOnly"
        class="inventory"
        :aria-label="$t('workspace.inventory.label')"
      >
        <div
          class="inventory-toolbar row items-center q-col-gutter-sm"
          :class="compact ? 'q-pa-sm' : 'q-pa-md'"
        >
          <div class="col-12 col-sm">
            <!-- The field cancels the default action of a click inside it, so its button cannot submit the form. -->
            <q-form @submit="searchInventory">
              <q-input
                v-model="search"
                outlined
                dense
                maxlength="256"
                :label="$t('workspace.inventory.search')"
              >
                <template #append>
                  <q-btn
                    flat
                    round
                    dense
                    color="primary"
                    icon="o_search"
                    :aria-label="$t('workspace.inventory.submitSearch')"
                    @click="searchInventory"
                  />
                </template>
              </q-input>
            </q-form>
          </div>
          <div class="row items-center q-gutter-x-sm">
            <q-btn
              flat
              rounded
              no-caps
              color="primary"
              padding="sm"
              :aria-label="$t('workspace.inventory.kinds')"
              :label="
                query.kinds.length
                  ? $t('workspace.inventory.counted', {
                      label: $t('workspace.inventory.kinds'),
                      count: query.kinds.length,
                    })
                  : $t('workspace.inventory.kinds')
              "
              @click="editor = 'kinds'"
            />
            <q-btn
              flat
              rounded
              no-caps
              color="primary"
              padding="sm"
              :label="
                query.predicates.length
                  ? $t('workspace.inventory.counted', {
                      label: $t('workspace.inventory.filter'),
                      count: query.predicates.length,
                    })
                  : $t('workspace.inventory.filter')
              "
              @click="editor = 'filter'"
            />
            <q-checkbox
              :model-value="query.unplaced"
              :label="$t('workspace.inventory.unplaced')"
              @update:model-value="(unplaced) => change({ unplaced: unplaced ? '1' : undefined })"
            />
          </div>
        </div>
        <NetworkSelectors
          v-if="shown.view === model.View.NETWORK && !shown.opened"
          :inert="viewLeaving"
          :sites="sites"
          :unknown-site="unknownSite"
          :site-options="siteOptions"
          :has-previous-sites="!!siteCursor"
          :has-next-sites="!!siteNext"
          :site-error="siteError"
          :project="String(route.query.project ?? '')"
          :has-roots="query.roots.length > 0"
          :projects="projects"
          :topology="topology"
          @site="chooseSite"
          @remove-site="removeSite"
          @first-sites="loadSites()"
          @next-sites="loadSites(siteNext)"
          @retry-sites="loadSites(retrySiteCursor)"
          @project="chooseProject"
          @topology="(shown) => change({ networkTable: shown ? undefined : '1' })"
        />
        <div class="table-meta row items-center justify-between q-px-md q-py-xs">
          <div class="row items-center">
            <span v-if="listed && !rowsForeign"
              >{{
                $t(
                  'workspace.inventory.total',
                  { count: page.total.toString() },
                  Number(page.total),
                )
              }}<span v-if="loading" class="shown-late">
                · {{ $t('workspace.inventory.loading') }}</span
              ></span
            >
          </div>
          <div>
            <q-btn
              v-if="!shown.topology"
              flat
              rounded
              no-caps
              color="primary"
              :label="$t('workspace.inventory.columns')"
              @click="editor = 'columns'"
            />
            <q-btn
              flat
              rounded
              no-caps
              color="primary"
              :label="$t('workspace.inventory.saveView')"
              @click="editor = 'view'"
            />
            <q-btn
              v-if="activeView"
              flat
              rounded
              no-caps
              color="primary"
              :label="$t('workspace.inventory.reset')"
              @click="useView(activeView)"
            />
            <q-btn
              v-if="
                identity?.writable &&
                shown.view === model.View.NETWORK &&
                actions.allocations.length
              "
              flat
              rounded
              no-caps
              color="primary"
              :disable="loading"
              :label="$t('workspace.inventory.allocate')"
              @click="allocate"
            />
          </div>
        </div>
        <div ref="results" class="inventory-results relative-position" tabindex="-1">
          <div v-if="rowsForeign" class="absolute-full overflow-hidden q-pa-md">
            <div role="status">{{ $t('workspace.tree.loading') }}</div>
            <q-skeleton v-for="index in 3" :key="index" type="text" width="60%" />
          </div>
          <div :class="{ invisible: rowsForeign }" :inert="rowsForeign">
            <div v-if="query.predicates.length || query.responsibility" class="q-px-md">
              <q-chip
                v-for="(p, index) in query.predicates"
                :key="index"
                removable
                :remove-aria-label="$t('workspace.inventory.removeFilter', { number: index + 1 })"
                @remove="
                  filters(
                    query.predicates.filter((_, i) => i !== index),
                    query.responsibility,
                  )
                "
                >{{ conditionText(p) }}</q-chip
              >
              <q-chip
                v-if="query.responsibility"
                removable
                :remove-aria-label="$t('workspace.inventory.removeResponsibility')"
                @remove="filters(query.predicates)"
                >{{ responsibilityText(query.responsibility) }}</q-chip
              >
            </div>
            <section
              v-if="
                shown.view === model.View.NETWORK &&
                !shown.opened &&
                listed &&
                !error &&
                page.total === 0n &&
                shown.restricted
              "
              class="q-pa-md"
              :aria-label="$t('workspace.recovery.label')"
            >
              <h3>{{ $t('workspace.recovery.title') }}</h3>
              <p>{{ $t('workspace.recovery.hint') }}</p>
              <q-list separator>
                <q-item v-for="restriction in scopeRestrictions" :key="restriction.id">
                  <q-item-section class="items-start text-break">
                    <q-btn
                      outline
                      rounded
                      no-caps
                      color="primary"
                      :disable="scopeBusy || loading"
                      :label="
                        $t('workspace.recovery.remove', {
                          kind: restriction.id,
                          name: restriction.name,
                        })
                      "
                      @click="relaxScope(restriction.id)"
                    />
                    <q-item-label caption>{{
                      $t('workspace.recovery.keep', { names: remainingScope(restriction.id) })
                    }}</q-item-label>
                    <q-item-label v-if="scopeProbe.has(restriction.id)" caption role="status">{{
                      scopeProbe.get(restriction.id)
                    }}</q-item-label>
                  </q-item-section>
                </q-item>
              </q-list>
              <q-btn
                v-if="scopeRestrictions.length > 1"
                flat
                rounded
                no-caps
                color="primary"
                :disable="scopeBusy || loading"
                :label="$t('workspace.recovery.check')"
                @click="checkScopeFilters"
              />
            </section>
            <div v-if="scopeUndo?.applied === route.fullPath" class="q-px-md" role="status">
              {{ $t('workspace.network.adjusted')
              }}<q-btn
                flat
                rounded
                no-caps
                color="primary"
                :label="$t('workspace.network.undo')"
                @click="undoScopeRelaxation"
              />
            </div>
            <KeepAlive
              ><NetworkTopology
                v-if="shown.topologyMode || (query.view === model.View.NETWORK && neighborhoodRoot)"
                v-show="topologyVisible"
                :page="shown.topologyMode ? topologyPage : page"
                :table="!shown.topologyMode"
                :name="resourceName"
                :pins="pins"
                :selected="detail?.item?.target"
                :root="neighborhoodRoot"
                :scope="neighborhoodScope"
                :sites="sites"
                :unplaced="unknownSite"
                :visible="topologyVisible"
                :loading="loading"
                @open="openFromTopology"
                @boundary="openNetworkBoundary"
                @close-neighborhood="closeNeighborhood"
                @show-map="change({ networkTable: undefined })"
                @pin="pin"
                @clear="clearPins"
            /></KeepAlive>
            <template v-if="!shown.topology">
              <SelectedResources
                v-if="selected.length"
                :members="members"
                :stale="selectionStale"
                :loading="loading"
                :exporting="exportBusy"
                :column-count="exportColumns.length"
                :prefix-cidr="
                  exportPrefixCidr &&
                  exportColumns.includes('name') &&
                  !exportColumns.includes('cidr')
                "
                :devices="selectedDevices"
                :comparable="comparable"
                :segmentable="segmentable"
                :changeable="!!identity?.writable && allSelectedVisible"
                @run="(action) => selectionActions[action]()"
                @remove="
                  (target) => {
                    selected = selected.filter((id) => id !== key(target));
                  }
                "
              />
              <InventoryTable
                v-model:selected="selected"
                v-model:selecting="selectMode"
                :items="page.items"
                :contexts="rowContexts"
                :columns="columnLabels"
                :sort="query.sort"
                :descending="query.descending"
                :loading="loading"
                :pending="!listed && !error"
                :opened="key(detail?.item?.target)"
                :grouping="shown.grouping"
                :recreation="recreationRows"
                :phone="phone"
                @open="openListed"
                @owner="filterOwner"
                @recreation="(target) => recreationPanel?.showFor(target)"
                @sort="sortBy"
              />
            </template>
            <div
              v-if="!page.items.length && listed && !error && !neighborhoodRoot"
              class="column items-center text-center q-pa-lg"
            >
              <q-icon name="o_grid_view" size="lg" color="primary" />
              <h2 class="q-mt-sm">{{ $t(`workspace.empty.${shown.empty}`) }}</h2>
              <p class="text-grey-8">{{ $t(`workspace.empty.${shown.empty}Hint`) }}</p>
              <q-btn
                v-if="!place?.card && emptyOwner"
                outline
                rounded
                no-caps
                color="primary"
                class="q-mb-sm"
                :label="$t('workspace.path.openNamed', { name: emptyOwner.name })"
                @click="open(emptyOwner.target)"
              />
              <q-btn
                v-if="identity?.writable"
                unelevated
                rounded
                no-caps
                color="primary"
                :disable="loading"
                :label="$t('workspace.empty.create')"
                @click="create"
              />
            </div>
            <footer class="row items-center justify-between q-pa-md text-grey-8">
              <span>{{
                $t('workspace.inventory.revision', { revision: page.revision.toString() })
              }}</span>
              <div>
                <q-btn
                  v-if="query.cursor"
                  flat
                  rounded
                  no-caps
                  color="primary"
                  :label="$t('workspace.inventory.firstPage')"
                  @click="turnPage()"
                />
                <q-btn
                  flat
                  rounded
                  no-caps
                  color="primary"
                  :disable="!page.next"
                  :label="$t('workspace.inventory.nextPage')"
                  @click="turnPage(page.next)"
                />
              </div>
            </footer>
          </div>
        </div>
      </section>
      <section v-if="detail?.item" class="detail" :aria-label="$t('resourceDetails.label')">
        <ResourceSummary
          ref="summary"
          :item="detail.item"
          :name="detailName"
          :definitions="definitions"
          :writable="!!identity?.writable"
          :phone="phone"
          :nested="parameters('trail').length > 0"
          @close="closeDetail"
          @scope="scopeToDetail"
          @edit="edit"
          @explore="exploreNeighborhood(detail.item.target)"
        />
        <LocalResources
          v-if="phone"
          :view="query.view"
          :items="
            rowsForeign ? [] : page.items.filter((i) => key(i.target) !== key(detail?.item?.target))
          "
          :contexts="rowContexts"
          :pending="rowsForeign"
          :listed="listed"
          :more="!!page.next && !rowsForeign"
          :conditions="conditions"
          :creatable="!!identity?.writable && actions.creations.length > 0"
          :allocatable="
            !!identity?.writable &&
            query.view === model.View.NETWORK &&
            actions.allocations.length > 0
          "
          :loading="loading"
          :name="resourceName"
          @view="(view) => change({ view: String(view), kind: undefined })"
          @unfilter="
            change({
              search: undefined,
              kind: undefined,
              filter: undefined,
              responsibility: undefined,
            })
          "
          @create="create"
          @allocate="allocate"
          @open="openListed"
          @next="change({ cursor: page.next })"
        />
        <AddressAllocation
          v-if="[K.IP_ADDRESS, K.PREFIX, K.VLAN, K.ADDRESS_GROUP].includes(detail.item.kind)"
          :detail="detail"
          :kind="detail.item.kind"
          :writable="!!identity?.writable"
          @review="
            editing = detail.item;
            editor = 'network';
          "
          @assign="editor = 'member'"
          @remove="removeParticipant"
          @open="open"
        />
        <div v-if="identity?.writable" class="row q-gutter-sm">
          <q-btn
            v-if="detail.item.kind === K.ADDRESS_REFERENCE"
            v-bind="secondary"
            :label="$t('resourceDetails.resolveAddress')"
            @click="editor = 'binding'"
          />
          <q-btn
            v-if="[K.DEVICE, K.VIRTUAL_MACHINE].includes(detail.item.kind)"
            v-bind="secondary"
            :disable="detailLoading || detailStale"
            :label="$t('resourceDetails.loadObservations')"
            @click="
              editing = detail.item;
              editor = 'host-refresh';
            "
          />
          <q-btn
            v-if="detail.item.kind === K.VIRTUAL_MACHINE && detail.item.target"
            v-bind="secondary"
            :label="$t('resourceDetails.changeHypervisor')"
            @click="placementVm = detail.item.target"
          />
        </div>
        <CurrentAddresses
          v-for="value in detail.currentAddresses"
          :key="value.sourceId"
          :value="value"
        />
        <IdentityCandidates
          v-if="
            detail.item.target &&
            [K.DEVICE, K.VIRTUAL_MACHINE, K.SOFTWARE_INSTALLATION, K.INTERFACE].includes(
              detail.item.kind,
            )
          "
          :key="'candidates/' + key(detail.item.target)"
          :target="detail.item.target"
          :working="enclosing"
          :reloading="loading"
          @compare="compareCandidate"
        />
        <HostIdentityEvidence :observations="detail.identity" />
        <SegmentPanel
          v-if="detail.item.target && [K.VIRTUAL_MACHINE, K.L2_DOMAIN].includes(detail.item.kind)"
          :key="'segments/' + key(detail.item.target)"
          :inert="detailLeaving"
          :item="detail.item"
          :working="detailWorking"
          :recordable="actions.recordSegment"
          @open="openTargetInOwnScope"
          @edit="recordSegment"
        />
        <p v-if="detailStale" role="status">{{ $t('resourceDetails.stale') }}</p>
        <RequirementsPanel
          v-if="detail.item.target && [K.DEVICE, K.PROVIDER_ACCOUNT].includes(detail.item.kind)"
          :key="key(detail.item.target)"
          :target="detail.item.target"
          :kind="detail.item.kind"
          :refreshing="detailLoading"
          :owner-action-disabled="loading || detailStale"
          :working="working"
          :view="query.view"
          :refresh="saved"
          :initial-question="initialNeighborhoodQuestion"
          @question="rememberNeighborhoodQuestion"
          @review="reviewFindings"
          @owner-request="ownerRequestContext = { account: $event }"
        />
        <PhysicalFacts
          v-if="
            detail.item.target &&
            [
              K.SITE,
              K.RACK,
              K.DEVICE,
              K.PORT,
              K.CABLE,
              K.LOCATION,
              K.PHYSICAL_COMPONENT,
              K.PHYSICAL_POSITION,
              K.POWER_FEED,
            ].includes(detail.item.kind)
          "
          :key="'facts/' + key(detail.item.target)"
          :inert="detailLeaving"
          :target="detail.item.target"
          :kind="detail.item.kind"
          :working="detailWorking"
          :reveal="powerCorrection === key(detail.item.target)"
          @equipment="edit"
          @saved="savedInPanel('factsSaved')"
        />
        <PowerPathsPanel
          v-if="
            detail.item.target &&
            [K.RACK, K.DEVICE, K.PORT, K.PHYSICAL_COMPONENT, K.POWER_FEED].includes(
              detail.item.kind,
            )
          "
          :key="'power/' + key(detail.item.target)"
          :inert="detailLeaving"
          :target="detail.item.target"
          :anchor="detail.item"
          :working="detailWorking"
          :restore="restoredPower"
          @remember="rememberPower"
          @inspect="inspectPower"
        />
        <!-- Keep drafts mounted across navigation. Planning explicitly enters the enclosing selection, preserving its roots rather than the card focus. -->
        <PhysicalPlanner
          v-if="
            detail.item.target &&
            [K.SITE, K.LOCATION, K.RACK, K.PHYSICAL_POSITION, K.CABLE].includes(detail.item.kind)
          "
          :key="'plan/' + key(detail.item.target)"
          :target="detail.item.target"
          :kind="detail.item.kind"
          :working="enclosing"
          :definitions="definitions"
          :inactive="loading"
          @changed="load"
          @open="openTargetInOwnScope"
        />
        <PhysicalPositions
          v-if="
            detail.item.target &&
            [K.RACK, K.DEVICE, K.PORT, K.PHYSICAL_COMPONENT].includes(detail.item.kind)
          "
          :key="'positions/' + key(detail.item.target)"
          :inert="detailLeaving"
          :target="detail.item.target"
          :working="detailWorking"
          @open="open"
          @changed="savedInPanel('positionSaved')"
        />
        <ResponsibilityPanel
          ref="responsibilityPanel"
          :key="'responsibility/' + key(detail.item.target)"
          :inert="detailLeaving"
          :item="detail.item"
          :working="detailWorking"
          @changed="saved()"
          @open="open"
        />
        <CableEnds
          v-if="detail.item.target && detail.item.kind === K.CABLE"
          :key="'ends/' + key(detail.item.target)"
          :target="detail.item.target"
          :working="detailWorking"
          :inactive="loading"
          @changed="savedInPanel('cableEndSaved')"
        />
        <PhysicalOffers
          v-if="
            detail.item.target && [K.RACK, K.PHYSICAL_POSITION, K.DEVICE].includes(detail.item.kind)
          "
          :key="'offers/' + key(detail.item.target)"
          :target="detail.item.target"
          :working="detailWorking"
          :inactive="loading"
          @changed="load"
        />
        <AccountPanel
          v-if="detail.item.kind === K.PROVIDER_ACCOUNT && !detailStale && identity"
          ref="accountPanel"
          :key="'account/' + key(detail.item.target)"
          :inert="detailLeaving"
          :item="detail.item"
          :working="detailWorking"
          :actor="identity.name"
          :definitions="definitions"
          @changed="saved()"
          @open="open"
          @share="editor = 'view'"
        />
        <div v-if="identity?.writable" class="row q-gutter-sm q-mt-sm">
          <q-btn
            v-if="detail.item.target && detail.item.kind !== K.PROVIDER_ACCOUNT"
            v-bind="secondary"
            :disable="loading || detailLoading || detailStale"
            :label="$t('resourceDetails.ownerAction')"
            @click="ownerRequestContext = { target: detail.item.target }"
          />
          <q-btn
            v-if="[K.CONTAINER, K.WORKLOAD].includes(detail.item.kind)"
            v-bind="secondary"
            :disable="loading || detailLoading || detailStale"
            :label="
              $t(
                detail.item.kind === K.CONTAINER
                  ? 'resourceDetails.recordRecreation'
                  : 'resourceDetails.recordInstance',
              )
            "
            @click="recordingContainer = detail.item"
          />
        </div>
        <OwnerRequestEditor
          v-if="ownerRequestContext && identity"
          v-bind="ownerRequestContext"
          :working="working"
          :actor="identity.name"
          :definitions="definitions"
          @close="ownerRequestContext = undefined"
          @saved="saved()"
          @recovered="saved()"
        />
        <ContainerRecreationPanel
          v-if="
            identity &&
            detail.item.target &&
            [
              K.WORKLOAD,
              K.SOFTWARE_INSTALLATION,
              K.DEVICE,
              K.VIRTUAL_MACHINE,
              K.SITE,
              K.LOCATION,
              K.RACK,
            ].includes(detail.item.kind)
          "
          ref="recreationPanel"
          :key="key(detail.item.target)"
          :working="
            model.WorkingContext.create({ roots: [detail.item.target], expected: page.revision })
          "
          :writable="identity.writable"
          :visible-workloads="visibleRecreationWorkloads"
          :refresh-current="reloadSelection"
          @indicators="setRecreationIndicators"
          @changed="saved()"
          @open="openTargetInOwnScope"
        />
        <ContainerRecording
          v-if="recordingContainer && identity"
          :anchor="recordingContainer"
          @close="recordingContainer = undefined"
          @inspect="
            async (workload) => {
              recordingContainer = undefined;
              await openTargetInOwnScope(workload);
            }
          "
          @saved="
            async (workload, instance) => {
              recordingContainer = undefined;
              recordedContainer = { workload, instance };
              await openTargetInOwnScope(workload);
              await saved();
            }
          "
        />
        <p
          v-if="recordedContainer && key(recordedContainer.workload) === key(detail.item.target)"
          role="status"
        >
          {{ $t('resourceDetails.recorded') }}
          <q-btn
            flat
            dense
            no-caps
            color="primary"
            :label="$t('resourceDetails.openRecorded')"
            @click="open(recordedContainer.instance)"
          />
        </p>
        <p v-if="detail.networkNext || networkCursor" class="text-grey-8">
          {{ $t('resourceDetails.network.bounded') }}
        </p>
        <HostNetwork
          v-for="evidence in detail.hostNetwork"
          :key="evidence.sourceId"
          :evidence="evidence"
          @open="open"
        />
        <div v-if="detail.networkNext || networkCursor" class="row q-gutter-sm">
          <q-btn
            v-if="networkCursor"
            flat
            rounded
            no-caps
            color="primary"
            :disable="networkLoading"
            :label="$t('resourceDetails.network.first')"
            @click="networkEvidence()"
          />
          <q-btn
            v-if="detail.networkNext"
            flat
            rounded
            no-caps
            color="primary"
            :disable="networkLoading"
            :label="$t('resourceDetails.network.next')"
            @click="networkEvidence(detail.networkNext)"
          />
        </div>
        <ResourceRelations
          :detail="detail"
          :writable="!!identity?.writable"
          @connect="editor = 'relation'"
          @open="open"
          @remove="removeRelation"
          @next="nextRelations"
        />
        <ResourceEvidence :detail="detail" />
      </section>
    </div>
    <AvailabilityAccess />
    <AssetEditor
      v-if="editor === 'asset'"
      :item="editing"
      :initial-kind="initialKind"
      :initial-hypervisor="
        query.view === model.View.VIRTUALIZATION &&
        query.kinds.length === 1 &&
        query.kinds[0] === K.SOFTWARE_INSTALLATION
      "
      :definitions="definitions"
      :working="working"
      :view="query.view"
      @close="editor = ''"
      @saved="saved"
    />
    <SchemaEditor
      v-if="editor === 'schema'"
      :definitions="definitions"
      :revision="page.revision"
      @close="editor = ''"
      @saved="saved"
    />
    <ImportEditor
      v-if="editor === 'import'"
      :definitions="definitions"
      :working="working"
      @close="editor = ''"
      @saved="saved"
    />
    <HostImportEditor
      v-if="editor === 'host-import'"
      :working="working"
      @close="editor = ''"
      @saved="saved"
    />
    <!-- Keep the opened subject independent of navigation, including uncertain acceptance retries. -->
    <HostImportEditor
      v-if="editor === 'host-refresh' && editing?.target"
      :host="editing"
      :working="model.WorkingContext.create({ roots: [editing.target] })"
      @close="editor = ''"
      @saved="saved"
    />
    <HostIdentityCompare
      v-if="identityPair"
      :left="identityPair.left"
      :right="identityPair.right"
      :working="identityPair.working"
      @close="identityPair = undefined"
      @changed="load()"
    />
    <SegmentEditor
      v-if="segmentDraft"
      :subjects="segmentDraft.subjects"
      :membership="segmentDraft.membership"
      @close="segmentDraft = undefined"
      @saved="
        segmentDraft = undefined;
        saved();
      "
    />
    <VmPlacement
      v-if="placementVm"
      :target="placementVm"
      :working="enclosing"
      @close="placementVm = undefined"
      @saved="placementSaved"
    />
    <ViewEditor
      v-if="editor === 'view' && identity"
      :query="savedQuery"
      :identity="identity"
      :existing="activeView"
      :layout-blocked="savedLayoutBlocked"
      @close="editor = ''"
      @saved="viewSaved"
    />
    <NetworkEditor
      v-if="editor === 'network'"
      :item="editing"
      :group="editing ? detail?.group : undefined"
      :definitions="definitions"
      :working="editing ? enclosing : working"
      :allocations="actions.allocations"
      :view="query.view"
      @close="editor = ''"
      @saved="saved"
      @refresh="refreshInventory"
    />
    <MemberEditor
      v-if="editor === 'member' && detail"
      :detail="detail"
      :working="enclosing"
      :removal="participantRemoval"
      @close="
        editor = '';
        participantRemoval = undefined;
      "
      @saved="
        participantRemoval = undefined;
        saved();
      "
    />
    <FilterEditor
      v-if="editor === 'filter'"
      :definitions="definitions"
      :predicates="query.predicates"
      :responsibility="query.responsibility"
      @close="editor = ''"
      @apply="filters"
    />
    <BulkEditor
      v-if="editor === 'bulk'"
      :items="selectedItems"
      :revision="page.revision"
      :definitions="definitions"
      :working="branch && !route.query.asset ? enclosing : working"
      @close="editor = ''"
      @saved="saved"
    />
    <SelectedRequirements
      v-if="factReview"
      :items="factReview.items"
      :working="factReview.working"
      :definitions="definitions"
      :findings="factReview.findings"
      @close="factReview = undefined"
      @saved="saved"
    />
    <RelationEditor
      v-if="editor === 'relation' && detail?.item?.target"
      :target="detail.item.target"
      :working="enclosing"
      @close="editor = ''"
      @saved="saved"
    />
    <AddressBinding
      v-if="editor === 'binding' && detail?.item"
      :item="detail.item"
      :working="enclosing"
      :definitions="definitions"
      @close="editor = ''"
      @saved="saved"
    />
    <SelectionEditor
      v-if="editor === 'kinds'"
      :title="$t('workspace.columns.kinds')"
      :options="kindOptions"
      :selected="query.kinds.map(String)"
      :allow-empty="true"
      @close="editor = ''"
      @apply="
        (values) => {
          editor = '';
          change({ kind: values });
        }
      "
    />
    <SelectionEditor
      v-if="editor === 'columns'"
      :title="$t('workspace.columns.title')"
      :options="columnOptions"
      :selected="query.columns"
      :allow-empty="false"
      @close="editor = ''"
      @apply="
        (values) => {
          editor = '';
          change({ columns: values.join(',') });
        }
      "
    />
    <ExportDialog
      v-if="exportSettings && selectionRevision !== undefined"
      :targets="members.map((member) => member.target)"
      :columns="exportColumns"
      :options="exportOptions"
      :revision="selectionRevision"
      :include-prefix-cidr="exportPrefixCidr"
      @refreshed="observeExportRevision"
      @close="exportSettings = false"
    />
  </q-page>
</template>
