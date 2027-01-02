<script setup lang="ts">
import { computed, useTemplateRef } from 'vue';
import { useI18n } from 'vue-i18n';
import {
  withoutIdentity,
  type Distinction,
  type Distinctions,
} from '@/composables/use-resource-context';
import { useWorkspaceWidth } from '@/composables/use-workspace-width';
import { distinctPart } from '@/services/distinct-text';
import { giveFocus } from '@/services/given-focus';
import { isIdentityEnd, tellApart } from '@/services/told-apart';
import { key, label, readsAsAnother, type AssetRef, type model } from './api';

/** Where the shown list or card is, and the way back to each level above it. */
const props = defineProps<{
  /** The working roots; none means the whole permitted inventory. */
  roots: AssetRef[];
  /** Where each root is, in the same order; empty until the list has arrived. */
  rootPaths: model.ResourcePath[];
  /** Descriptions of the resources listed now, by key; roots can be among them. */
  descriptions: ReadonlyMap<string, string>;
  /** Where the open branch or card is; undefined while that is not known. */
  path: model.ResourcePath | undefined;
  /** What the person has told resources of equal names by, by key. */
  words: Distinctions;
  /** The open branch or card; undefined at the start of the selection. */
  current: { target: AssetRef; name: string } | undefined;
  card: boolean;
  /** The current card can be shown as a list of its contents. */
  contents: boolean;
  /** Nothing that the person may see belongs to the current card. */
  childless: boolean;
  /** Conditions restrict those contents, as in a saved view. */
  matching: boolean;
  /** The tree is a screen of its own and opens from here. */
  navigable: boolean;
  /** The card was opened from a scope that does not hold it. */
  outside: boolean;
}>();
const emit = defineEmits<{
  navigate: [];
  start: [];
  browse: [target: AssetRef, name: string];
  /** A choice among equal roots brings along the words that told them apart. */
  open: [target: AssetRef, words?: Distinction | undefined];
  contents: [];
  clear: [];
  /** Back to the scope that the card was opened from. */
  return: [];
}>();
const { t } = useI18n();
const { compact } = useWorkspaceWidth();

interface Words extends Distinction {
  /**
   * What tells the place by itself. A description after it can read like the mark of another
   * place, which a person who only hears the name could not tell from this one.
   */
  own: string;
}
interface Step {
  id: string;
  name: string;
  /** What else tells the place from another one of its name. */
  words?: Words | undefined;
  /** Absent where the person already is, and above the working roots, which a click must not widen. */
  go?: () => void;
}
const nameOf = (place: model.OwnerContext) => place.name || label(place.kind);
/**
 * The words that the person knows the place by, while they are still true of it: its kind, the
 * mark of its identity or the part of its description that differs. Otherwise its description.
 * A kind that is `shown` in place of a name is not repeated.
 */
function wordsOf(
  { target, kind, description }: model.OwnerContext,
  shown: string,
): Words | undefined {
  const told = props.words.get(key(target));
  const byKind = told?.full === label(kind) && told.full !== shown;
  if (told && (byKind || isIdentityEnd(target?.assetId ?? '', told.full)))
    return {
      full: [told.full, description].filter(Boolean).join(' · '),
      brief: told.brief,
      own: told.full,
    };
  if (!description) return undefined;
  const brief = told?.full === description ? told.brief : description;
  return { full: description, brief, own: description };
}
/**
 * The words of the shown place. Its kind in place of a name fits many resources, and a name can
 * read like the label of another one; there the end of its identity comes first. A person who
 * chose the place without seeing its identity would not recognise it by that.
 */
function wordsHere(place: model.OwnerContext, shown: string): Words | undefined {
  const words = wordsOf(place, shown);
  if (props.words.get(key(place.target))?.unseen) return words;
  const identity = place.target?.assetId ?? '';
  const mark = identity.slice(-8);
  const vague = place.name ? readsAsAnother(place.name, place.target) : shown === label(place.kind);
  if (!vague || !mark || isIdentityEnd(identity, words?.brief ?? '')) return words;
  return { full: [mark, words?.full].filter(Boolean).join(' · '), brief: mark, own: mark };
}
const several = computed(() => props.roots.length > 1);
const single = computed(() => (props.roots.length === 1 ? props.roots[0] : undefined));

