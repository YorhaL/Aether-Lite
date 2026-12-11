<template>
  <section
    class="min-w-0"
    :aria-label="t('ui.providerSchedulingWorkspace')"
  >
    <div
      class="grid min-w-0 items-start transition-[grid-template-columns,gap] duration-200 ease-out motion-reduce:transition-none"
      :class="panelCollapsed ? 'gap-0 xl:grid-cols-[0px_minmax(0,1fr)]' : 'gap-4 xl:grid-cols-[296px_minmax(0,1fr)] 2xl:grid-cols-[340px_minmax(0,1fr)]'"
    >
      <Transition
        name="policy-panel"
        @before-enter="setPanelHeight($event, true)"
        @enter="setPanelHeight($event, false)"
        @before-leave="setPanelHeight($event, false)"
        @leave="setPanelHeight($event, true)"
        @after-enter="clearPanelHeight"
        @after-leave="clearPanelHeight"
        @enter-cancelled="clearPanelHeight"
        @leave-cancelled="clearPanelHeight"
      >
        <aside
          v-show="!panelCollapsed"
          id="provider-policy-editor"
          class="flex min-w-0 flex-col gap-3"
          :aria-label="t('ui.policyGroupSettings')"
          :inert="panelCollapsed"
        >
          <Card
            class="flex min-w-0 flex-col overflow-hidden"
            :aria-label="t('ui.policyGroupsAndSchedulingConfiguration')"
          >
            <div class="flex shrink-0 items-center justify-between gap-2 border-b border-border/50 px-3 py-3 sm:py-3.5">
              <h3 class="sr-only">
                {{ t('ui.policyGroups') }}
              </h3>
              <Select
                :model-value="selectedValue"
                :disabled="busy"
                @update:model-value="openGroup"
              >
                <SelectTrigger
                  class="h-8 min-w-0 flex-1 px-3 text-sm"
                  :title="draft?.name || t('ui.selectPolicyGroup')"
                  :aria-label="t('ui.currentSchedulingPolicy')"
                >
                  <span class="min-w-0 truncate">
                    <SelectValue :placeholder="loading ? t('ui.loadingGroups') : t('ui.selectPolicyGroup')" />
                  </span>
                </SelectTrigger>
                <SelectContent>
                  <SelectItem
                    v-if="isNewDraft"
                    value="new"
                  >
                    {{ t('ui.createPolicy') }}
                  </SelectItem>
                  <SelectItem
                    v-for="group in groups"
                    :key="group.id"
                    :value="group.id"
                  >
                    {{ group.name }}{{ group.is_system_default ? " " + t('ui.defaulte99c9aa') : '' }}{{ !group.enabled ? " " + t('ui.disabled9868d7d') : '' }}
                  </SelectItem>
                </SelectContent>
              </Select>
              <div class="flex shrink-0 items-center gap-0.5">
                <template
                  v-for="action in headerActions"
                  :key="action.label"
                >
                  <Button
                    v-if="action.visible"
                    variant="ghost"
                    size="icon"
                    class="h-8 w-8"
                    :class="action.class"
                    :disabled="action.disabled"
                    :title="action.title"
                    :aria-label="action.label"
                    :aria-pressed="action.pressed"
                    :aria-busy="action.busy"
                    @click="action.run"
                  >
                    <component
                      :is="action.icon"
                      class="h-3.5 w-3.5"
                      :class="action.iconClass"
                    />
                  </Button>
                </template>
              </div>
            </div>
            <div
              v-if="draft"
              class="flex-1"
            >
              <div
                ref="groupMetadata"
                class="min-w-0 space-y-2 border-b border-border/50 p-3"
                :aria-label="t('ui.groupInformation')"
                :inert="busy"
              >
                <div class="flex min-w-0 items-center gap-2">
                  <Input
                    v-model="draft.name"
                    size="sm"
                    class="min-w-0 flex-1"
                    :aria-label="t('ui.policyName')"
                    :placeholder="t('ui.groupName')"
                    :disabled="busy"
                  />
                  <label class="flex shrink-0 items-center gap-1 text-xs">
                    <span>{{ t('ui.enablef4f0ead') }}</span>
                    <Switch
                      v-model="draft.enabled"
                      :disabled="busy"
                      :aria-label="t('ui.enablePolicy')"
                    />
                  </label>
                </div>
                <label class="flex w-full min-w-0 items-center justify-between gap-2 pt-0.5 text-xs text-muted-foreground">
                  <span>{{ t('ui.visibleToUsers') }}</span>
                  <Switch
                    v-model="draft.config_json.user_visible"
                    :disabled="busy"
                    :aria-label="t('ui.visibleToUsers')"
                  />
                </label>
              </div>
              <RoutingSchedulingPolicyEditor
                :key="draftGeneration"
                ref="schedulingEditor"
                :config="draft.config_json"
                :initial-selection="initialSelection ?? undefined"
                :global-models="globalModels"
                :loading-models="loadingGlobalModels"
                :models-error="globalModelsError"
                :disabled="busy"
                :aria-busy="saving"
                class="p-3"
                :aria-label="t('ui.policySchedulingConfiguration')"
                @update:config="updateDraftConfig"
                @validity-change="schedulingValid = $event"
                @selection-change="activePolicy = $event"
                @reload-models="loadGlobalModels()"
              />
              <section
                v-for="section in sections"
                :key="section.key"
                class="min-w-0 border-t border-border/50"
                :inert="busy"
              >
                <button
                  type="button"
                  class="flex w-full items-center justify-between gap-3 px-3 py-3 text-left"
                  :aria-expanded="openSections[section.key]"
                  :aria-label="section.title"
                  @click="openSections[section.key] = !openSections[section.key]"
                >
                  <span class="text-sm font-medium">{{ section.title }}</span>
                  <ChevronRight
                    class="h-4 w-4 shrink-0 text-muted-foreground transition-transform"
                    :class="{ 'rotate-90': openSections[section.key] }"
                  />
                </button>
                <div
                  v-show="openSections[section.key]"
                  class="min-w-0 px-3 pb-3"
                >
                  <div
                    v-if="section.key === 'advanced'"
                    class="min-w-0 space-y-2"
                  >
                    <h3 class="text-sm font-medium">
                      {{ t('ui.systemConfiguration') }}
                    </h3>
                    <div
                      v-for="toggle in executionToggles"
                      :key="toggle.field"
                      class="flex min-h-10 min-w-0 items-center justify-between gap-2 rounded-md border border-border/60 px-2 py-2 text-xs"
                      :data-testid="toggle.testId"
                    >
                      <div class="flex min-w-0 items-center gap-1.5">
                        <span class="font-medium">{{ toggle.label }}</span>
                        <HelpHint
                          portal
                          :label="toggle.label"
                          :text="toggle.help"
                        />
                      </div>
                      <Switch
                        :model-value="draft.config_json.default_policy[toggle.field]"
                        :disabled="saving"
                        :aria-label="toggle.label"
                        @update:model-value="patchDefaultPolicy({ [toggle.field]: $event })"
                      />
                    </div>
                  </div>
                  <RoutingFailoverPolicyEditor
                    v-else
                    :key="draftGeneration"
                    ref="failoverEditor"
                    :model-value="draft.config_json.default_policy"
                    :disabled="saving"
                    @update:model-value="patchDefaultPolicy(normalizeRoutingFailoverPolicy($event))"
                    @pending-change="failoverPending = $event"
                  >
                    <template #limits-extra>
                      <label
                        class="min-w-0 space-y-1.5 text-xs"
                        data-testid="sticky-key-attempts"
                      >
                        <span>{{ t('ui.errorRetryCount') }}</span>
                        <Input
                          :model-value="invalidStickyKeyInput ?? draft.config_json.default_policy.sticky_key_attempts"
                          type="number"
                          min="0"
                          :max="MAX_STICKY_KEY_ATTEMPTS"
                          :aria-invalid="invalidStickyKeyInput !== null"
                          :aria-describedby="invalidStickyKeyInput !== null ? 'sticky-key-attempts-error' : undefined"
                          :disabled="saving"
                          :aria-label="t('ui.errorRetryCount')"
                          @update:model-value="updateStickyKeyAttempts"
                        />
                        <span
                          v-if="invalidStickyKeyInput !== null"
                          id="sticky-key-attempts-error"
                          class="text-destructive"
                          role="alert"
                        >
                          {{ t('ui.invalidStickyKeyAttempts') }}
                        </span>
                      </label>
                    </template>
                  </RoutingFailoverPolicyEditor>
                </div>
              </section>
              <div
                v-if="saveConflict"
                role="alert"
                class="m-3 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-amber-500/30 bg-amber-500/5 p-3 text-sm"
              >
                <span>{{ t('ui.theGroupWasUpdatedByAnotherOperationYourChangesHave') }}</span>
                <Button
                  variant="outline"
                  size="sm"
                  :disabled="busy"
                  :aria-label="t('ui.reloadGroup')"
                  @click="reloadCurrentGroup"
                >
                  {{ t('ui.reloadGroup') }}
                </Button>
              </div>
            </div>
            <div
              v-else
              class="p-8 text-center"
            >
              <p class="text-sm text-muted-foreground">
                {{ loading ? t('ui.loadingRoutingPolicies') : loadingError ?? (groups.length ? t('ui.routingPolicyNotFound') : t('providers.migration.noSchedulingPoliciesYetf0577d')) }}
              </p>
              <Button
                v-if="!loading"
                variant="outline"
                class="mt-4"
                @click="loadingError ? refreshGroups() : openGroup(groups.length ? defaultGroupId : 'new')"
              >
                {{ loadingError ? t('ui.reload') : groups.length ? t('ui.openDefaultGroup') : t('ui.createPolicyGroup') }}
              </Button>
            </div>
          </Card>
        </aside>
      </Transition>
      <div
        class="min-w-0 xl:col-start-2"
        :aria-label="t('ui.providerDirectory')"
      >
        <slot
          :panel-collapsed="panelCollapsed"
          :toggle-panel="() => { panelCollapsed = !panelCollapsed }"
        />
      </div>
    </div>
    <AlertDialog
      v-model="deleteDialogOpen"
      type="destructive"
      :title="t('ui.deleteRoutingPolicy')"
      :description="t('ui.deleteSchedulingPolicyValueThisCannotBeUndone', { name: draft?.name ?? '' })"
      :confirm-text="t('ui.delete')"
      :loading="deleting"
      @confirm="confirmDeleteDraft"
    />
  </section>
