<script setup lang="ts">
import HostNetwork from '@/components/HostNetwork.vue';
import NetworkTree from '@/components/NetworkTree.vue';
import HostImportEditor from '@/components/HostImportEditor.vue';
import CategoryNav from '@/components/CategoryNav.vue';
import WorkspaceIcon from '@/components/WorkspaceIcon.vue';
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
import { softwareFields } from '@/components/software-fields';
import { equipmentFields } from '@/components/equipment-fields';
import { ref, shallowRef, computed, watch, onMounted, onUnmounted, nextTick, defineAsyncComponent } from 'vue';
const PowerPathsPanel=defineAsyncComponent(()=>import('@/components/PowerPathsPanel.vue'));
const PhysicalPlanner=defineAsyncComponent(()=>import('@/components/PhysicalPlanner.vue'));
const PhysicalScene=defineAsyncComponent(()=>import('@/components/PhysicalScene.vue'));
const NetworkTopology=defineAsyncComponent(()=>import('@/components/NetworkTopology.vue'));
const spatial=ref(false);
const selectMode=ref(false);
function toggleSelection(){if(selectMode.value||selected.value.length){selectMode.value=false;selected.value=[];}else selectMode.value=true;}
import { useRoute, useRouter } from 'vue-router';
import type { LocationQuery } from 'vue-router';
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
import { present } from '@/services/present';
import { useLiveInventoryStore } from '@/stores/live-inventory';
import { call, model, label, display, resourceName as resourceTitle, identityName as identityTitle, key, kinds, enumLabel, AssetKind as K, RelationKind, text, isAccessFailure, requestMessage, type AssetRef, type Relation } from '@/components/api';
const router = useRouter(); const route = useRoute();
const identity = ref<model.Identity>(); const definitions = ref<model.Definition[]>([]); const views = ref<model.SavedView[]>([]);
const ownerRequestContext = ref<{account?: AssetRef; target?: AssetRef}>();
const recordingContainer = ref<model.Item>();
const recordedContainer = ref<{ workload: AssetRef; instance: AssetRef }>();
const recreationPanel=ref<InstanceType<typeof ContainerRecreationPanel>>();
const recreationIndicators=ref(new Set<string>());
const recreationIndicatorsIncomplete=ref(false);
const page = ref(model.Page.create()); const detail = ref<model.Detail>(); const loading = ref(false); const error = ref(''); const notice = ref('');
const topologyPage = ref(model.Page.create());
const detailStale = ref(false);
const detailLoading = ref(false);
const networkCursor = ref<string>(); const networkLoading = ref(false);
const preparedActions = ref(model.Actions.create());
const participantRemoval = ref<model.Participant>();
const actions = computed(() => loading.value ? model.Actions.create() : preparedActions.value);
const editor = ref<'' | 'asset' | 'schema' | 'import' | 'host-import' | 'host-refresh' | 'view' | 'network' | 'bulk' | 'relation' | 'member' | 'filter' | 'kinds' | 'columns' | 'binding'>(''); const editing = ref<model.Item>();
const initialKind = computed(() => query.value.kinds.length===1 ? query.value.kinds[0] as K : ({ [model.View.OVERVIEW]: K.DEVICE, [model.View.NETWORK]: K.ADDRESS_REFERENCE, [model.View.HARDWARE]: K.DEVICE, [model.View.VIRTUALIZATION]: K.VIRTUAL_MACHINE, [model.View.SERVICES]: K.SERVICE })[query.value.view]);
const kindOptions = kinds.map(k => ({ id: String(k), name: label(k) }));
const columnOptions = computed(() => {
  const options = [{ id: 'name', name: 'Name' }, { id: 'dns_name', name: 'DNS name' }, { id: 'description', name: 'Description' }, { id: 'serial', name: 'Serial number' }, ...equipmentFields.map(id=>({id,name:id.replaceAll('_',' ')})), ...softwareFields().filter(f=>!equipmentFields.includes(f.id)), ...definitions.value.filter(d => !d.retired)];
  for (const id of query.value.columns) if (!options.some(o => o.id === id)) options.push({ id, name: `${id} (unavailable)` });
  return options;
});
let listScroll = 0;
let listQuery = '';
let listFocus: HTMLElement | undefined;
let listSelection: { members: SelectedMember[]; revision?: bigint | undefined } = { members: [] };
let returnQuery: LocationQuery | undefined;
const powerReview = ref<{ query: model.EvaluateRequirements; roots: string }>();
const powerCorrection = ref<string>();
function rememberPower(query?: model.EvaluateRequirements) {
  if (query) powerReview.value = { query, roots: working.value.roots.map(key).join('|') };
  else if (key(powerReview.value?.query.anchor) === key(detail.value?.item?.target)) powerReview.value = undefined;
}
const restoredPower = computed(() => key(powerReview.value?.query.anchor) === key(detail.value?.item?.target)
  && powerReview.value?.roots === working.value.roots.map(key).join('|') ? powerReview.value?.query : undefined);