const singleName = computed(() => {
  const last = props.rootPaths[0]?.resources.at(-1);
  return last ? nameOf(last) : t('workspace.path.unavailable');
});
const way = computed(() => {
  const { current } = props;
  const own = (current ? props.path : single.value && props.rootPaths[0])?.resources ?? [];
  // The path of a card starts at its working root. What is around the root tells it from an
  // equal one, and stays a plain name, since a click there would leave the selection.
  const around = props.rootPaths.find(
    ({ resources }) => key(resources.at(-1)?.target) === key(own[0]?.target),
  );
  const places = around ? [...around.resources, ...own.slice(1)] : own;
  const rootKeys = props.roots.map(key);
  const root = places.findIndex((place) => rootKeys.includes(key(place.target)));
  return { places, rootKeys, root };
});
/** The known way does not reach the selected root, so the root is named beside it, not above it. */
const scopeApart = computed(() => !!props.current && !!single.value && way.value.root < 0);
const steps = computed((): Step[] => {
  const { current } = props;
  const { places, rootKeys, root } = way.value;
  const start = () => emit('start');
  const result: Step[] = [];
  if (!props.roots.length)
    result.push({ id: 'all', name: t('workspace.scope.all'), ...(current && { go: start }) });
  else if (single.value && root < 0 && !current)
    result.push({ id: key(single.value), name: singleName.value });
  for (const [index, place] of places.slice(0, -1).entries()) {
    const { target } = place;
    const step: Step = {
      id: key(target),
      name: nameOf(place),
      words: wordsOf(place, nameOf(place)),
    };
    if (single.value && index === root) step.go = start;
    else if (target && (!rootKeys.length || (root >= 0 && index >= root)))
      step.go = () => emit('browse', target, nameOf(place));
    result.push(step);
  }
  const last = places.at(-1);
  if (!current && !last) return result;
  const name = current?.name || (last ? nameOf(last) : '');
  result.push({ id: 'here', name, words: last && wordsHere(last, name) });
  return result;
});
/**
 * What holds a card without contents of its own: its neighbours are there, while its own
 * level would be empty. Undefined where a click there would leave the selection.
 */
const holder = computed(() => {
  const step = way.value.places.length > 1 ? steps.value.at(-2) : undefined;
  return props.childless && step?.go ? { name: step.name, go: step.go } : undefined;
});
const ownContents = computed(() =>
  t(props.matching ? 'workspace.path.matching' : 'workspace.path.contents', {
    name: steps.value.at(-1)?.name ?? '',
  }),
);
/**
 * The middle of a long way, which a menu keeps in reach. What holds the place and what is
 * around that stay on the screen, since equal hosts differ only there.
 */
const folded = computed(() => {
  const most = compact.value ? 4 : 6;
  return steps.value.length > most ? steps.value.slice(1, -3) : [];
});
const outer = computed(() => (folded.value.length ? steps.value.slice(0, 1) : []));
const nearest = computed(() => (folded.value.length ? steps.value.slice(-3) : steps.value));
const openable = computed(() => (props.card ? undefined : (props.current?.target ?? single.value)));
/**
 * Equal roots carry the words of their descriptions that differ, as in the tree. That needs
 * all of them in the list; otherwise the mark of the exact resource tells them apart, the
 * same that the list shows as identity.
 */