</template>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { useLocalStorage } from '@vueuse/core'
import { onBeforeRouteLeave, onBeforeRouteUpdate, useRoute, useRouter, type RouteLocationNormalized } from 'vue-router'
import { ChevronRight, Plus, Save, Star, Trash2 } from 'lucide-vue-next'
import { Button, Card, Input, Select, SelectContent, SelectItem, SelectTrigger, SelectValue, Switch } from '@/components/ui'
import { AlertDialog } from '@/components/common'
import HelpHint from '@/components/common/HelpHint.vue'
import {
  createEmptyRoutingGroupConfig,
  MAX_STICKY_KEY_ATTEMPTS,
  normalizeRoutingFailoverPolicy,
  parseStickyKeyAttempts,
  validateRoutingFailoverPolicy,
  type RoutingDefaultPolicy,
  type RoutingGroupConfig,
  type RoutingModelPolicy,
  type RoutingPriorityMode,
  type RoutingSchedulingMode,
} from '@/features/routing/utils/routingPolicy'
import RoutingFailoverPolicyEditor from '@/features/routing/components/RoutingFailoverPolicyEditor.vue'
import RoutingSchedulingPolicyEditor, { type SchedulingSelection } from '@/features/routing/components/RoutingSchedulingPolicyEditor.vue'
import { normalizeProviderSchedulingConfig } from '@/features/routing/utils/schedulingPolicies'
import { createRoutingGroup, deleteRoutingGroup, listRoutingGroups, updateRoutingGroup, type RoutingGroupRecord } from '@/api/routing-profiles'
import { getGlobalModels, type GlobalModelResponse } from '@/api/global-models'
import { useToast } from '@/composables/useToast'
import { useConfirm } from '@/composables/useConfirm'
import { useI18n } from '@/i18n'
import { parseApiError } from '@/utils/errorParser'
import { log } from '@/utils/logger'