async function inspectPower(target: AssetRef, correct: boolean) {
  if (correct) powerCorrection.value = key(target);
  await openTargetInOwnScope(target);
}
const detailHeading = ref<HTMLElement>();
const moreActions = ref(false);
const moreButton = ref<HTMLButtonElement>();
const secondaryActions = ref<HTMLElement>();
function closeActions(){moreActions.value=false;moreButton.value?.focus();}
async function toggleActions(){
  if(moreActions.value){closeActions();return;}
  moreActions.value=true;
  await nextTick();
  const actions=secondaryActions.value;
  if(!moreActions.value||!actions)return;
  // Enter the revealed actions without changing the desktop visual order.
  for(const button of actions.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')){
    if(button.getClientRects().length){button.focus();break;}
  }
}
type SelectedMember = { target: AssetRef; title: string };
const members = ref<SelectedMember[]>([]);
const selectionRevision = ref<bigint>();
const latestExportRevision = ref(0n);
let refreshSelectionOnLoad: SelectedMember[] | undefined;
const selected = computed({
  get: () => members.value.map(member => key(member.target)),
  set: (keys: string[]) => {
    const remaining = members.value.filter(member => keys.includes(key(member.target)));
    const added = keys.filter(id => !remaining.some(member => key(member.target) === id));
    if (added.length && remaining.length && selectionStale.value) {
      error.value = 'Inventory changed. Clear the selection or refresh its revision before adding resources.';
      return;
    }
    if (keys.length > 100) { error.value = 'Select at most 100 resources.'; return; }
    if (!remaining.length) selectionRevision.value = added.length ? page.value.revision : undefined;
    for (const id of added) {
      const item = page.value.items.find(item => key(item.target) === id);
      if (item?.target) remaining.push({ target: item.target, title: identityName(item) });
    }
    members.value = remaining;
  },
});
const search = ref('');
const selectionStale = computed(() => members.value.length > 0 && (selectionRevision.value !== page.value.revision || page.value.revision < latestExportRevision.value));
function observeExportRevision(revision: bigint) {
  if (revision > latestExportRevision.value) latestExportRevision.value = revision;
}
const exportColumns = computed(() => query.value.columns.length ? [...query.value.columns] : ['name']);
const exportPrefixCidr = computed(() => [model.View.OVERVIEW, model.View.NETWORK].includes(query.value.view) && query.value.includeContext);
const exportOptions = computed(() => [
  ...columnOptions.value,
  ...exportColumns.value.filter(id => !columnOptions.value.some(option => option.id === id))
    .map(id => ({ id, name: id.replaceAll('_', ' ') })),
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
function togglePageSelection(checked: boolean) {
  const visible = page.value.items.flatMap(item => item.target ? [key(item.target)] : []);
  selected.value = checked ? [...new Set([...selected.value, ...visible])] : selected.value.filter(id => !visible.includes(id));
}
const factReview = ref<{items:model.Item[];working:model.WorkingContext;findings?:model.FieldRequirement[]|undefined}>();
function reviewSelectedFacts(){factReview.value={items:selectedItems.value.map(item=>model.Item.create(item)),working:model.WorkingContext.create(enclosing.value)};}
function reviewFindings(findings:model.FieldRequirement[]){
  if(detail.value?.item?.kind===K.DEVICE)factReview.value={items:[model.Item.create(detail.value.item)],working:model.WorkingContext.create(enclosing.value),findings:findings.map(f=>model.FieldRequirement.create(f))};
}
const identityPair = ref<{left:AssetRef;right:AssetRef;working:model.WorkingContext}>();
const placementVm = ref<AssetRef>();
const segmentDraft = ref<{ subjects: model.Item[]; membership?: model.SegmentMembership | undefined }>();
function recordSegment(subjects: model.Item[], membership?: model.SegmentMembership) {
  segmentDraft.value = { subjects: subjects.map(i => model.Item.create(i)), membership };
}
async function placementSaved(vm: AssetRef, host: AssetRef) {
  placementVm.value = undefined;
  await router.push({path:'/',query:{view:String(model.View.VIRTUALIZATION),scope:[host.assetId],scopeInc:[host.incarnation],asset:vm.assetId,incarnation:vm.incarnation}});
}
const identityCandidates=ref<model.Item[]>();const findingCandidates=ref(false);
const resolvedAlias=ref<model.ResolvedIdentity>();
const comparable = computed(() => {
  const items = page.value.items.filter(item => selected.value.includes(key(item.target)));
  return items.length === 2 && allSelectedVisible.value && items.every(item => item.target && [K.DEVICE, K.VIRTUAL_MACHINE, K.SOFTWARE_INSTALLATION, K.INTERFACE, K.PREFIX, K.L2_DOMAIN].includes(item.kind)) && (items.every(item => item.kind === K.PREFIX) || items.every(item => item.kind === K.L2_DOMAIN) || items.every(item => ![K.PREFIX,K.L2_DOMAIN].includes(item.kind)));
});
function compareIdentity() {
  const items = page.value.items.filter(item => selected.value.includes(key(item.target)));
  const scope = branch.value && !route.query.asset ? enclosing.value : working.value;
  if (comparable.value && items[0]?.target && items[1]?.target) identityPair.value = {left:items[0].target,right:items[1].target,working:model.WorkingContext.create(scope)};
}
async function findIdentityCandidates(){
  const current=detail.value;if(!current?.item?.target||findingCandidates.value)return;
  findingCandidates.value=true;error.value='';identityCandidates.value=undefined;
  try{const value=await call({oneofKind:'findIdentityCandidates',findIdentityCandidates:model.FindIdentityCandidates.create({target:current.item.target})},enclosing.value);if(value.oneofKind!=='identityCandidates')throw Error('Candidate search is unavailable.');if(detail.value===current)identityCandidates.value=value.identityCandidates.items;}
  catch(e){if(detail.value===current)error.value=String(e);}finally{findingCandidates.value=false;}
}
function compareCandidate(item:model.Item){const left=detail.value?.item?.target;if(left&&item.target)identityPair.value={left,right:item.target,working:model.WorkingContext.create(enclosing.value)};}
async function resolveIdentityReference(){
  if(typeof route.query.asset!=='string'||typeof route.query.incarnation!=='string')return;
  try{const value=await call({oneofKind:'resolveIdentity',resolveIdentity:model.ResolveIdentity.create({original:{assetId:route.query.asset,incarnation:route.query.incarnation}})},enclosing.value);if(value.oneofKind!=='resolvedIdentity')throw Error('Reference resolution is unavailable.');resolvedAlias.value=value.resolvedIdentity;}
  catch(e){error.value=String(e);}
}
const viewSearch = ref('');
const matchingViews = computed(() => views.value.filter(v => v.name.toLocaleLowerCase().includes(viewSearch.value.toLocaleLowerCase())));
const presentations = [{ id: model.View.OVERVIEW, name: 'Overview' }, { id: model.View.NETWORK, name: 'Network' }, { id: model.View.HARDWARE, name: 'Hardware' }, { id: model.View.VIRTUALIZATION, name: 'Virtualization' }, { id: model.View.SERVICES, name: 'Software & services' }];
function parameters(name: string): string[] {
  const value = route.query[name];
  if (value === undefined) return [];
  return (Array.isArray(value) ? value : [value]).map(String);
}
function roots(): AssetRef[] {
  const ids = parameters('scope'); const incarnations = parameters('scopeInc');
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
const topologyMode = computed(() => routeView.value === model.View.NETWORK && route.query.networkTable !== '1');
const topology = computed(() => topologyMode.value && !route.query.asset);
const neighborhoodRoot = computed((): AssetRef | undefined => {
  if (routeView.value !== model.View.NETWORK) return undefined;
  const { networkRoot, networkRootInc } = route.query;
  return typeof networkRoot === 'string' && typeof networkRootInc === 'string'
    ? { assetId: networkRoot, incarnation: networkRootInc } : undefined;
});
const navigatorOpen = ref(false);
const navigatorRefresh = ref(0);
const branch = computed((): AssetRef | undefined => {
  const { branch, branchInc } = route.query;
  return routeView.value === model.View.NETWORK && typeof branch === 'string' && typeof branchInc === 'string'
    ? { assetId: branch, incarnation: branchInc } : undefined;
});
const neighborhoodScope = computed(() => model.WorkingContext.create(present({ roots: roots(), focus: branch.value })));
const neighborhoodQuestionContext = computed(() => JSON.stringify([key(neighborhoodRoot.value), roots().map(key), key(branch.value), sites.value.map(key), route.query.unknownSite === '1']));
const neighborhoodQuestion = shallowRef<{context:string; query:model.EvaluateRequirements; label:string}>();
watch(neighborhoodQuestionContext,()=>{neighborhoodQuestion.value=undefined;});
const initialNeighborhoodQuestion = computed(() => {
  const saved = neighborhoodQuestion.value;
  return neighborhoodRoot.value && saved?.context === neighborhoodQuestionContext.value
    && key(saved.query.anchor) === key(detail.value?.item?.target) ? saved : undefined;
});
function rememberNeighborhoodQuestion(value: {query:model.EvaluateRequirements;label:string}|undefined) {
  if (!neighborhoodRoot.value) return;
  if (value) neighborhoodQuestion.value = {...value, context:neighborhoodQuestionContext.value};
  else if (initialNeighborhoodQuestion.value) neighborhoodQuestion.value = undefined;
}
async function exploreNeighborhood(target?: AssetRef) {
  if (!target) return;
  await change({ view: String(model.View.NETWORK), networkTable: undefined, asset: undefined, incarnation: undefined,
    trail: undefined, networkRoot: target.assetId, networkRootInc: target.incarnation });
}
async function closeNeighborhood() {
  await change({ networkRoot: undefined, networkRootInc: undefined });
}
async function openNetworkBoundary(target: AssetRef) {
  const selection: LocationQuery = { ...route.query, scope: [target.assetId], scopeInc: [target.incarnation] };
  for (const field of ['site','siteInc','unknownSite','project','branch','branchInc','search','kind','filter','cursor','networkRoot','networkRootInc']) delete selection[field];
  await open(target, selection, route.query);
}
const treeQuery = computed(() => model.Query.create(present({
  view: model.View.OVERVIEW, roots: roots(), levelOnly: true, columns: ['name'], sort: 'name', limit: 25,
  omitHostLocal: true,
  network: sites.value.length || unknownSite.value
    ? model.NetworkSelection.create({ sites: sites.value, unplaced: unknownSite.value }) : undefined,
})));
const treeScope = computed(() => JSON.stringify(model.Query.toJson(treeQuery.value)));
const selectedBranch = ref<model.Item>();
const branchItem = computed(() => key(selectedBranch.value?.target) === key(branch.value) ? selectedBranch.value : undefined);
function chooseBranch(item?: model.Item) {
  selectedBranch.value = item;
  returnQuery = undefined;
  return change({ branch: item?.target?.assetId, branchInc: item?.target?.incarnation,
    asset: undefined, incarnation: undefined, trail: undefined, origin: undefined });
}
const unknownSite = computed(() => route.query.unknownSite === '1');
const MAX_LAYOUT_PINS = 64;
const savedPins = shallowRef<model.NetworkPin[]>([]);
const movedPins = ref(new Map<string, model.NetworkPin>());
const resetLayout = ref(false);
const layoutReady = ref(false);
const savedLayoutBlocked = computed(() => query.value.view === model.View.NETWORK
  && typeof route.query.saved === 'string' && !layoutReady.value);
const pins = computed(() => {
  if (resetLayout.value) return [...movedPins.value.values()];
  if (!movedPins.value.size) return savedPins.value;
  const result = new Map(savedPins.value.map(pin => [key(pin.target), pin]));
  for (const [id, pin] of movedPins.value) result.set(id, pin);
  return [...result.values()];
});
const savedQuery = computed(() => model.Query.create({
  ...query.value,
  network: model.NetworkSelection.create(present({
    sites: sites.value, unplaced: unknownSite.value,
    layout: query.value.view === model.View.NETWORK && (pins.value.length || route.query.networkTable === '1')
      ? model.NetworkLayout.create({ table: route.query.networkTable === '1', pins: pins.value })
      : undefined,
  })),
}));
function pin(value: model.NetworkPin) {
  const id = key(value.target);
  if (pins.value.length < MAX_LAYOUT_PINS || pins.value.some(previous => key(previous.target) === id)) {
    movedPins.value.set(id, value);
  } else notice.value = 'This view already has 64 manual positions. Reset positions to arrange a new set.';
}
function clearPins() {
  movedPins.value.clear();
  resetLayout.value = true;
}
function replaceSavedPins(next: model.NetworkPin[]) {
  savedPins.value = next;
  if (resetLayout.value || movedPins.value.size === 0) return;
  // Stored pins own their slots. A local move of a stored card uses the same slot.
  const slots = new Set(next.map(pin => key(pin.target)));
  for (const id of movedPins.value.keys()) {
    if (slots.has(id)) continue;
    if (slots.size === MAX_LAYOUT_PINS) {
      movedPins.value.delete(id);
      notice.value = 'Some new moves did not fit. All saved positions were kept.';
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
    const reply = await call({ oneofKind: 'query', query: model.Query.create(present({
      view: model.View.HARDWARE, kinds: [K.SITE], columns: ['name'], sort: 'name', limit: 25, cursor,
    })) }, undefined, request.signal);
    if (siteRequest !== request || reply.oneofKind !== 'page') return;
    siteOptions.value = reply.page.items;
    siteNext.value = reply.page.next;
    siteCursor.value = cursor;
  } catch (e) {
    if (siteRequest === request && !request.signal.aborted) siteError.value = String(e);
  }
}
function chooseSite(value: string) {
  if (value === 'unknown') return change({ site: undefined, siteInc: undefined, unknownSite: '1' });
  const target = siteOptions.value.find(site => key(site.target) === value)?.target;
  const next = target ? [...sites.value.filter(site => key(site) !== key(target)), target] : [];
  if (next.length > 16) return;
  return change({ site: next.map(site => site.assetId), siteInc: next.map(site => site.incarnation), unknownSite: undefined });
}
function removeSite(target: AssetRef) {
  const next = sites.value.filter(site => key(site) !== key(target));
  return change({ site: next.map(site => site.assetId), siteInc: next.map(site => site.incarnation) });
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
    if (id && !roots.length) throw Error('This project selection is no longer available.');
    await change({ scope: roots.map(root => root.assetId), scopeInc: roots.map(root => root.incarnation), project: id || undefined });
  } catch (failure) {
    if (current()) error.value = String(failure);
  }
}
const query = computed(() => model.Query.create(present({
  view: routeView.value, search: String((route.query.asset ? route.query.localSearch : route.query.search) ?? ''),
  kinds: parameters(route.query.asset ? 'localKind' : 'kind').map(Number),
  columns: route.query.columns === '' ? [] : String(route.query.columns ?? 'name,description').split(','),
  sort: String(route.query.sort ?? 'name'), descending: route.query.desc === '1', unplaced: !route.query.asset && route.query.unplaced === '1', limit: 25,
  cursor: typeof (route.query.asset ? route.query.localCursor : route.query.cursor) === 'string' ? String(route.query.asset ? route.query.localCursor : route.query.cursor) : undefined,
  roots: roots(),
  network: sites.value.length || unknownSite.value || topology.value ? model.NetworkSelection.create({
    sites: sites.value, unplaced: unknownSite.value, includeTopology: topology.value,
  }) : undefined,
  predicates: parsePredicates(route.query.asset ? 'localFilter' : 'filter'),
  focus: route.query.asset && route.query.incarnation ? { assetId: String(route.query.asset), incarnation: String(route.query.incarnation) } : branch.value,
  includeContext: true, omitHostLocal: true,
  levelOnly: (routeView.value === model.View.NETWORK && !!route.query.asset)
    || (!String((route.query.asset ? route.query.localSearch : route.query.search) ?? '').trim()
    && !route.query[route.query.asset ? 'localFilter' : 'filter'] && !route.query.responsibility && route.query.unplaced !== '1'
    && (!!route.query.asset || (routeView.value !== model.View.NETWORK && !sites.value.length && !unknownSite.value))),
  responsibility: parseResponsibility(),
})));
type ScopeRestriction = 'site' | 'project' | 'branch';
const scopeRestrictions = computed(() => {
  const result: { id: ScopeRestriction; name: string }[] = [];
  if (sites.value.length || unknownSite.value) result.push({ id: 'site', name: unknownSite.value ? 'No known site' : sites.value.map(site => identityName(siteOptions.value.find(item => key(item.target) === key(site))) || 'Selected site').join(', ') });
  if (query.value.roots.length) result.push({ id: 'project', name: views.value.find(view => view.id === route.query.project)?.name || 'Selected resources' });
  if (branch.value) result.push({ id: 'branch', name: resourceName(branchItem.value) || 'Selected branch' });
  return result;
});
const scopeProbe = ref(new Map<ScopeRestriction, string>());
const scopeBusy = ref(false);
const scopeUndo = shallowRef<{ previous: LocationQuery; applied: string }>();
function relaxedQuery(id: ScopeRestriction) {
  const next = model.Query.create(query.value);
  delete next.cursor;
  if (id === 'site' && next.network) next.network = model.NetworkSelection.create({ ...next.network, sites: [], unplaced: false });
  if (id === 'project') next.roots = [];
  if (id === 'branch') delete next.focus;
  return next;
}
function remainingScope(id: ScopeRestriction) {
  return scopeRestrictions.value.filter(value => value.id !== id).map(value => value.name).join(' · ') || 'All permitted resources and locations';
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
  const operation = new AbortController(); scopeRequest = operation; scopeBusy.value = true;
  const results = new Map<ScopeRestriction,string>();
  const options = scopeRestrictions.value.map(value => ({id:value.id,query:relaxedQuery(value.id)}));
  for (const option of options) {
    try {
      const answer = await call({ oneofKind:'queryPresence', queryPresence:option.query }, undefined, operation.signal);
      if (scopeRequest !== operation) return;
      if (answer.oneofKind !== 'queryPresence' || answer.queryPresence.revision !== page.value.revision) results.set(option.id,'Inventory changed; refresh selection.');
      else results.set(option.id,answer.queryPresence.present ? 'Matching resources available' : 'Still empty');
    } catch (failure) { if (scopeRequest !== operation) return; results.set(option.id,requestMessage(failure)); }
  }
  if (scopeRequest === operation) { scopeProbe.value = results; scopeBusy.value = false; scopeRequest = undefined; }
}
async function relaxScope(id: ScopeRestriction) {
  const previous = {...route.query};
  const next = {...previous};
  const fields = id === 'site' ? ['site','siteInc','unknownSite'] : id === 'project' ? ['project','scope','scopeInc'] : ['branch','branchInc'];
  for (const field of [...fields,'cursor']) delete next[field];
  const operation = new AbortController(); scopeRequest?.abort(); scopeRequest=operation; scopeBusy.value=true;
  try {
    const checked = await call({ oneofKind:'queryPresence', queryPresence:relaxedQuery(id) }, undefined, operation.signal);
    if (scopeRequest !== operation) return;
    if (checked.oneofKind !== 'queryPresence' || checked.queryPresence.revision !== page.value.revision) throw Error('Inventory changed; refresh the current selection.');
    await router.push({path:'/',query:next});
    scopeUndo.value={previous,applied:route.fullPath};
  } catch (failure) { if (scopeRequest === operation) error.value=requestMessage(failure); }
  finally { if (scopeRequest === operation) {scopeBusy.value=false;scopeRequest=undefined;} }
}
async function undoScopeRelaxation() {
  const prior=scopeUndo.value;scopeUndo.value=undefined;
  if (prior) await router.push({path:'/',query:prior.previous});
}
const working = computed(() => model.WorkingContext.create(present({ roots: query.value.roots, focus: query.value.focus, expected: page.value.revision })));
const visibleRecreationWorkloads=computed(()=>page.value.items.flatMap(item=>item.kind===K.WORKLOAD&&item.target?[item.target]:[]));
function setRecreationIndicators(targets:AssetRef[], incomplete:boolean) {
  recreationIndicators.value=new Set(targets.map(key));
  recreationIndicatorsIncomplete.value=incomplete;
}
const enclosing = computed(() => model.WorkingContext.create({
  roots: branch.value && !route.query.asset ? [branch.value] : query.value.roots,
  expected: page.value.revision,
}));
function parsePredicates(parameter: string): model.Predicate[] {
  if (!route.query[parameter]) return [];
  try { const json = JSON.parse(String(route.query[parameter])); return model.Query.fromJson({ predicates: json }).predicates; } catch { return [{ field: 'unavailable', value: text('unavailable', '') }]; }
}
function parseResponsibility(): model.ResponsibilityFilter|undefined {
  if(!route.query.responsibility)return undefined;
  try{return model.ResponsibilityFilter.fromJson(JSON.parse(String(route.query.responsibility)));}
  catch{return model.ResponsibilityFilter.create();}
}
const activeView = computed(() => views.value.find(v => v.id === route.query.saved));
const currentTitle = computed(() => presentations.find(v => v.id === query.value.view)?.name ?? 'Inventory');
const viewDescription = computed(() => ({
  [model.View.OVERVIEW]: 'Explore your infrastructure, one context at a time.',
  [model.View.HARDWARE]: 'Equipment, enclosures and physical connections.',
  [model.View.NETWORK]: 'Addresses, interfaces and the networks they belong to.',
  [model.View.VIRTUALIZATION]: 'Virtual machines and their execution environments.',
  [model.View.SERVICES]: 'Services, installations and the resources they use.',
})[query.value.view]);
const initialEmpty = computed(()=>query.value.view===model.View.OVERVIEW && !query.value.focus && !query.value.roots.length && !query.value.search && !query.value.kinds.length && !query.value.predicates.length && !query.value.responsibility && !query.value.unplaced);
const columnLabels = computed(() => query.value.columns.map(id => ({ id, name: definitions.value.find(d => d.id === id)?.name ?? id.replaceAll('_', ' ') })));
const selectedItems = computed(() => page.value.items.filter(i => selected.value.includes(key(i.target))));
const allSelectedVisible = computed(() => !selectionStale.value && selectedItems.value.length === members.value.length);
const selectedDevices = computed(() => allSelectedVisible.value && selectedItems.value.length > 0 && selectedItems.value.every(item => item.kind === K.DEVICE));
const segmentable = computed(() => allSelectedVisible.value && selectedItems.value.length > 0 && selectedItems.value.every(item => item.kind === K.VIRTUAL_MACHINE && rowContexts.value.get(key(item.target))?.recordSegment === true));
const rowContexts = computed(() => new Map(page.value.contexts.map(c => [key(c.target), c])));
const responsibilityGrouping = computed(() => query.value.kinds.length === 1 && query.value.kinds[0] === K.WORKLOAD);
const grouping = computed(() => responsibilityGrouping.value || !query.value.focus);
function workloadOwner(item: model.Item) { return rowContexts.value.get(key(item.target))?.responsibility; }
function ownerCaption(item: model.Item): string {
  const context = rowContexts.value.get(key(item.target));
  if (!context) return 'Owner not loaded';
  const owner = context.responsibility;
  if (!owner) return 'Ownership restricted';
  if (owner.party) return `${enumLabel(model.PartyKind, owner.party.kind)}: ${owner.party.name}`;
  if (owner.status === model.ResponsibilityStatus.UNKNOWN) return 'Owner not established';
  return `Owner: ${enumLabel(model.ResponsibilityStatus, owner.status).replaceAll('_', ' ')}`;
}
async function filterOwner(item: model.Item) {
  const party = workloadOwner(item)?.party;
  if (!party) return;
  await filters(query.value.predicates, model.ResponsibilityFilter.create({ facet: model.ResponsibilityFacet.CLAIMED_OWNER, issuer: party.issuer, subject: party.subject }));
}
function contextPath(item: model.Item) {
  const context=rowContexts.value.get(key(item.target));
  if (context?.alternativeOwners.length) return `Shared: ${context.alternativeOwners.map(o=>o.name || label(o.kind)).join(' · ')}`;
  return context?.owners.map(o => o.name || label(o.kind)).join(' / ') || '';
}
const rowGroups = computed(() => {
  const groups = new Map<string, { title: string; owner: AssetRef | undefined; items: model.Item[] }>();
  for (const item of page.value.items) {
    const context = rowContexts.value.get(key(item.target));
    const byResponsibility = responsibilityGrouping.value && item.kind === K.WORKLOAD;
    const title = byResponsibility ? ownerCaption(item) : grouping.value ? contextPath(item) : '';
    const owner = byResponsibility ? undefined : context?.owners.at(-1)?.target;
    const party = context?.responsibility?.party;
    const groupKey = byResponsibility ? party ? `party:${JSON.stringify([party.issuer, party.subject])}` : ownerCaption(item)
      : grouping.value ? [...context?.owners ?? [],...context?.alternativeOwners ?? []].map(o => key(o.target)).join('/') || 'roots' : 'local';
    let group = groups.get(groupKey);
    if (!group) { group = { title, owner, items: [] }; groups.set(groupKey, group); }
    group.items.push(item);
  }
  return [...groups.values()];
});
function rowAddresses(item: model.Item) {
  if (![K.SERVICE, K.INTERFACE].includes(item.kind)) return '';
  const context = rowContexts.value.get(key(item.target));
  if (!context) return '';
  if (item.kind===K.SERVICE && context.endpoints.length) return `Endpoints: ${context.endpoints.map(e=>`${e.bind.includes(':')?'['+e.bind+']':e.bind}:${e.port}/${e.protocol}${e.bind==='*'?' ('+e.family+')':''}`).join(', ')}`;
  if (context.addresses.length) return `Address: ${context.addresses.join(', ')}`;
  return [K.SERVICE, K.INTERFACE].includes(item.kind) ? 'Address not known' : '';
}
const detailName = computed(() => resourceName(detail.value?.item));
function resourceName(item: model.Item | undefined) { return resourceTitle(item, rowContexts.value.get(key(item?.target))?.prefixCidr); }
function identityName(item: model.Item | undefined) { return identityTitle(item, rowContexts.value.get(key(item?.target))?.prefixCidr); }
let generation = 0;
let loadedQuery = '';
let detailRefresh: Promise<void> = Promise.resolve();
let inventoryRequest: AbortController | undefined;
const topologyFailed = ref(false);
// An exact neighborhood has its own authorized read, independent of list pagination.
const topologyVisible = computed(() => !route.query.asset &&
  (!!neighborhoodRoot.value || (topologyMode.value && !loading.value && !topologyFailed.value)));
/** In the background the shown data and actions stay until the new ones arrive. */
async function load({ background = false } = {}) {
  // Kept until a load finishes: a live refresh may supersede the one that was asked for.
  const refreshingMembers = refreshSelectionOnLoad;
  inventoryRequest?.abort();
  inventoryRequest = new AbortController();
  const signal = inventoryRequest.signal;
  const turn = ++generation;
  if (!background) {
    identityCandidates.value=undefined;resolvedAlias.value=undefined;
    loading.value = true; error.value = ''; failedRead.value = '';
    topologyFailed.value = false;
    preparedActions.value = model.Actions.create();
    detailEdited.value = false;
  }
  const signature = JSON.stringify(model.Query.toJson(model.Query.create(present({ ...query.value, cursor: undefined }))));
  if (signature !== loadedQuery) { selected.value = []; invalidateExport(); search.value = query.value.search; loadedQuery = signature; }
  const target = route.query.asset && route.query.incarnation ? { assetId: String(route.query.asset), incarnation: String(route.query.incarnation) } : undefined;
  if (!background) detailLoading.value = !!target;
  const detailLoad = target ? read(target).then(next => {
    if (turn === generation) { detail.value = next; detailLoading.value = false; detailStale.value = false; networkCursor.value = undefined; }
  }).catch(e => {
    if (turn !== generation) return;
    detailLoading.value = false;
    const code = (e as { code?: string }).code;
    const unavailable = code === 'PERMISSION_DENIED' || code === 'NOT_FOUND' || code === 'ABORTED';
    detailStale.value = !unavailable && key(detail.value?.item?.target) === key(target);
    if (!detailStale.value) detail.value = undefined;
    error.value = String(e);
  }) : Promise.resolve();
  detailRefresh = detailLoad;
  try {
    const requested = model.Query.create({ ...query.value, columns: topology.value ? ['name'] : query.value.columns });
    const result = await call({ oneofKind: 'query', query: requested }, undefined, signal);
    if (turn !== generation) return;
    if (result.oneofKind !== 'page') throw Error('Unexpected inventory response');
    page.value = result.page;
    if (failedRead.value) {
      if (error.value === failedRead.value) error.value = '';
      failedRead.value = '';
      topologyFailed.value = false;
    }
    if (refreshingMembers === members.value && page.value.revision >= latestExportRevision.value) {
      selectionRevision.value = page.value.revision;
    }
    if (topology.value) topologyPage.value = result.page;
    if (!target) { detail.value = undefined; networkCursor.value = undefined; }
    const prepared = await call({ oneofKind: 'prepare', prepare: model.Prepare.create({ view: query.value.view }) }, working.value).catch(e=>{ if(turn===generation) error.value=String(e); return undefined; });
    if (turn !== generation) return;
    if (prepared?.oneofKind === 'actions') preparedActions.value = prepared.actions;
  } catch (e) { if (turn === generation && (!background || isAccessFailure(e))) { if (isAccessFailure(e)) invalidateExport(); page.value = model.Page.create(); if (topology.value) { topologyPage.value = page.value; topologyFailed.value = true; } if (!target) detail.value = undefined; error.value = String(e); failedRead.value = error.value; } } finally {
    await detailLoad;
    if (turn === generation) {
      loading.value = false;
      // A request made during this load belongs to the next one.
      if (refreshSelectionOnLoad === refreshingMembers) refreshSelectionOnLoad = undefined;
      if (!background && !target && topology.value && signature === listQuery && listFocus) {
        await nextTick();
        if (turn === generation && listFocus?.isConnected) listFocus.focus({ preventScroll: true });
      }
    }
  }
}
async function metadata() {
  const [i, d, v] = await Promise.all([call({ oneofKind: 'identity', identity: {} }), call({ oneofKind: 'definitions', definitions: {} }), call({ oneofKind: 'views', views: {} })]);
  if (i.oneofKind === 'identity') identity.value = i.identity; if (d.oneofKind === 'definitions') definitions.value = d.definitions.items; if (v.oneofKind === 'views') views.value = v.views.items;
}
async function read(target: AssetRef, relationsCursor?: string, networkCursor?: string) {
  const working = model.WorkingContext.create(present({ roots: query.value.roots, focus: query.value.view === model.View.NETWORK ? undefined : target }));
  const result = await call({ oneofKind: 'read', read: model.Read.create(present({ target, relationsCursor, networkCursor })) }, working);
  if (result.oneofKind !== 'detail') throw Error('Unexpected resource response');
  return result.detail;
}
async function networkEvidence(cursor?: string) {
  const current = detail.value; const target = current?.item?.target;
  if (!target || networkLoading.value) return;
  networkLoading.value = true;
  try {
    const next = await read(target, undefined, cursor);
    if (detail.value === current) {
      detail.value = cursor ? present({ ...current, hostNetwork: next.hostNetwork, networkNext: next.networkNext }) : next;
      networkCursor.value = cursor;
    }
  } catch(e) { error.value = String(e); }
  finally { networkLoading.value = false; }
}
async function nextRelations() {
  const current=detail.value; const target=current?.item?.target;
  if (!target || !current.relationsNext) return;
  try {
    const next=await read(target,current.relationsNext);
    if (detail.value===current) detail.value=present({...current,relations:next.relations,related:next.related,relationsNext:next.relationsNext});
  } catch(e) {error.value=String(e);}
}
async function change(values: Record<string, string | string[] | undefined>) {
  if ('scope' in values && !('project' in values)) values.project = undefined;
  if ('scope' in values || 'site' in values || 'unknownSite' in values) {
    values.branch = undefined;
    values.branchInc = undefined;
  }
  const focused = 'asset' in values ? values.asset : route.query.asset;
  if (focused) {
    for (const [field, local] of [['search','localSearch'],['kind','localKind'],['filter','localFilter'],['cursor','localCursor']] as const) {
      if (field in values) { values[local] = values[field]; delete values[field]; }
    }
    await router.push({ path: '/', query: { ...route.query, localCursor: undefined, ...values } });
  } else await router.push({ path: '/', query: { ...route.query, cursor: undefined, ...values } });
}
async function selectedScope() {
  const targets = members.value.map(member => member.target);
  await change({ scope: targets.map(t => t.assetId), scopeInc: targets.map(t => t.incarnation), asset: undefined, incarnation: undefined, trail: undefined });
}
async function filters(predicates: model.Predicate[],responsibility?:model.ResponsibilityFilter) {
  const json = model.Query.toJson(model.Query.create({ predicates }));
  if (!json || typeof json !== 'object' || Array.isArray(json)) throw Error('Invalid query definition');
  editor.value = ''; await change({ filter: predicates.length ? JSON.stringify(json.predicates) : undefined, responsibility:responsibility ? JSON.stringify(model.ResponsibilityFilter.toJson(responsibility)) : undefined });
}
function openFromTopology(target: AssetRef) {
  // The neighborhood restores focus to its selected card after revalidation.
  return open(target, route.query, route.query, neighborhoodRoot.value ? null : document.activeElement);
}
async function open(target: AssetRef | undefined, selection: LocationQuery = route.query, parent: LocationQuery = selection, opener: Element | null = document.activeElement) {
  if (!target) return;
  // The inspected selection can outlive its route while the list reloads.
  const fromDetail = typeof parent.asset === 'string' && typeof parent.incarnation === 'string';
  if (fromDetail && parent.asset === target.assetId && parent.incarnation === target.incarnation && key(detail.value?.item?.target) === key(target)) { detailHeading.value?.focus({ preventScroll: true }); return; }
  loading.value = true;
  if (!fromDetail) { returnQuery = { ...parent }; listScroll = window.scrollY; listQuery = loadedQuery; listSelection = { members: [...members.value], revision: selectionRevision.value }; listFocus = opener instanceof HTMLElement ? opener : undefined; }
  const trail = selection.trail === undefined ? [] : Array.isArray(selection.trail) ? selection.trail.map(String) : [String(selection.trail)];
  if (fromDetail && (parent.asset !== target.assetId || parent.incarnation !== target.incarnation)) trail.push(JSON.stringify({ ...parent, trail: undefined }));
  await router.push({ path: '/', query: { ...selection, origin: selection.asset ? selection.origin : JSON.stringify({...parent,origin:undefined}), localSearch: undefined, localKind: undefined, localFilter: undefined, localCursor: undefined, trail: trail.length ? trail : undefined, asset: target.assetId, incarnation: target.incarnation } });
}
async function openTargetInOwnScope(target: AssetRef) {
  const selection: LocationQuery = { ...route.query, scope: [target.assetId], scopeInc: [target.incarnation] };
  delete selection.search; delete selection.kind; delete selection.filter; delete selection.cursor;
  await open(target, selection, route.query);
}
async function openResolvedIdentity() {
  const original = resolvedAlias.value?.original;
  const canonical = resolvedAlias.value?.canonical?.target;
  if (!original || !canonical) return;
  const scope = roots().map(root => key(root) === key(original) ? canonical : root);
  await open(canonical, { ...route.query, scope: scope.map(root => root.assetId), scopeInc: scope.map(root => root.incarnation) });
}
async function closeDetail() {
  const trail = parameters('trail'); const parent = trail.pop();
  if (parent) {
    try {
      const restored = selectionState(parent);
      if (typeof restored.asset !== 'string' || typeof restored.incarnation !== 'string') throw Error('The parent context is invalid');
      await router.push({ path: '/', query: { ...restored, trail: trail.length ? trail : undefined } });
    } catch (e) { error.value = String(e); }
  } else if (returnQuery) {const query=returnQuery; returnQuery=undefined; await router.push({path:'/',query});}
  else if (typeof route.query.origin==='string') {
    try {
      await router.push({path:'/',query:selectionState(route.query.origin)});
    } catch(e){error.value=String(e);}
  }
  else await router.push({ path: '/', query: { ...route.query, asset: undefined, incarnation: undefined, trail: undefined, localSearch: undefined, localKind: undefined, localFilter: undefined, localCursor: undefined } });
}
watch(detail, async (value, previous) => {
  await nextTick();
  if (value && key(value.item?.target) !== key(previous?.item?.target)) {
    detailHeading.value?.focus({ preventScroll: true });
    if (window.matchMedia('(max-width: 700px)').matches) window.scrollTo(0, 0);
    else if (window.matchMedia('(max-width: 1349px)').matches) detailHeading.value?.scrollIntoView({ block: 'start' });
  }
  if (!value && previous && !error.value) {
    if (loadedQuery === listQuery) { members.value = listSelection.members; selectionRevision.value = listSelection.revision; await nextTick(); if (listFocus?.isConnected) listFocus.focus({ preventScroll: true }); window.scrollTo(0, listScroll); }
    else window.scrollTo(0, 0);
  }
});
function selectionState(encoded: string): LocationQuery {
  const value: unknown = JSON.parse(encoded);
  if (!value || typeof value !== 'object' || Array.isArray(value) || !Object.values(value).every(v => typeof v === 'string' || v === null || (Array.isArray(v) && v.every(x => typeof x === 'string' || x === null)))) throw Error('The saved selection is invalid');
  return value as LocationQuery;
}
function withoutContinuation(selection: LocationQuery, origin = true): LocationQuery {
  const next = { ...selection };
  delete next.cursor; delete next.localCursor;
  if (origin && next.origin !== undefined) {
    try {
      if (typeof next.origin !== 'string') throw Error('The saved selection is invalid');
      next.origin = JSON.stringify(withoutContinuation(selectionState(next.origin), false));
    } catch { delete next.origin; }
  }
  return next;
}
function currentSelectionWithoutContinuation(): LocationQuery {
  const next=withoutContinuation(route.query);
  const trail=parameters('trail');
  if(trail.length){
    const retained=trail.flatMap(value=>{
      try{return [JSON.stringify(withoutContinuation(selectionState(value)))];}
      catch{return [];}
    });
    if(retained.length)next.trail=retained;
    else delete next.trail;
  }
  if(returnQuery)returnQuery=withoutContinuation(returnQuery);
  return next;
}
async function saved(target?: AssetRef) {
  const source = route.fullPath;
  const turn = generation;
  loading.value = true;
  editor.value = ''; notice.value = 'Changes saved to local storage.';
  refreshNetworkNavigation();
  try {
    const next = currentSelectionWithoutContinuation();
    await metadata();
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
  } catch (e) { if (source === route.fullPath && turn === generation) { error.value = String(e); loading.value = false; } }
}
async function reloadSelection() {
  refreshNetworkNavigation();
  if (savedLayoutBlocked.value) layoutHistory.value++;
  const source=route.fullPath;
  const turn=generation;
  try{
    const next=currentSelectionWithoutContinuation();
    if(router.resolve({path:'/',query:next}).fullPath!==route.fullPath)await router.replace({path:'/',query:next});
    else await load();
  }catch(e){if(source===route.fullPath&&turn===generation){error.value=String(e);loading.value=false;}}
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
  return load();
}
function refreshNetworkNavigation() {
  if (query.value.view !== model.View.NETWORK) return;
  navigatorRefresh.value++;
  siteCursor.value = undefined;
  siteNext.value = undefined;
  void loadSites();
}
const inventory = useLiveInventoryStore();
const detailEdited = ref(false);
const opened = ref(false);
const inventoryChanged = computed(() => opened.value && inventory.revision > page.value.revision);
// A page cursor belongs to one revision, and typed input belongs to the person.
const refreshHeld = computed(() => detailEdited.value || !!route.query.cursor || !!route.query.localCursor);
/** The message of a failed read that left nothing shown, until a read succeeds. */
const failedRead = ref('');
let requestedRevision = 0n;
let reconnected = false;
watch([() => inventory.revision, () => inventory.connectionLost, () => inventory.openForms, loading, refreshHeld, opened], () => {
  // After a reconnect the same revision is read again if the earlier read failed.
  if (inventory.connectionLost) { requestedRevision = 0n; reconnected = true; return; }
  if (!inventoryChanged.value || loading.value || inventory.openForms || refreshHeld.value || inventory.revision === requestedRevision) return;
  // On a working connection a failed read is repeated only by the person.
  if (failedRead.value && !reconnected) return;
  reconnected = false;
  requestedRevision = inventory.revision;
  refreshNetworkNavigation();
  void load({ background: true });
});
function create() { if (loading.value) return; editing.value = undefined; editor.value = 'asset'; }
function edit() { editing.value = detail.value?.item; editor.value = 'asset'; }
async function useView(v: model.SavedView) {
  const source = route.fullPath;
  const intent = ++viewIntent;
  const current = () => intent === viewIntent && source === route.fullPath;
  try {
    v = await currentView(v.id, current);
    if (!current()) return;
  } catch (failure) {
    if (current()) error.value = String(failure);
    return;
  }
  if (!v.query) return;
  const q = v.query;
  const json = model.Query.toJson(q);
  const filter = q.predicates.length && json && typeof json === 'object' && !Array.isArray(json) ? JSON.stringify(json.predicates) : undefined;
  acceptLayout(q.network?.layout?.pins ?? []);
  const branchFocus = q.view === model.View.NETWORK && !q.levelOnly ? q.focus : undefined;
  const localFocus = branchFocus ? undefined : q.focus;
  await router.push({ path: '/', query: { view: String(q.view), search: localFocus ? undefined : q.search || undefined, localSearch: localFocus ? q.search || undefined : undefined, columns: q.columns.join(','), sort: q.sort, desc: q.descending ? '1' : undefined, unplaced: q.unplaced ? '1' : undefined, kind: localFocus ? undefined : q.kinds.map(String), localKind: localFocus ? q.kinds.map(String) : undefined, scope: q.roots.map(t => t.assetId), scopeInc: q.roots.map(t => t.incarnation), filter: localFocus ? undefined : filter, localFilter: localFocus ? filter : undefined, responsibility:q.responsibility?JSON.stringify(model.ResponsibilityFilter.toJson(q.responsibility)):undefined, asset: localFocus?.assetId, incarnation: localFocus?.incarnation, branch: branchFocus?.assetId, branchInc: branchFocus?.incarnation, site: q.network?.sites.map(s => s.assetId), siteInc: q.network?.sites.map(s => s.incarnation), unknownSite: q.network?.unplaced ? '1' : undefined, networkTable: q.network?.layout?.table ? '1' : undefined, saved: v.id } });
}
async function currentView(id: string, current: () => boolean) {
  const result = await call({ oneofKind: 'views', views: {} });
  if (result.oneofKind !== 'views') throw Error('Saved views are unavailable.');
  if (current()) views.value = result.views.items;
  const view = result.views.items.find(view => view.id === id);
  if (!view) throw Error('This saved view is no longer available.');
  return view;
}
async function exportCsv(exact: boolean) {
  if (exportBusy.value) return;
  if (exact && (selectionRevision.value === undefined || !members.value.length || selectionStale.value)) return;
  const request = new AbortController();
  exportRequest = request;
  exportBusy.value = true;
  try {
    const selection: model.Export['selection'] = exact
      ? { oneofKind: 'selected', selected: model.ExportSelection.create(present({ targets: members.value.map(member => member.target), columns: exportColumns.value, expected: selectionRevision.value, includePrefixCidr: exportPrefixCidr.value })) }
      : { oneofKind: 'query', query: model.Query.create(query.value) };
    const result = await call({ oneofKind: 'export', export: { selection, spreadsheet: true } }, undefined, request.signal);
    if (request.signal.aborted || exportRequest !== request) return;
    if (result.oneofKind !== 'download') throw Error('Export unavailable.');
    observeExportRevision(result.download.revision);
    downloadCsv(result.download.csv);
    if (result.download.incomplete) notice.value = 'CSV downloaded. Some requested values are absent or unavailable.';
  } catch (e) { if (!request.signal.aborted) error.value = String(e); }
  finally { if (exportRequest === request) { exportRequest = undefined; exportBusy.value = false; } }
}
function relations() { editor.value = 'relation'; }
function relatedName(target: AssetRef | undefined) {
  const related = detail.value?.related.find(i => key(i.target) === key(target));
  return display(related?.fields.find(f => f.name === 'name')) || target?.assetId.slice(-8);
}
function removeParticipant(participant: model.Participant) {
  participantRemoval.value = participant; editor.value = 'member';
}
async function removeRelation(relation: Relation) {
  // Navigation can change the focus while this relationship is still visible.
  const roots = [relation.from, relation.to].filter((target): target is AssetRef => !!target);
  try { await call({ oneofKind: 'relation', relation: { relation, remove: true } }, model.WorkingContext.create({ roots, expected: page.value.revision })); await saved(); } catch (e) { error.value = String(e); }
}
function allocate() { editing.value = undefined; editor.value = 'network'; }
function viewSaved(viewId: string | undefined, submitted: model.Query) {
  if (viewId && route.query.saved === viewId && savedQuery.value === submitted) {
    acceptLayout(submitted.network?.layout?.pins ?? []);
  }
  void saved();
}
const layoutHistory = ref(0);
let historyTarget: string | undefined;
onUnmounted(router.options.history.listen(to => { historyTarget = router.resolve(to).fullPath; }));
onUnmounted(router.afterEach((to, from, failure) => {
  if (to.fullPath !== historyTarget) return;
  historyTarget = undefined;
  // A pop can reopen the map without changing either the view or its saved ID.
  if (!failure && topology.value && (from.query.networkTable === '1' || from.query.asset)
    && typeof to.query.saved === 'string' && to.query.saved === from.query.saved && to.query.view === from.query.view) {
    layoutHistory.value++;
  }
}));
watch([() => route.query.saved, () => query.value.view === model.View.NETWORK, layoutHistory], async ([id, network], [previousId], cleanup) => {
  if (id !== previousId) acceptLayout([]);
  layoutReady.value = false;
  if (!network || typeof id !== 'string') return;
  let cancelled = false;
  cleanup(() => { cancelled = true; });
  const current = () => !cancelled && route.query.saved === id;
  try {
    const view = await currentView(id, current);
    if (!current()) return;
    replaceSavedPins(view.query?.network?.layout?.pins ?? []);
    layoutReady.value = true;
  } catch (failure) {
    if (current()) {
      savedPins.value = [];
      error.value = String(failure);
    }
  }
}, { immediate: true });
watch(() => route.fullPath, () => { viewIntent++; }, { flush: 'sync' });
watch([() => route.query.asset, () => route.query.incarnation, () => query.value.roots.map(key).join('|'), () => key(query.value.focus), () => query.value.view, () => route.query.saved], () => { ownerRequestContext.value = undefined; recordingContainer.value = undefined; });
watch(() => route.fullPath, () => {
  if (powerCorrection.value !== key(route.query.asset && route.query.incarnation ? { assetId: String(route.query.asset), incarnation: String(route.query.incarnation) } : undefined)) powerCorrection.value = undefined;
});
watch(() => route.fullPath, () => load());
watch(() => query.value.view === model.View.NETWORK, network => {
  if (network) void loadSites();
  else siteRequest?.abort();
}, { immediate: true });
onMounted(async () => {
  try {
    await metadata();
    await load();
  } catch (e) {
    error.value = String(e);
  } finally {
    opened.value = true;
  }
});
</script>
<template><div class="shell" :class="{ 'has-detail': !!detail?.item, 'selecting': selectMode || selected.length > 0 }"><aside class="sidebar"><a class="brand" href="#/">omloom<span>Infrastructure workspace</span></a><p class="nav-caption">Workspace</p><nav aria-label="Views"><button v-for="v in presentations" :key="v.id" :class="{ active: query.view === v.id }" :aria-pressed="query.view === v.id" @click="change({ view: String(v.id), kind: undefined })"><WorkspaceIcon :view="v.id" />{{ v.name }}</button></nav>
<div class="saved-heading"><p class="nav-caption">SAVED VIEWS</p><button aria-label="Save current view" @click="editor = 'view'">+</button></div><input v-if="views.length" v-model="viewSearch" aria-label="Find saved views" placeholder="Find a saved view" maxlength="100"><button v-for="v in matchingViews" :key="v.id" class="saved-link" @click="useView(v)">{{ v.audiences.length ? '♧' : '◦' }} {{ v.name }}</button><p v-if="!views.length" class="sidebar-hint">Keep useful selections here.</p><p v-else-if="!matchingViews.length" class="sidebar-hint">No visible definitions match.</p>
<div class="fixture"><span class="status-dot" />Local development<strong>{{ identity?.name ?? 'Connecting…' }}</strong><small>Fixture scope: {{ identity?.fixture }}</small></div></aside>
<main><header class="topbar"><div class="breadcrumb">Workspace <span>/</span> {{ currentTitle }}</div><button @click="refreshInventory" :disabled="loading">↻ Refresh</button></header>
<ContainerRecreationPanel v-if="identity&&!route.query.asset&&!detail?.item" ref="recreationPanel" :working="working" :writable="identity.writable" :visible-workloads="visibleRecreationWorkloads" :refresh-current="reloadSelection" @indicators="setRecreationIndicators" @changed="saved()" @open="openTargetInOwnScope" />
<div class="workspace-head"><div><h1>{{ currentTitle }}</h1><p class="workspace-description">{{ viewDescription }}</p></div><div class="actions workspace-actions" @keydown.esc="closeActions"><div id="workspace-secondary" ref="secondaryActions" class="secondary-actions" :class="{ open: moreActions }"><button v-if="[model.View.OVERVIEW,model.View.HARDWARE].includes(query.view)" :aria-pressed="spatial" @click="spatial=!spatial;closeActions()">3D scene</button><button class="phone-refresh" @click="refreshInventory" :disabled="loading">Refresh inventory</button><button :disabled="loading || exportBusy" @click="exportCsv(false)">Export matching results</button><button v-if="identity?.writable" @click="editor = 'import'">Import CSV</button><button v-if="identity?.writable" @click="moreActions = false; editor = 'host-import'">Import host report</button><button v-if="identity?.schemaAdmin" @click="editor = 'schema'">Company fields</button></div><button v-if="identity?.writable" class="primary" :disabled="loading" @click="create">+ Create resource</button><button ref="moreButton" class="phone-more" :aria-expanded="moreActions" aria-controls="workspace-secondary" @click="toggleActions">More</button></div></div>
<div class="scopebar"><span class="scope-label">SCOPE</span><template v-if="detail?.item"><strong>{{ detailName || detail.item.target?.assetId.slice(-8) }}</strong><button @click="closeDetail">Enclosing selection</button></template><button v-else-if="query.roots.length" @click="change({ scope: undefined, scopeInc: undefined })">{{ query.roots.length }} selected root{{ query.roots.length === 1 ? '' : 's' }} <span aria-hidden="true">×</span></button><span v-else>All permitted infrastructure</span><small>{{ detail?.item ? 'Local components and known facts' : 'Changing views preserves this scope.' }}</small></div>
<CategoryNav :view="query.view" :kinds="query.kinds" @select="kinds => change({kind:kinds.length?kinds.map(String):undefined})" />
<div v-if="spatial&&[model.View.OVERVIEW,model.View.HARDWARE].includes(query.view)" class="representation-controls" aria-label="Workspace representation"><button @click="spatial=false">Return to table</button></div>
<q-banner v-if="inventory.connectionLost" class="bg-warning text-dark" role="status">{{ $t('live.connectionLost') }}</q-banner>
<q-banner v-else-if="inventoryChanged && refreshHeld && !failedRead" class="bg-info text-dark" role="status">{{ detailEdited ? $t('live.changedDuringInput') : $t('live.changed') }}<template #action><q-btn flat no-caps :label="$t('live.show')" @click="reloadSelection" /></template></q-banner>
<p v-if="notice" class="notice" role="status">{{ notice }}<button aria-label="Dismiss notice" @click="notice = ''">×</button></p><p v-if="error" class="error" role="alert">{{ error }}<button @click="reloadSelection">Reload selection</button><button v-if="route.query.asset&&route.query.incarnation" @click="resolveIdentityReference">Locate retained identity</button></p>
<section v-if="resolvedAlias?.canonical" aria-label="Corrected reference"><p>Original reference {{ resolvedAlias.original?.assetId }}. Current permitted identity: {{ display(resolvedAlias.canonical.fields.find(v=>v.name==='name')) }}.</p><button @click="openResolvedIdentity">Open retained resource</button></section>
<div class="workspace-content" :class="{ split: !!detail?.item }"><PhysicalScene v-if="spatial&&[model.View.OVERVIEW,model.View.HARDWARE].includes(query.view)" :items="page.items" :focus="detail?.item" :working="working" :inactive="loading" @open="open" /><section v-show="!spatial||![model.View.OVERVIEW,model.View.HARDWARE].includes(query.view)" class="inventory" aria-label="Inventory"><div class="inventory-toolbar"><form class="search" @submit.prevent="change({ search: search || undefined })"><input v-model="search" aria-label="Search inventory" placeholder="Search inventory…" maxlength="256"><button>Search</button></form><div class="query-tools"><button aria-label="Resource kinds" @click="editor = 'kinds'">Resource kinds<span v-if="query.kinds.length"> ({{ query.kinds.length }})</span></button><button @click="editor = 'filter'">Add filter<span v-if="query.predicates.length"> ({{ query.predicates.length }})</span></button><label class="check"><input :checked="query.unplaced" type="checkbox" @change="change({ unplaced: ($event.target as HTMLInputElement).checked ? '1' : undefined })">Unplaced</label></div></div>
<div v-if="query.view === model.View.NETWORK && !route.query.asset" class="network-selectors">
  <label>Site
    <select :value="unknownSite ? 'unknown' : sites.length ? 'selected' : ''" @change="chooseSite(($event.target as HTMLSelectElement).value)">
      <option value="">All permitted locations</option>
      <option value="unknown">No known site</option>
      <option v-if="sites.length" value="selected" disabled>{{ sites.length }} selected</option>
      <option v-for="site in siteOptions.filter(item => !sites.some(selected => key(selected) === key(item.target)))" :key="key(site.target)" :value="key(site.target)">{{ identityName(site) }}</option>
    </select>
  </label>
  <button v-for="site in sites" :key="key(site)" @click="removeSite(site)">{{ identityName(siteOptions.find(item => key(item.target) === key(site))) || 'Selected site' }} ×</button>
  <button v-if="siteCursor" @click="loadSites()">First sites</button>
  <button v-if="siteNext" @click="loadSites(siteNext)">More sites</button>
  <div v-if="siteError" role="alert" class="hint">{{ siteError }} <button @click="loadSites(retrySiteCursor)">Retry sites</button></div>
  <label>Project / selection
    <select :value="route.query.project || (query.roots.length ? 'explicit' : '')" @change="chooseProject(($event.target as HTMLSelectElement).value)">
      <option value="">All permitted resources</option>
      <option v-if="query.roots.length && !route.query.project" value="explicit" disabled>Selected resources</option>
      <option v-for="view in views.filter(v => v.query?.roots.length)" :key="view.id" :value="view.id">{{ view.name }}</option>
    </select>
  </label>
  <div class="representation-controls" aria-label="Network presentation">
    <button :aria-pressed="topology" @click="change({ networkTable: undefined })">Topology</button>
    <button :aria-pressed="!topology" @click="change({ networkTable: '1' })">Table</button>
  </div>
</div>
<div class="inventory-content" :class="{ 'network-with-navigator': query.view === model.View.NETWORK && navigatorOpen }">
<details v-if="query.view === model.View.NETWORK" class="network-navigator"
  :open="navigatorOpen"
  @toggle="navigatorOpen = ($event.target as HTMLDetailsElement).open">
  <summary>Resource navigator</summary>
  <nav v-if="navigatorOpen" aria-label="Network resources">
    <button :aria-current="!query.focus ? 'true' : undefined" @click="chooseBranch()">All resources in selection</button>
    <NetworkTree :key="treeScope" :query="treeQuery" :refresh="navigatorRefresh" :selected="query.focus" :ancestors="[]"
      @select="chooseBranch" @inspect="open" />
  </nav>
</details>
<div class="inventory-results">
<div v-if="branch && !route.query.asset" class="table-meta" aria-label="Selected network scope">
  <div><strong>{{ identityName(branchItem) || 'Selected network branch' }}</strong>
    <small v-if="branchItem"> · {{ label(branchItem.kind) }}</small></div>
  <div><button @click="open(branch)">Inspect selected resource</button><button @click="chooseBranch()">Clear branch</button></div>
</div>
<div class="table-meta"><span>{{ page.total.toString() }} resources<span v-if="loading"> · Loading…</span></span><div><button v-if="!topology" @click="editor = 'columns'">Columns</button><button @click="editor = 'view'">Save view</button><button v-if="activeView" @click="useView(activeView)">Reset adjustments</button><button v-if="identity?.writable && query.view === model.View.NETWORK && actions.allocations.length" @click="allocate">Allocate IP / prefix</button></div></div>
<div v-if="query.predicates.length||query.responsibility" class="selection"><span v-for="(p, index) in query.predicates" :key="index" class="chip">{{ definitions.find(d => d.id === p.field)?.name ?? p.field }} = {{ display(p.value) }}<button :aria-label="`Remove filter ${index + 1}`" @click="filters(query.predicates.filter((_, i) => i !== index),query.responsibility)">×</button></span><span v-if="query.responsibility" class="chip">{{model.ResponsibilityFacet[query.responsibility.facet]?.toLowerCase().replaceAll('_',' ')}}: {{query.responsibility.issuer}} / {{query.responsibility.subject}}<button aria-label="Remove responsibility filter" @click="filters(query.predicates)">×</button></span></div>
<section v-if="query.view === model.View.NETWORK && !route.query.asset && !loading && !error && page.total === 0n && scopeRestrictions.length" class="network-topology-links" aria-label="Recover empty network selection">
  <h3>No matching resources in the current selection</h3>
  <p>Remove one restriction while retaining the other filters.</p>
  <ul><li v-for="restriction in scopeRestrictions" :key="restriction.id"><button :disabled="scopeBusy" @click="relaxScope(restriction.id)">Remove {{ restriction.id }}: {{ restriction.name }}</button><span> · Keep {{ remainingScope(restriction.id) }}</span><small v-if="scopeProbe.has(restriction.id)" role="status"> · {{ scopeProbe.get(restriction.id) }}</small></li></ul>
  <button v-if="scopeRestrictions.length > 1" :disabled="scopeBusy" @click="checkScopeFilters">Check filters</button>
</section>
<div v-if="scopeUndo?.applied === route.fullPath" class="selection" role="status">Network selection adjusted.<button @click="undoScopeRelaxation">Undo</button></div>
<KeepAlive><NetworkTopology v-if="topologyMode || (query.view === model.View.NETWORK && neighborhoodRoot)" v-show="topologyVisible" :page="topologyMode ? topologyPage : page" :table="!topologyMode" :name="resourceName" :pins="pins" :selected="detail?.item?.target" :root="neighborhoodRoot" :scope="neighborhoodScope" :sites="sites" :unplaced="unknownSite" :visible="topologyVisible" :loading="loading" @open="openFromTopology" @boundary="openNetworkBoundary" @close-neighborhood="closeNeighborhood" @show-map="change({ networkTable: undefined })" @pin="pin" @clear="clearPins" /></KeepAlive>
<template v-if="!topology">
<div v-if="selected.length" class="selection"><span>{{ selected.length }} selected</span>
<button class="primary" :disabled="loading || exportBusy || selectionStale" @click="exportCsv(true)">Download selected ({{ selected.length }})</button>
<button :disabled="loading || exportBusy" @click="exportSettings = true">Fields and preview</button>
<small>Spreadsheet CSV · Identity, incarnation, kind and {{ exportColumns.length }} fields<span v-if="exportPrefixCidr && exportColumns.includes('name') && !exportColumns.includes('cidr')"> · Prefix CIDR</span></small>
<details class="selected-members"><summary>Inspect selection ({{ selected.length }})</summary><ul><li v-for="member in members" :key="key(member.target)"><span>{{ member.title }} <small>{{ member.target.assetId.slice(-8) }}</small></span><button :aria-label="'Remove ' + member.title + ' ' + member.target.assetId.slice(-8)" @click="selected = selected.filter(id => id !== key(member.target))">Remove</button></li></ul></details>
<p v-if="selectionStale" role="status">Inventory changed since selection. Refresh the selection before downloading.<button :disabled="loading" @click="refreshSelection">Refresh selection</button></p>
<button :disabled="loading || selectionStale" @click="selectedScope">Use selected as scope</button><button v-if="selectedDevices" :disabled="loading" @click="reviewSelectedFacts">Check selected devices</button><button v-if="comparable" :disabled="loading" @click="compareIdentity">Compare identity</button><button v-if="segmentable" :disabled="loading" @click="recordSegment(selectedItems)">Record shared segment</button><button v-if="identity?.writable && allSelectedVisible" :disabled="loading" @click="editor = 'bulk'">Review bulk change</button><button @click="selected = []">Clear selection</button></div>
<div v-if="page.items.length" class="phone-list-tools"><button class="select-mode" :aria-pressed="selectMode||selected.length>0" @click="toggleSelection">{{ selectMode||selected.length ? 'Cancel selection' : 'Select' }}</button><label class="check select-page"><input type="checkbox" aria-label="Select phone page" :disabled="loading" :checked="page.items.every(i => selected.includes(key(i.target)))" @change="togglePageSelection(($event.target as HTMLInputElement).checked)">Select page</label><label>Sort<select aria-label="Sort resources" :value="`${query.sort}:${query.descending ? 'desc' : 'asc'}`" @change="change({ sort: ($event.target as HTMLSelectElement).value.split(':')[0], desc: ($event.target as HTMLSelectElement).value.endsWith(':desc') ? '1' : undefined })"><option value="name:asc">Name A–Z</option><option value="name:desc">Name Z–A</option><option value="kind:asc">Resource kind</option></select></label></div>
<div class="table-scroll"><table :class="{ 'has-name': query.columns.includes('name') }"><thead><tr><th class="select-col"><input aria-label="Select visible page" type="checkbox" :disabled="loading" :checked="!!page.items.length && page.items.every(i => selected.includes(key(i.target)))" @change="togglePageSelection(($event.target as HTMLInputElement).checked)"></th><th><button @click="change({ sort: 'kind', desc: query.sort === 'kind' && !query.descending ? '1' : undefined })">Resource kind <span v-if="query.sort === 'kind'">{{ query.descending ? '↓' : '↑' }}</span></button></th><th v-for="c in columnLabels" :key="c.id"><button v-if="c.id === 'name'" @click="change({ sort: 'name', desc: query.sort === 'name' && !query.descending ? '1' : undefined })">{{ c.name }} <span v-if="query.sort === 'name'">{{ query.descending ? '↓' : '↑' }}</span></button><span v-else>{{ c.name }}</span></th><th>Identity</th></tr></thead><tbody><template v-for="(group, groupIndex) in rowGroups" :key="groupIndex"><tr v-if="grouping && group.title" class="context-group"><td :colspan="columnLabels.length + 3"><button v-if="group.owner" :aria-label="`Open owner ${group.title}`" @click="open(group.owner)">{{ group.title }}</button><strong v-else>{{ group.title }}</strong><small>Resources on this page</small></td></tr><tr v-for="i in group.items" :key="key(i.target)" :class="{ focused: key(i.target) === key(detail?.item?.target) }"><td><input v-model="selected" type="checkbox" :disabled="loading" :value="key(i.target)" :aria-label="`Select ${identityName(i)}`"></td><td><span class="kind-tag">{{ label(i.kind) }}</span></td><td v-for="c in columnLabels" :key="c.id" :data-label="c.name" :class="{ 'empty-field': c.id !== 'name' && !display(i.fields.find(f => f.name === c.id)) }">
<div v-if="c.id === 'name' && rowAddresses(i)" class="resource-address">{{ rowAddresses(i) }}</div>
<small v-if="c.id === 'name' && [K.SERVICE, K.INTERFACE].includes(i.kind)" class="resource-owner">{{ contextPath(i) || 'Owner not known' }}</small>
<small v-if="c.id === 'name' && [K.WORKLOAD, K.CONTAINER].includes(i.kind)" class="resource-owner">{{ contextPath(i) || 'Execution context not available' }}</small>
<template v-if="c.id === 'name' && [K.WORKLOAD, K.CONTAINER].includes(i.kind)"><button v-if="workloadOwner(i)?.party" class="resource-owner responsibility-link" :aria-label="`Show resources owned by ${workloadOwner(i)?.party?.name}`" @click="filterOwner(i)">Claimed owner: {{ ownerCaption(i) }}</button><small v-else class="resource-owner">{{ ownerCaption(i) }}</small></template>
<button v-if="c.id === 'name'" class="resource-link" :title="rowContexts.get(key(i.target))?.prefixCidr" @click="open(i.target)">{{ resourceName(i) || 'Unnamed resource' }}</button><span v-else>{{ display(i.fields.find(f => f.name === c.id)) || '·' }}</span>
<button v-if="c.id==='name'&&i.target&&i.kind===K.WORKLOAD&&recreationPanel&&(recreationIndicators.has(key(i.target))||recreationIndicatorsIncomplete)" type="button" class="resource-owner" @click="recreationPanel.showFor(i.target)" :aria-label="`${recreationIndicators.has(key(i.target))?'Changes to clarify':'Check for changes'} for ${resourceName(i)}`">{{ recreationIndicators.has(key(i.target))?'Changes to clarify':'Check for changes' }}</button>
</td><td><button class="identity-link" @click="open(i.target)">{{ i.target?.assetId.slice(-8) }} ↗</button></td></tr></template></tbody></table></div>
</template>
<div v-if="!page.items.length && !loading && !error && !neighborhoodRoot" class="empty"><span aria-hidden="true">▦</span><h2>{{ initialEmpty ? 'Start with the infrastructure you know' : query.levelOnly ? 'No resources at this level in this view' : 'No resources match this selection' }}</h2><p>{{ initialEmpty ? 'Create a resource or preview a CSV import. Each object keeps its own stable identity.' : query.levelOnly ? 'Choose another view or open an enclosing resource to inspect its contents. Nested resources are shown inside their owners.' : 'Try another term or change the scope. Search only includes fields you may read.' }}</p><button v-if="identity?.writable" class="primary" @click="create">Create resource</button></div>
<footer class="pagination"><span>Current accepted state · revision {{ page.revision.toString() }}</span><div><button v-if="query.cursor" @click="change({ cursor: undefined })">First page</button><button :disabled="!page.next" @click="change({ cursor: page.next })">Next page →</button></div></footer></div></div></section>
<section v-if="detail?.item" class="detail" aria-label="Resource details" @input="detailEdited = true"><button class="back-to-list" @click="closeDetail">{{ parameters('trail').length ? 'Back to parent' : 'Back to inventory' }}</button><header><div><p class="eyebrow">{{ label(detail.item.kind) }}</p><h2 ref="detailHeading" tabindex="-1">{{ detailName || 'Resource details' }}</h2></div><div class="actions"><button @click="change({ scope: detail.item.target?.assetId, scopeInc: detail.item.target?.incarnation, asset: undefined, incarnation: undefined, trail: undefined })">Use as scope</button><button v-if="identity?.writable" @click="edit">Edit resource</button><button aria-label="Close resource details" @click="closeDetail">×</button></div></header><dl><template v-for="f in detail.item.fields" :key="f.name"><dt>{{ definitions.find(d => d.id === f.name)?.name ?? f.name.replaceAll('_',' ') }}</dt><dd>{{ display(f) }}</dd></template><dt>Stable identity</dt><dd class="mono">{{ detail.item.target?.assetId }}</dd><dt>Incarnation</dt><dd class="mono">{{ detail.item.target?.incarnation }}</dd><dt>Accepted revision</dt><dd>{{ detail.item.revision.toString() }}</dd></dl>
<button v-if="detail.item.target" @click="exploreNeighborhood(detail.item.target)">Explore recorded connections</button>
<section class="phone-context" aria-label="Local resources"><label for="local-perspective">Resource perspective</label><select id="local-perspective" :value="query.view" @change="change({ view: ($event.target as HTMLSelectElement).value, kind: undefined })"><option v-for="v in presentations" :key="v.id" :value="v.id">{{ v.name }}</option></select><div class="actions"><button v-if="identity?.writable && actions.creations.length" class="primary" @click="create">+ Create resource</button><button v-if="identity?.writable && query.view === model.View.NETWORK && actions.allocations.length" @click="allocate">Allocate IP / prefix</button></div><ul><li v-for="item in page.items.filter(i => key(i.target) !== key(detail?.item?.target))" :key="key(item.target)"><button @click="open(item.target)">{{ resourceName(item) || item.target?.assetId.slice(-8) }}</button><span>{{ label(item.kind) }}</span></li></ul><button v-if="page.next" @click="change({ cursor: page.next })">Next local resources</button></section>
<section v-if="[K.IP_ADDRESS, K.PREFIX, K.VLAN, K.ADDRESS_GROUP].includes(detail.item.kind)"><div class="section-title"><h3>{{ detail.item.kind === K.PREFIX ? 'Prefix details' : 'Address allocation' }}</h3><button v-if="identity?.writable" @click="editing = detail.item; editor = 'network'">Review network settings</button><button v-if="identity?.writable && [K.IP_ADDRESS, K.ADDRESS_GROUP].includes(detail.item.kind)" @click="editor = 'member'">Assign participant</button></div><p v-if="detail.group">Shared group: <button @click="open(detail.group.target)">{{ display(detail.group.fields.find(f => f.name === 'name')) }} · {{ detail.group.target?.assetId.slice(-8) }}</button></p><p v-if="!detail.participantsComplete" class="hint">Participant coverage is restricted. Missing participants do not prove the allocation is free.</p><ul><li v-for="p in detail.participants" :key="key(p.interface)"><button @click="open(p.interface)">Interface {{ p.interface?.assetId.slice(-8) }}</button><span v-if="p.priority !== undefined"> · Intended priority {{ p.priority }}</span><button v-if="identity?.writable" @click="removeParticipant(p)">Remove participant</button></li></ul></section>
<button v-if="detail.item.kind === K.ADDRESS_REFERENCE && identity?.writable" @click="editor = 'binding'">Resolve address in broader scope</button>
<button v-if="identity?.writable&&[K.DEVICE,K.VIRTUAL_MACHINE].includes(detail.item.kind)" :disabled="detailLoading||detailStale" @click="editing=detail.item;editor='host-refresh'">Load observation package</button>
<CurrentAddresses v-for="value in detail.currentAddresses" :key="value.sourceId" :value="value" />
<section v-if="[K.DEVICE,K.VIRTUAL_MACHINE,K.SOFTWARE_INSTALLATION,K.INTERFACE].includes(detail.item.kind)" aria-label="Identity candidates"><button :disabled="findingCandidates" @click="findIdentityCandidates">Find possible duplicates in enclosing selection</button><p v-if="findingCandidates" role="status">Checking indexed source claims…</p><template v-if="identityCandidates"><p v-if="!identityCandidates.length">No comparable candidates are available in this selection. Missing evidence does not prove that there are no duplicates.</p><ul><li v-for="candidate in identityCandidates" :key="key(candidate.target)">{{ label(candidate.kind) }} · {{ display(candidate.fields.find(v=>v.name==='name')) }} <button @click="compareCandidate(candidate)">Compare with candidate</button></li></ul></template></section>
<button v-if="detail.item.kind === K.VIRTUAL_MACHINE && identity?.writable && detail.item.target" @click="placementVm=detail.item.target">Change hypervisor after migration</button>
<HostIdentityEvidence :observations="detail.identity" />
<SegmentPanel v-if="detail.item.target && !loading && [K.VIRTUAL_MACHINE,K.L2_DOMAIN].includes(detail.item.kind)" :key="'segments/'+key(detail.item.target)+'/'+detail.item.revision" :item="detail.item" :working="working" :recordable="actions.recordSegment" @open="openTargetInOwnScope" @edit="recordSegment" />
<p v-if="detailStale" role="status">Showing the previous resource read. Refresh before relying on these details.</p>
<RequirementsPanel v-if="detail.item.target&&[K.DEVICE,K.PROVIDER_ACCOUNT].includes(detail.item.kind)" :key="key(detail.item.target)" :target="detail.item.target" :kind="detail.item.kind" :revision="detail.item.revision" :refreshing="detailLoading" :owner-action-disabled="loading||detailStale" :working="working" :view="query.view" :refresh="saved" :initial-question="initialNeighborhoodQuestion" @question="rememberNeighborhoodQuestion" @review="reviewFindings" @owner-request="ownerRequestContext={account:$event}" />
<PhysicalFacts v-if="detail.item.target&&!loading&&[K.SITE,K.RACK,K.DEVICE,K.PORT,K.CABLE,K.LOCATION,K.PHYSICAL_COMPONENT,K.PHYSICAL_POSITION,K.POWER_FEED].includes(detail.item.kind)" :key="key(detail.item.target)+'/'+detail.item.revision" :target="detail.item.target" :kind="detail.item.kind" :working="working" :reveal="powerCorrection === key(detail.item.target)" @equipment="edit" @saved="notice='Physical facts saved.'; load()" />
<PowerPathsPanel v-if="detail.item.target&&!loading&&[K.RACK,K.DEVICE,K.PORT,K.PHYSICAL_COMPONENT,K.POWER_FEED].includes(detail.item.kind)" :key="'power/'+key(detail.item.target)+'/'+detail.item.revision" :target="detail.item.target" :anchor="detail.item" :working="working" :restore="restoredPower" @remember="rememberPower" @inspect="inspectPower" />
<!-- Keep drafts mounted across navigation. Planning explicitly enters the enclosing selection, preserving its roots rather than the card focus. -->
<PhysicalPlanner v-if="detail.item.target&&[K.SITE,K.LOCATION,K.RACK,K.PHYSICAL_POSITION,K.CABLE].includes(detail.item.kind)" :key="'plan/'+key(detail.item.target)" :target="detail.item.target" :kind="detail.item.kind" :working="enclosing" :definitions="definitions" :inactive="loading" @changed="load" @open="openTargetInOwnScope" />
<PhysicalPositions v-if="detail.item.target&&!loading&&[K.RACK,K.DEVICE,K.PORT,K.PHYSICAL_COMPONENT].includes(detail.item.kind)" :key="'positions/'+key(detail.item.target)" :target="detail.item.target" :working="working" @open="open" @changed="notice='Physical position saved.'; load()" />
<ResponsibilityPanel v-if="detail.item&&!loading" :key="key(detail.item.target)+'/'+detail.item.revision" :item="detail.item" :working="working" @changed="saved()" @open="open" />
<CableEnds v-if="detail.item.target&&detail.item.kind===K.CABLE" :key="'ends/'+key(detail.item.target)" :target="detail.item.target" :working="working" :inactive="loading" @changed="notice='Cable-end definition saved.';load()" />
<PhysicalOffers v-if="detail.item.target&&[K.RACK,K.PHYSICAL_POSITION,K.DEVICE].includes(detail.item.kind)" :key="'offers/'+key(detail.item.target)" :target="detail.item.target" :working="working" :inactive="loading" @changed="load"/>
<AccountPanel v-if="detail.item?.kind===K.PROVIDER_ACCOUNT&&!loading&&!detailLoading&&!detailStale&&identity" :key="key(detail.item.target)+'/'+detail.item.revision" :item="detail.item" :working="working" :actor="identity.name" :definitions="definitions" @changed="saved()" @open="open" @share="editor='view'" />
<button v-if="detail.item.target&&detail.item.kind!==K.PROVIDER_ACCOUNT&&identity?.writable" :disabled="loading||detailLoading||detailStale" @click="ownerRequestContext={target:detail.item.target}">Request account owner action</button>
<OwnerRequestEditor v-if="ownerRequestContext&&identity" v-bind="ownerRequestContext" :working="working" :actor="identity.name" :definitions="definitions" @close="ownerRequestContext=undefined" @saved="saved()" @recovered="saved()" />
<button v-if="[K.CONTAINER,K.WORKLOAD].includes(detail.item.kind)&&identity?.writable" :disabled="loading||detailLoading||detailStale" @click="recordingContainer=detail.item">{{ detail.item.kind===K.CONTAINER?'Record recreation':'Record new instance' }}</button>
<ContainerRecreationPanel v-if="identity&&detail.item.target&&[K.WORKLOAD,K.SOFTWARE_INSTALLATION,K.DEVICE,K.VIRTUAL_MACHINE,K.SITE,K.LOCATION,K.RACK].includes(detail.item.kind)" ref="recreationPanel" :key="key(detail.item.target)" :working="model.WorkingContext.create({roots:[detail.item.target],expected:page.revision})" :writable="identity.writable" :visible-workloads="visibleRecreationWorkloads" :refresh-current="reloadSelection" @indicators="setRecreationIndicators" @changed="saved()" @open="openTargetInOwnScope" />
<ContainerRecording v-if="recordingContainer&&identity" :anchor="recordingContainer" @close="recordingContainer=undefined" @inspect="async workload => { recordingContainer=undefined; await openTargetInOwnScope(workload); }" @saved="async (workload, instance) => { recordingContainer=undefined; recordedContainer={workload,instance}; await openTargetInOwnScope(workload); await saved(); }" />
<p v-if="recordedContainer&&key(recordedContainer.workload)===key(detail.item.target)" role="status">Instance recorded. <button @click="open(recordedContainer.instance)">Open recorded instance</button></p>
<p v-if="detail.networkNext || networkCursor" class="hint">Showing one bounded evidence page. Observation counts and filters apply to this page.</p>
<HostNetwork v-for="evidence in detail.hostNetwork" :key="evidence.sourceId" :evidence="evidence" @open="open" />
<div v-if="detail.networkNext || networkCursor" class="actions"><button v-if="networkCursor" :disabled="networkLoading" @click="networkEvidence()">First evidence page</button><button v-if="detail.networkNext" :disabled="networkLoading" @click="networkEvidence(detail.networkNext)">Next evidence page</button></div>
<div class="section-title"><h3>Typed relationships</h3><button v-if="identity?.writable" @click="relations">Connections in broader scope</button></div><p v-if="!detail.relations.length" class="hint">No relationships visible in this scope. This does not establish absence outside it.</p><ul><li v-for="r in detail.relations" :key="r.relationId"><button @click="open(key(r.from) === key(detail.item?.target) ? r.to : r.from)">{{ RelationKind[r.kind]?.replace('RELATION_KIND_', '').toLowerCase().replaceAll('_',' ') }} · {{ relatedName(key(r.from) === key(detail.item?.target) ? r.to : r.from) }}</button><button v-if="identity?.writable" @click="removeRelation(r)">Remove relationship</button></li></ul>
<button v-if="detail.relationsNext" @click="nextRelations">Next relationships</button>
<template v-for="section in [{ title: 'Observed evidence', items: detail.observed }, { title: 'Import proposals', items: detail.imported }]" :key="section.title"><h3>{{ section.title }}</h3><p v-if="!section.items.length" class="hint">{{ detail.hostNetwork.length && section.title === 'Observed evidence' ? 'No additional visible field evidence.' : 'No visible current evidence. Accepted values are not observations.' }}</p><div v-for="o in section.items" :key="o.evidence?.sourceId"><p class="mono">Source {{ o.evidence?.sourceId }}</p><dl><template v-for="f in o.evidence?.fields" :key="f.name"><dt>{{ f.name }}</dt><dd>{{ display(f) }}</dd></template></dl></div></template></section>
</div><AvailabilityAccess/></main></div>
<AssetEditor v-if="editor === 'asset'" :item="editing" :initial-kind="initialKind" :initial-hypervisor="query.view === model.View.VIRTUALIZATION && query.kinds.length === 1 && query.kinds[0] === K.SOFTWARE_INSTALLATION" :definitions="definitions" :working="working" :view="query.view" @close="editor = ''" @saved="saved" />
<SchemaEditor v-if="editor === 'schema'" :definitions="definitions" :revision="page.revision" @close="editor = ''" @saved="saved" />
<ImportEditor v-if="editor === 'import'" :definitions="definitions" :working="working" @close="editor = ''" @saved="saved" />
<HostImportEditor v-if="editor === 'host-import'" :working="working" @close="editor = ''" @saved="saved" />
<!-- Keep the opened subject independent of navigation, including uncertain acceptance retries. -->
<HostImportEditor v-if="editor === 'host-refresh'&&editing?.target" :host="editing" :working="model.WorkingContext.create({roots:[editing.target]})" @close="editor = ''" @saved="saved" />
<HostIdentityCompare v-if="identityPair" :left="identityPair.left" :right="identityPair.right" :working="identityPair.working" @close="identityPair=undefined" @changed="load()" />
<SegmentEditor v-if="segmentDraft" :subjects="segmentDraft.subjects" :membership="segmentDraft.membership" @close="segmentDraft = undefined" @saved="segmentDraft = undefined; saved()" />
<VmPlacement v-if="placementVm" :target="placementVm" :working="enclosing" @close="placementVm=undefined" @saved="placementSaved" />
<ViewEditor v-if="editor === 'view' && identity" :query="savedQuery" :identity="identity" :existing="activeView" :layout-blocked="savedLayoutBlocked" @close="editor = ''" @saved="viewSaved" />
<NetworkEditor v-if="editor === 'network'" :item="editing" :group="editing ? detail?.group : undefined" :definitions="definitions" :working="editing ? enclosing : working" :allocations="actions.allocations" :view="query.view" @close="editor = ''" @saved="saved" @refresh="refreshInventory" />
<MemberEditor v-if="editor === 'member' && detail" :detail="detail" :working="enclosing" :removal="participantRemoval" @close="editor = ''; participantRemoval = undefined" @saved="participantRemoval = undefined; saved()" />
<FilterEditor v-if="editor === 'filter'" :definitions="definitions" :predicates="query.predicates" :responsibility="query.responsibility" @close="editor = ''" @apply="filters" />
<BulkEditor v-if="editor === 'bulk'" :items="selectedItems" :revision="page.revision" :definitions="definitions" :working="branch && !route.query.asset ? enclosing : working" @close="editor = ''" @saved="saved" />
<SelectedRequirements v-if="factReview" :items="factReview.items" :working="factReview.working" :definitions="definitions" :findings="factReview.findings" @close="factReview=undefined" @saved="saved" />
<RelationEditor v-if="editor === 'relation' && detail?.item?.target" :target="detail.item.target" :working="enclosing" @close="editor = ''" @saved="saved" />
<AddressBinding v-if="editor === 'binding' && detail?.item" :item="detail.item" :working="enclosing" :definitions="definitions" @close="editor = ''" @saved="saved" />
<SelectionEditor v-if="editor === 'kinds'" title="Resource kinds" :options="kindOptions" :selected="query.kinds.map(String)" :allow-empty="true" @close="editor = ''" @apply="values => { editor = ''; change({ kind: values }); }" />
<SelectionEditor v-if="editor === 'columns'" title="Columns" :options="columnOptions" :selected="query.columns" :allow-empty="false" @close="editor = ''" @apply="values => { editor = ''; change({ columns: values.join(',') }); }" />
<ExportDialog v-if="exportSettings && selectionRevision !== undefined" :targets="members.map(member => member.target)" :columns="exportColumns" :options="exportOptions" :revision="selectionRevision" :include-prefix-cidr="exportPrefixCidr" @refreshed="observeExportRevision" @close="exportSettings = false" />
</template>