const rootNames = computed(() => {
  const roots = props.rootPaths.map(({ resources }, index) => {
    const root = props.roots[index];
    const last = resources.at(-1);
    return {
      id: key(root),
      target: last?.target,
      name: last ? nameOf(last) : t('workspace.path.unavailable'),
      place: resources.slice(0, -1).map(nameOf).join(' / '),
      assetId: root?.assetId ?? '',
      description: props.descriptions.get(key(root)),
    };
  });
  type Root = (typeof roots)[number];
  const twins = (one: Root, other: Root) => one.name === other.name && one.place === other.place;
  const listed = roots.map((root) => {
    const descriptions = roots
      .filter((other) => twins(root, other))
      .map(({ description }) => description)
      .filter((description) => description !== undefined);
    const known = descriptions.length === roots.filter((other) => twins(root, other)).length;
    return { ...root, words: known ? (root.description ?? '') : '', descriptions };
  });
  const marks = tellApart(listed, twins);
  return listed.map((root, at) => {
    const mark = marks[at];
    const brief =
      mark?.by === 'words' ? distinctPart(mark.words, root.descriptions) : (mark?.words ?? '');
    const own = mark && { full: mark.words, brief };
    const words = mark?.by === 'identity' ? own : withoutIdentity(own);
    return { ...root, words, caption: [root.place, brief].filter(Boolean).join(' · ') };
  });
});
/**
 * Both names of a scope of two, where they are known, differ and have room; otherwise only
 * the number of the roots is certain, and their menu tells which they are.
 */
const scopeNames = computed(() => {
  const names = props.rootPaths.map(({ resources }) => resources.at(-1)?.name ?? '');
  if (props.roots.length !== 2 || names.length !== 2 || names.includes('')) return '';
  const text = names.join(', ');
  return names[0] !== names[1] && text.length <= (compact.value ? 20 : 40) ? text : '';
});
const places = useTemplateRef<HTMLElement>('places');
const bar = useTemplateRef<HTMLElement>('bar');
defineExpose({
  /** Puts the way to an opened card at the top of the screen, with the card below it. */
  bringToTop: () => bar.value?.scrollIntoView({ block: 'start' }),
  /** Where the way starts on the screen; negative when the scroll has taken a part of it off. */
  top: () => bar.value?.getBoundingClientRect().top ?? 0,
  /** The name of what is shown, for a person who has just chosen it. */
  focus: (options?: FocusOptions) =>
    giveFocus(
      places.value?.querySelector<HTMLElement>('[aria-current]') ??
        places.value?.querySelector('button'),
      options,
    ),
  focusTree: (options?: FocusOptions) =>
    giveFocus(bar.value?.querySelector<HTMLElement>('.place-tree'), options),
});
</script>