const emit = defineEmits<{
  saved: []
  'context-change': [context: { groupId: string | null; groupName: string; config: RoutingGroupConfig | null; busy: boolean; activePolicy: SchedulingSelection | null; providerModelIds: string[] | undefined; priorityMode: RoutingPriorityMode; schedulingMode: RoutingSchedulingMode }]
}>()

interface RoutingGroupDraft {
  id?: string
  version: number
  name: string
  enabled: boolean
  is_system_default: boolean
  config_json: RoutingGroupConfig
}

const { t } = useI18n()
const { success, error: showError } = useToast()
const { confirm } = useConfirm()
const route = useRoute()
const router = useRouter()

const groups = ref<RoutingGroupRecord[]>([])
const draft = ref<RoutingGroupDraft | null>(null)
const savedSnapshot = ref<string | null>(null)
const activePolicy = ref<SchedulingSelection | null>(null)
const initialSelection = ref<Pick<SchedulingSelection, 'id' | 'scope' | 'modelNames'> | null>(null)
const schedulingEditor = ref<{ updateSelectedPolicy: (policy: RoutingModelPolicy) => void } | null>(null)
/** Template refs inside v-for are collected into arrays; there is at most one failover editor. */
const failoverEditor = ref<Array<{ commitJsonDrafts: () => boolean }>>([])
const groupMetadata = ref<HTMLElement | null>(null)
const failoverPending = ref(false)
const schedulingValid = ref(true)
const invalidStickyKeyInput = ref<string | null>(null)
const draftGeneration = ref(0)
const globalModels = ref<GlobalModelResponse[]>([])
const loadingGlobalModels = ref(false)
const globalModelsError = ref<string | null>(null)
const loading = ref(true)
const loadingError = ref<string | null>(null)
const saving = ref(false)
const saveConflict = ref(false)
const deleting = ref(false)
const deleteDialogOpen = ref(false)
const panelCollapsed = useLocalStorage('aether-provider-policy-collapsed', false)
const openSections = reactive({ advanced: false, failover: false })
let internalNavigation = false
let discardConfirmation: Promise<boolean> | null = null

const busy = computed(() => loading.value || saving.value || deleting.value)
const defaultGroupId = computed(() => groups.value.find(group => group.is_system_default)?.id ?? groups.value[0]?.id ?? null)
const isNewDraft = computed(() => draft.value != null && !draft.value.id)
const selectedValue = computed(() => isNewDraft.value ? 'new' : draft.value?.id ?? '')
const providerModelIds = computed(() => activePolicy.value?.scope === 'selected'
  ? globalModels.value.filter(model => activePolicy.value?.modelNames.includes(model.name)).map(model => model.id)
  : undefined)
const draftDirty = computed(() => draft.value != null
  && (invalidStickyKeyInput.value !== null || failoverPending.value || savedSnapshot.value !== snapshot(draft.value)))
const canSave = computed(() => Boolean(draft.value) && !busy.value && draftDirty.value && schedulingValid.value && invalidStickyKeyInput.value === null)

const sections = [
  { key: 'advanced' as const, get title() { return t('ui.advancedSettings') } },
  { key: 'failover' as const, get title() { return t('ui.failover') } },
]
const executionToggles = [
  { field: 'cyber_continue_failover' as const, testId: 'cyber-continue-failover', get label() { return t('ui.failOverOnCyberErrors') }, get help() { return t('ui.continueFailoverIfACyberPolicyErrorOccursBeforeThe') } },
  { field: 'enable_cf_heartbeat' as const, testId: 'cf-heartbeat', get label() { return t('ui.cfKeepalive') }, get help() { return t('ui.forSynchronousImageGenerationAndStandardNonStreamingTextFailures') } },
  { field: 'cancel_on_client_disconnect' as const, testId: 'cancel-on-client-disconnect', get label() { return t('ui.abortImmediatelyOnClientCancellation') }, get help() { return t('ui.offByDefaultAfterClientCancellationOrDisconnectionTheServer') } },
]
const headerActions = computed(() => {
  const current = draft.value
  return [
    { icon: Plus, label: t('ui.createPolicy'), title: t('ui.createGroup'), visible: true, disabled: busy.value || isNewDraft.value, run: () => openGroup('new') },
    { icon: Trash2, label: t('ui.deletePolicy'), title: t('ui.deletePolicyGroup'), visible: Boolean(current?.id), disabled: busy.value, class: 'text-muted-foreground hover:text-destructive', run: () => { deleteDialogOpen.value = true } },
    {
      icon: Star,
      label: t('ui.setAsSystemDefault'),
      title: current?.is_system_default ? t('ui.removeAsSystemDefaultTakesEffectAfterSaving') : t('ui.setAsSystemDefaultTakesEffectAfterSaving'),
      visible: Boolean(current),
      disabled: busy.value,
      class: { 'text-primary': current?.is_system_default },
      iconClass: { 'fill-current': current?.is_system_default },
      pressed: current?.is_system_default,
      run: () => { if (current) current.is_system_default = !current.is_system_default },
    },
    {
      icon: Save,
      label: t('ui.saveScheduling'),
      title: saving.value ? t('ui.saving6bdb443') : !schedulingValid.value ? t('ui.selectTheApplicableModelsFirst') : draftDirty.value ? t('ui.saveChanges') : t('ui.saved1bd91a7'),
      visible: Boolean(current),
      disabled: !canSave.value,
      class: { 'text-primary': draftDirty.value },
      iconClass: { 'animate-pulse': saving.value },
      busy: saving.value,
      run: saveDraft,
    },
  ]
})