<template>
  <div ref="bar" class="workspace-path row items-center q-mb-md" :class="{ 'no-wrap': !compact }">
    <!-- Several roots have no single place to open the tree from. -->
    <q-btn
      v-if="navigable && !steps.length"
      class="place-tree"
      flat
      round
      color="primary"
      icon="o_account_tree"
      :aria-label="$t('workspace.tree.browse')"
      @click="emit('navigate')"
    />
    <nav class="col" :aria-label="$t('workspace.path.label')">
      <div v-if="outside" class="row items-center q-gutter-x-sm">
        <q-badge outline color="primary">{{ $t('workspace.search.outside') }}</q-badge>
        <q-btn
          flat
          dense
          no-caps
          color="primary"
          :label="$t('workspace.search.return')"
          @click="emit('return')"
        />
      </div>
      <q-btn
        v-if="scopeApart"
        flat
        dense
        no-caps
        color="primary"
        class="text-break"
        :label="$t('workspace.scope.selected', { name: singleName })"
        @click="emit('start')"
      />
      <ol ref="places" class="row items-center">
        <li v-if="several">
          <q-btn-dropdown
            flat
            dense
            no-caps
            color="primary"
            :label="scopeNames || $t('workspace.scope.roots', roots.length)"
            :toggle-aria-label="
              scopeNames
                ? $t('workspace.scope.selected', { name: scopeNames })
                : $t('workspace.scope.roots', roots.length)
            "
          >
            <q-list>
              <q-item v-if="current" v-close-popup clickable @click="emit('start')">
                <q-item-section>{{ $t('workspace.path.allRoots') }}</q-item-section>
              </q-item>
              <q-item
                v-for="root in rootNames"
                :key="root.id"
                v-close-popup
                :clickable="!!root.target"
                @click="root.target && emit('open', root.target, root.words)"
              >
                <q-item-section>
                  <q-item-label>{{ root.name }}</q-item-label>
                  <q-item-label v-if="root.caption" caption :title="root.description">{{
                    root.caption
                  }}</q-item-label>
                </q-item-section>
              </q-item>
            </q-list>
          </q-btn-dropdown>
          <q-btn
            flat
            round
            icon="o_close"
            :aria-label="$t('workspace.scope.clear')"
            @click="emit('clear')"
          />
        </li>
        <li v-for="step in outer" :key="step.id">
          <q-btn
            v-if="step.go"
            flat
            dense
            no-caps
            color="primary"
            :label="step.name"
            @click="step.go()"
          />
          <span v-else>{{ step.name }}</span>
        </li>
        <li v-if="folded.length">
          <q-btn
            flat
            dense
            no-caps
            color="primary"
            label="…"
            :aria-label="$t('workspace.path.more')"
          >
            <q-menu>
              <q-list>
                <q-item
                  v-for="step in folded"
                  :key="step.id"
                  v-close-popup
                  :clickable="!!step.go"
                  @click="step.go?.()"
                  ><q-item-section>{{ step.name }}</q-item-section></q-item
                >
              </q-list>
            </q-menu>
          </q-btn>
        </li>
        <li v-for="(step, index) in nearest" :key="step.id">
          <q-btn
            v-if="step.go"
            flat
            dense
            no-caps
            color="primary"
            class="text-break"
            :label="step.name"
            @click="step.go()"
          />
          <template v-else-if="index === nearest.length - 1">
            <q-btn
              v-if="navigable"
              class="place-tree"
              flat
              no-caps
              color="primary"
              aria-current="location"
              :aria-label="
                $t('workspace.tree.browseFrom', {
                  place: [step.name, step.words?.own].filter(Boolean).join(', '),
                })
              "
              @click="emit('navigate')"
            >
              <span class="row no-wrap items-center text-left">
                <q-icon name="o_account_tree" size="24px" class="q-mr-sm" />
                <span class="col">
                  <strong class="text-break">{{ step.name }}</strong>
                  <small v-if="step.words" class="place-words" :title="step.words.full"
                    >&nbsp;· {{ step.words.brief }}</small
                  >
                </span>
              </span>
            </q-btn>
            <strong v-else tabindex="-1" aria-current="location" class="text-break">{{
              step.name
            }}</strong>
          </template>
          <span v-else class="text-break">{{ step.name }}</span>
          <small
            v-if="step.words && !(navigable && index === nearest.length - 1)"
            class="place-words"
            :title="step.words.full"
            >&nbsp;· {{ step.words.brief }}</small
          >
        </li>
      </ol>
    </nav>
    <q-btn
      v-if="openable"
      flat
      rounded
      no-caps
      no-wrap
      color="primary"
      :label="$t('workspace.path.open')"
      @click="emit('open', openable)"
    />
    <!-- Below the way on a narrow screen: beside it there is no room for the name. -->
    <div
      v-if="contents"
      class="place-contents row no-wrap"
      :class="{ 'col-12 order-last': compact }"
    >
      <q-btn-dropdown
        v-if="holder"
        split
        flat
        rounded
        no-caps
        no-wrap
        color="primary"
        :title="$t('workspace.path.contents', { name: holder.name })"
        :toggle-aria-label="$t('workspace.path.moreContents')"
        @click="holder.go()"
      >
        <template #label>
          <span class="ellipsis">{{ $t('workspace.path.contents', { name: holder.name }) }}</span>
        </template>
        <q-list>
          <q-item v-close-popup clickable @click="emit('contents')">
            <q-item-section>{{ ownContents }}</q-item-section>
          </q-item>
        </q-list>
      </q-btn-dropdown>
      <q-btn
        v-else
        flat
        rounded
        no-caps
        no-wrap
        color="primary"
        :title="ownContents"
        @click="emit('contents')"
        ><span class="ellipsis">{{ ownContents }}</span></q-btn
      >
    </div>
    <q-btn
      v-if="single"
      flat
      round
      icon="o_close"
      :aria-label="$t('workspace.scope.clear')"
      @click="emit('clear')"
    />
  </div>
</template>