function setPanelHeight(element: Element, collapsed: boolean): void {
  if (window.matchMedia('(min-width: 1280px)').matches) return
  const panel = element as HTMLElement
  panel.style.height = collapsed ? '0px' : `${panel.scrollHeight}px`
}

function clearPanelHeight(element: Element): void {
  (element as HTMLElement).style.height = ''
}

const queryGroup = (value: unknown): string | null => {
  const first = Array.isArray(value) ? value[0] : value
  return typeof first === 'string' ? first : null
}
const cloneConfig = (config: RoutingGroupConfig) => normalizeProviderSchedulingConfig(JSON.parse(JSON.stringify(config)) as Partial<RoutingGroupConfig>)
const snapshot = (value: RoutingGroupDraft) => JSON.stringify({ name: value.name.trim(), enabled: value.enabled, is_system_default: value.is_system_default, config_json: cloneConfig(value.config_json) })
const normalizeRecord = (group: RoutingGroupRecord): RoutingGroupRecord => ({
  ...group,
  sort_order: Number.isFinite(group.sort_order) ? group.sort_order : 0,
  config_json: normalizeProviderSchedulingConfig(group.config_json),
})
const sortGroups = (items: RoutingGroupRecord[]) => [...items].sort((left, right) => Number(right.enabled) - Number(left.enabled)
  || left.sort_order - right.sort_order || left.name.localeCompare(right.name) || left.id.localeCompare(right.id))

/** Replaces the draft (or clears it) and remounts the editors so their local drafts are discarded. */
function setDraft(next: RoutingGroupDraft | null, selection: SchedulingSelection | null = null): void {
  invalidStickyKeyInput.value = null
  activePolicy.value = null
  initialSelection.value = selection && { id: selection.id, scope: selection.scope, modelNames: [...selection.modelNames] }
  saveConflict.value = false
  draftGeneration.value += 1
  failoverPending.value = false
  schedulingValid.value = true
  deleteDialogOpen.value = false
  draft.value = next
  savedSnapshot.value = next?.id ? snapshot(next) : null
}

function selectGroup(group: RoutingGroupRecord, preserveSelection = false): void {
  const { id, version, name, enabled, is_system_default } = group
  setDraft({ id, version, name, enabled, is_system_default, config_json: cloneConfig(group.config_json) }, preserveSelection ? activePolicy.value : null)
}

async function revealGroupName(): Promise<void> {
  panelCollapsed.value = false
  await nextTick()
  groupMetadata.value?.scrollIntoView?.({ block: 'nearest' })
  groupMetadata.value?.querySelector<HTMLInputElement>(`[aria-label="${t('ui.policyName')}"]`)?.focus()
}

function syncRouteState(): void {
  if (loading.value) return
  const target = queryGroup(route.query.group)
  if (target === 'new') {
    if (!isNewDraft.value) {
      setDraft({ version: 0, name: '', enabled: true, is_system_default: groups.value.length === 0, config_json: createEmptyRoutingGroupConfig() })
      void revealGroupName()
    }
    return
  }
  const group = groups.value.find(item => item.id === (target ?? defaultGroupId.value))
  if (!group) setDraft(null)
  else if (draft.value?.id !== group.id) selectGroup(group)
}

/** Group switches go through the route so the leave/update guards can protect unsaved edits. */
function openGroup(groupId: string | null): void {
  if (busy.value || (groupId === 'new' && isNewDraft.value)) return
  void router.push({ name: 'ProviderManagement', query: { ...route.query, view: undefined, group: groupId ?? undefined } })
}

async function replaceRoute(groupId: string | null | undefined): Promise<void> {
  internalNavigation = true
  try {
    await router.replace({ name: 'ProviderManagement', query: { ...route.query, view: undefined, group: groupId ?? undefined } })
  } finally {
    internalNavigation = false
  }
}

async function guardNavigation(to: RouteLocationNormalized): Promise<boolean> {
  if (internalNavigation) return true
  if (to.name === 'ProviderManagement' && (queryGroup(to.query.group) ?? defaultGroupId.value) === selectedValue.value) return true
  if (busy.value) {
    showError(t('providers.migration.savingSchedulingSettingsWaitBefore6c38e9'))
    return false
  }
  if (!draftDirty.value) return true
  discardConfirmation ??= confirm({ title: t('providers.migration.unsavedSchedulingChangesb7663a'), message: t('providers.migration.leavingWillDiscardUnsavedChanges2eb7b5'), confirmText: t('providers.migration.discardChangesAndLeavec77a61'), cancelText: t('providers.migration.continueEditing3a481b'), variant: 'warning' })
    .finally(() => { discardConfirmation = null })
  return discardConfirmation
}

onBeforeRouteUpdate(guardNavigation)
onBeforeRouteLeave(guardNavigation)

function preventUnload(event: BeforeUnloadEvent): void {
  if (!draftDirty.value && !busy.value) return
  event.preventDefault()
  event.returnValue = ''
}

function updateDraftConfig(value: RoutingGroupConfig): void {
  if (draft.value) draft.value.config_json = normalizeProviderSchedulingConfig(value)
}

function patchDefaultPolicy(patch: Partial<RoutingDefaultPolicy>): void {
  if (draft.value) updateDraftConfig({ ...draft.value.config_json, default_policy: { ...draft.value.config_json.default_policy, ...patch } })
}

function updatePriorityPolicy(policy: RoutingModelPolicy): void {
  if (!busy.value) schedulingEditor.value?.updateSelectedPolicy(policy)
}

function updateStickyKeyAttempts(value: string | number): void {
  const parsed = parseStickyKeyAttempts(value)
  invalidStickyKeyInput.value = parsed === null ? String(value) : null
  if (parsed !== null) patchDefaultPolicy({ sticky_key_attempts: parsed })
}

async function refreshGroups(): Promise<void> {
  const hadDraft = Boolean(draft.value)
  loading.value = true
  loadingError.value = null
  try {
    groups.value = sortGroups((await listRoutingGroups()).items.map(normalizeRecord))
  } catch (err) {
    loadingError.value = parseApiError(err, t('providers.migration.failedToLoadSchedulingPolicy9cfb4b'))
    showError(loadingError.value)
    log.error('加载调度策略失败:', err)
  } finally {
    loading.value = false
    if (!hadDraft) syncRouteState()
  }
}

async function reloadCurrentGroup(): Promise<void> {
  if (busy.value || !draft.value?.id) return
  if (draftDirty.value && !await confirm({ title: t('providers.migration.reloadTheLatestGroup6a36ee'), message: t('providers.migration.reloadingWillDiscardYourUnsaved6b357f'), confirmText: t('providers.migration.discardChangesAndReload49bf36'), cancelText: t('providers.migration.keepChanges3d1dcc'), variant: 'warning' })) return
  const groupId = draft.value.id
  await refreshGroups()
  if (loadingError.value) return
  const group = groups.value.find(item => item.id === groupId)
  if (group) selectGroup(group)
  else { setDraft(null); syncRouteState() }
}

async function loadGlobalModels(cacheTtlMs = 0): Promise<void> {
  loadingGlobalModels.value = true
  globalModelsError.value = null
  try {
    globalModels.value = (await getGlobalModels({ limit: 1000, is_active: true }, { cacheTtlMs })).models ?? []
  } catch (err) {
    globalModels.value = []
    globalModelsError.value = parseApiError(err, t('ui.failedToLoadGlobalModels'))
    log.error('加载全局模型失败:', err)
  } finally {
    loadingGlobalModels.value = false
  }
}

/** Validates locally first, revealing the offending section; returns whether the saved state equals the draft. */
async function saveDraft(): Promise<boolean> {
  const current = draft.value
  if (!current || busy.value) return false
  const name = current.name.trim()
  if (!name) {
    await revealGroupName()
    showError(t('providers.migration.policyNameCannotBeEmpty384f05'))
    return false
  }
  // The failover editor shows its own JSON errors; only policy-level problems need a toast.
  const committed = failoverEditor.value[0]?.commitJsonDrafts() ?? true
  const failoverError = committed
    ? validateRoutingFailoverPolicy(current.config_json.default_policy) ?? (invalidStickyKeyInput.value !== null ? t('ui.invalidStickyKeyAttempts') : null)
    : null
  if (!committed || failoverError || !schedulingValid.value) {
    panelCollapsed.value = false
    if (!committed || failoverError) openSections.failover = true
    if (committed) showError(failoverError ?? t('providers.migration.selectApplicableModelsForEverycdf617'))
    return false
  }
  const targetId = current.id
  const generation = draftGeneration.value
  const submitted = snapshot(current)
  const config = cloneConfig(current.config_json)
  const savedGroup = groups.value.find(group => group.id === targetId)
  const payload = {
    name,
    enabled: current.enabled,
    is_system_default: current.is_system_default,
    ...(!savedGroup || JSON.stringify(config) !== JSON.stringify(savedGroup.config_json) ? { config_json: config } : {}),
  }
  saving.value = true
  try {
    const saved = normalizeRecord(targetId
      ? await updateRoutingGroup(targetId, { ...payload, expected_version: current.version })
      : await createRoutingGroup({ ...payload, sort_order: groups.value.length }))
    const unchanged = draftGeneration.value === generation && draft.value != null && draft.value.id === targetId && snapshot(draft.value) === submitted
    groups.value = sortGroups([...groups.value.filter(group => group.id !== saved.id)
      .map(group => saved.is_system_default ? { ...group, is_system_default: false } : group), saved])
    if (unchanged) selectGroup(saved, true)
    if (!targetId) {
      // Retain any newer edits while attaching the server ID, so retries update the created group.
      if (!unchanged && draft.value && draftGeneration.value === generation && !draft.value.id) {
        Object.assign(draft.value, { id: saved.id, version: saved.version })
        savedSnapshot.value = snapshot({ ...saved, config_json: cloneConfig(saved.config_json) })
      }
      await replaceRoute(saved.id)
    }
    success(targetId ? t('ui.routingPolicySaved') : t('providers.migration.policyGroupCreatedde1b43'))
    emit('saved')
    return unchanged
  } catch (err) {
    panelCollapsed.value = false
    saveConflict.value = Boolean(targetId) && (err as { response?: { status?: number } })?.response?.status === 409
    showError(saveConflict.value ? t('providers.migration.thisGroupWasUpdatedElsewherea29490') : parseApiError(err, targetId ? t('providers.migration.failedToSaveSchedulingPolicyd47258') : t('providers.migration.failedToCreatePolicyGroup58a204')))
    log.error('保存调度策略失败:', err)
    return false
  } finally {
    saving.value = false
  }
}

async function ensureSaved(): Promise<boolean> {
  if (busy.value || !draft.value) return false
  if (!draftDirty.value) return true
  return await confirm({ title: t('providers.migration.saveTheCurrentGroupFirstf30a4f'), message: t('providers.migration.thisGroupHasUnsavedChangesa09432'), confirmText: t('providers.migration.saveAndContinue4e2605'), cancelText: t('providers.migration.continueEditing3a481b'), variant: 'question' })
    && saveDraft()
}

async function confirmDeleteDraft(): Promise<void> {
  if (!draft.value?.id || busy.value) return
  const targetId = draft.value.id
  deleting.value = true
  try {
    await deleteRoutingGroup(targetId)
    groups.value = groups.value.filter(group => group.id !== targetId)
    setDraft(null)
    await replaceRoute(defaultGroupId.value)
    syncRouteState()
    success(t('ui.routingPolicyDeleted'))
    emit('saved')
  } catch (err) {
    showError(parseApiError(err, t('providers.migration.failedToDeleteSchedulingPolicyba98ea')))
    log.error('删除调度策略失败:', err)
  } finally {
    deleting.value = false
  }
}

onMounted(() => {
  void refreshGroups()
  void loadGlobalModels(60_000)
  window.addEventListener('beforeunload', preventUnload)
})
onBeforeUnmount(() => window.removeEventListener('beforeunload', preventUnload))
watch(() => [route.name, route.query.group], syncRouteState)
watch(() => [draft.value, busy.value, activePolicy.value, providerModelIds.value], () => emit('context-change', {
  groupId: draft.value?.id ?? null,
  groupName: draft.value?.name ?? '',
  config: draft.value?.config_json ?? null,
  busy: busy.value,
  activePolicy: activePolicy.value,
  providerModelIds: providerModelIds.value,
  priorityMode: 'provider',
  schedulingMode: activePolicy.value?.schedulingMode ?? draft.value?.config_json.default_policy.scheduling_mode ?? 'cache_affinity',
}), { deep: true, immediate: true })
defineExpose({ updateDraftConfig, updatePriorityPolicy, refreshGroups, ensureSaved })
</script>

<style scoped>
.policy-panel-enter-active,
.policy-panel-leave-active {
  overflow: hidden;
  transition: height 200ms ease-out, opacity 200ms ease-out, transform 200ms ease-out;
}

.policy-panel-enter-from,
.policy-panel-leave-to {
  opacity: 0;
  transform: translateX(-8px);
}

@media (prefers-reduced-motion: reduce) {
  .policy-panel-enter-active,
  .policy-panel-leave-active {
    transition: none;
  }
}
</style>
