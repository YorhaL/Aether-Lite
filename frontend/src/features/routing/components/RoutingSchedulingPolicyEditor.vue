<template>
  <section class="space-y-2">
    <div class="grid min-w-0 items-end gap-3">
      <div class="min-w-0 space-y-1.5">
        <span class="flex h-6 items-center text-xs font-medium text-muted-foreground">{{ t('ui.modelConfiguration') }}</span>
        <div
          role="group"
          :aria-label="t('ui.schedulingScope')"
          class="scheduling-switch grid-cols-2"
        >
          <button
            v-for="mode in scopeModes"
            :key="mode.value"
            type="button"
            class="scheduling-switch__option"
            :aria-label="mode.label"
            :aria-pressed="scopeMode === mode.value"
            :disabled="disabled"
            @click="setScopeMode(mode.value)"
          >
            {{ mode.value === 'all' ? t('ui.globalConfiguration') : mode.label }}
          </button>
        </div>
      </div>
    </div>

    <fieldset
      :disabled="disabled"
      :inert="disabled"
      class="min-w-0 space-y-2 border-t border-border/50 pt-2"
    >
      <div
        role="group"
        :aria-label="t('ui.modelSchedulingConfiguration')"
        :class="{ 'divide-y divide-border/60 border-b border-border/60': scopeMode === 'selected' }"
      >
        <section
          v-for="(entry, index) in entries"
          :key="entry.id"
          class="min-w-0"
          :aria-label="t('ui.schedulingConfigurationValue', { value: index + 1 })"
        >
          <div
            v-if="scopeMode === 'selected'"
            class="flex min-w-0 items-center"
          >
            <button
              type="button"
              class="flex min-h-10 min-w-0 flex-1 items-center gap-2 rounded-md px-1 text-left text-xs hover:bg-muted/40 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring disabled:opacity-50"
              :class="selectedEntryId === entry.id ? 'text-primary' : 'text-foreground'"
              :aria-label="t('ui.selectSchedulingConfigurationValue', { value: index + 1 })"
              :aria-pressed="selectedEntryId === entry.id"
              :aria-expanded="expandedId === entry.id"
              :disabled="disabled"
              @click="toggleEntry(entry.id)"
            >
              <ChevronRight
                class="h-3.5 w-3.5 shrink-0 transition-transform"
                :class="{ 'rotate-90': expandedId === entry.id }"
              />
              <span
                class="min-w-0 flex-1 truncate font-medium"
                :title="entry.scope === 'selected' ? entry.models.join('、') : t('ui.defaultConfiguration')"
              >{{ scopeSummary(entry) }}</span>
              <span class="shrink-0 text-muted-foreground">{{ schedulingModes.find(mode => mode.value === entry.schedulingMode)?.label ?? entry.schedulingMode }}</span>
            </button>
            <RoutingModelSelectionPopover
              v-if="entry.scope === 'selected'"
              :open="editingModelsId === entry.id"
              :model-value="entry.models"
              :models="globalModels"
              :assigned-models="otherModelOwners(entry.id)"
              :loading="loadingModels"
              :error="modelsError"
              :disabled="disabled"
              @update:open="open => setModelEditorOpen(entry.id, open)"
              @update:model-value="models => updateEntry(entry.id, { models })"
              @reload="emit('reload-models')"
            />
            <Button
              v-if="entries.length > 1"
              type="button"
              variant="ghost"
              size="icon"
              class="mr-0.5 h-7 w-7 shrink-0 text-muted-foreground hover:text-destructive"
              :aria-label="t('ui.deleteSchedulingConfigurationValue', { value: index + 1 })"
              :disabled="disabled"
              @click="removeEntry(entry.id)"
            >
              <Trash2 class="h-3.5 w-3.5" />
            </Button>
          </div>
          <template v-if="scopeMode === 'all' || (selectedEntryId === entry.id && expandedId === entry.id)">
            <div
              v-if="scopeMode === 'selected'"
              role="region"
              :aria-label="t('ui.applicableModelsForThisConfiguration')"
              class="min-w-0 px-1 pb-2"
            >
              <span
                v-if="entry.scope === 'selected'"
                class="mb-1.5 block text-xs font-medium text-muted-foreground"
              >{{ t('ui.applicableModels') }}</span>
              <div
                v-if="entry.models.length"
                class="flex min-w-0 flex-wrap gap-1.5 py-1"
                :aria-label="t('ui.configuredModels')"
              >
                <span
                  v-for="name in entry.models"
                  :key="name"
                  class="max-w-full break-words rounded-md bg-muted/70 px-2 py-1 text-xs text-foreground [overflow-wrap:anywhere]"
                  :title="name"
                >{{ displayName(name) }}</span>
              </div>
              <p
                v-else
                class="py-2 text-xs leading-5 text-muted-foreground"
              >
                {{ entry.scope === 'selected' ? t('ui.selectApplicableModels1fcd022') : t('ui.thisDefaultConfigurationAppliesToModelsWithoutASeparateConfiguration') }}
              </p>
            </div>
            <div
              class="min-w-0 space-y-1.5"
              :class="{ 'px-1 pb-3 pt-1': scopeMode === 'selected' }"
            >
              <div class="flex h-6 items-center gap-1 text-xs font-medium text-muted-foreground">
                <span>{{ t('nav.routing') }}</span>
                <HelpHint
                  :label="t('nav.routing')"
                  :text="t(modeDescriptions[selectedEntry?.schedulingMode ?? 'cache_affinity'])"
                  portal
                />
              </div>
              <div
                role="group"
                :aria-label="t('nav.routing')"
                class="scheduling-switch grid-cols-3"
              >
                <button
                  v-for="mode in schedulingModes"
                  :key="mode.value"
                  type="button"
                  class="scheduling-switch__option"
                  :aria-pressed="entry.schedulingMode === mode.value"
                  :disabled="disabled"
                  @click="updateEntry(entry.id, { schedulingMode: mode.value })"
                >
                  {{ mode.label }}
                </button>
              </div>
            </div>
          </template>
        </section>
      </div>
      <Button
        v-if="scopeMode === 'selected'"
        type="button"
        variant="ghost"
        size="sm"
        class="h-8 w-full gap-1 px-2 text-xs"
        :disabled="!canAddEntry"
        :title="addEntryHint"
        :aria-label="t('ui.addSchedulingConfiguration')"
        @click="addEntry"
      >
        <Plus class="h-3.5 w-3.5" /> {{ t('ui.addConfiguration') }}
      </Button>
    </fieldset>
    <p
      v-if="validationError && entries.every(entry => entry.scope === 'all' || entry.models.length > 0)"
      role="alert"
      class="text-xs text-destructive"
    >
      {{ validationError }}
    </p>
  </section>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ChevronRight, Plus, Trash2 } from 'lucide-vue-next'
import { Button } from '@/components/ui'
import HelpHint from '@/components/common/HelpHint.vue'
import type { GlobalModelResponse } from '@/api/global-models'
import { useI18n } from '@/i18n'
import RoutingModelSelectionPopover from './RoutingModelSelectionPopover.vue'
import { DEFAULT_ROUTING_POLICY_MODEL, getDefaultModelPolicy, type RoutingGroupConfig, type RoutingModelPolicy, type RoutingPriorityMode, type RoutingSchedulingMode } from '../utils/routingPolicy'
import { createSchedulingPolicy, readSchedulingPolicies, validateSchedulingPolicies, writeSchedulingPolicies, type SchedulingPolicy } from '../utils/schedulingPolicies'

type Scope = SchedulingPolicy['scope']
export interface SchedulingSelection {
  id: string | null
  policy: RoutingModelPolicy | null
  priorityMode: RoutingPriorityMode
  schedulingMode: RoutingSchedulingMode
  scope: Scope
  modelNames: string[]
}

const props = defineProps<{
  config: RoutingGroupConfig
  globalModels: GlobalModelResponse[]
  loadingModels?: boolean
  modelsError?: string | null
  disabled?: boolean
  initialSelection?: { id?: string | null; scope: Scope; modelNames: string[] }
}>()

const emit = defineEmits<{
  'update:config': [value: RoutingGroupConfig]
  'validity-change': [valid: boolean]
  'reload-models': []
  'selection-change': [value: SchedulingSelection]
}>()

const { t } = useI18n()

const scopeModes = [
  { value: 'all' as const, get label() { return t('ui.allModels') } },
  { value: 'selected' as const, get label() { return t('ui.perModelRouting') } },
]
const schedulingModes: Array<{ value: RoutingSchedulingMode; label: string }> = [
  { value: 'cache_affinity', get label() { return t('ui.cacheAffinity951ca1e') } },
  { value: 'load_balance', get label() { return t('ui.loadBalancing9550295') } },
  { value: 'fixed_order', get label() { return t('ui.fixedOrder2d32d74') } },
]
const modeDescriptions = {
  cache_affinity: 'routing.cacheAffinityDescription',
  load_balance: 'routing.loadBalanceDescription',
  fixed_order: 'routing.fixedOrderDescription',
} as const

const entries = ref(readSchedulingPolicies(props.config))
const wanted = props.initialSelection
const initialEntry = entries.value.find(entry => entry.id === wanted?.id)
  ?? entries.value.find(entry => wanted && entry.scope === wanted.scope && entry.models.length === wanted.modelNames.length
    && entry.models.every(model => wanted.modelNames.includes(model)))
  ?? entries.value[0]
const selectedEntryId = ref<string | null>(initialEntry?.id ?? null)
const expandedId = ref<string | null>(initialEntry?.id ?? null)
const editingModelsId = ref<string | null>(null)
const scopeMode = ref<Scope>(entries.value.some(entry => entry.scope === 'selected') ? 'selected' : 'all')
/** Each scope keeps its own unsaved entries so switching back and forth restores them. */
const scopeDrafts: Partial<Record<Scope, SchedulingPolicy[]>> = {}
const fallbackSchedulingMode = props.config.default_policy.scheduling_mode

const validationError = computed(() => validateSchedulingPolicies(entries.value))
const availableModels = computed(() => {
  const assigned = new Set(entries.value.filter(entry => entry.scope === 'selected').flatMap(entry => entry.models))
  return props.globalModels.filter(model => !assigned.has(model.name))
})
const canAddEntry = computed(() => scopeMode.value === 'selected' && !props.disabled && !props.loadingModels && !props.modelsError
  && !validationError.value && availableModels.value.length > 0)
const addEntryHint = computed(() => validationError.value
  ?? (props.loadingModels ? t('ui.loadingGlobalModels')
    : props.modelsError ? t('routing.reloadModelsFirst')
      : availableModels.value.length ? t('routing.addOtherModelConfiguration') : t('routing.allModelsConfigured')))
const selectedEntry = computed(() => entries.value.find(entry => entry.id === selectedEntryId.value) ?? entries.value[0] ?? null)

function emitSelection(): void {
  const entry = selectedEntry.value
  emit('selection-change', {
    id: entry?.id ?? null,
    policy: !entry || (entry.scope === 'selected' && !entry.models.length) ? null : getDefaultModelPolicy({ ...props.config, model_policies: [entry.policy] }),
    priorityMode: 'provider',
    schedulingMode: entry?.schedulingMode ?? props.config.default_policy.scheduling_mode,
    scope: entry?.scope ?? scopeMode.value,
    modelNames: [...entry?.models ?? []],
  })
}

watch(validationError, error => emit('validity-change', !error), { immediate: true })
watch([selectedEntry, entries, scopeMode], emitSelection, { immediate: true, deep: true })

const displayName = (name: string) => props.globalModels.find(model => model.name === name)?.display_name || name

function scopeSummary(entry: SchedulingPolicy): string {
  if (entry.scope === 'all') return t('ui.defaultConfiguration')
  if (!entry.models.length) return t('ui.selectApplicableModels1fcd022')
  return displayName(entry.models[0]) + (entry.models.length > 1 ? ` +${entry.models.length - 1}` : '')
}

function otherModelOwners(entryId: string): Record<string, number> {
  return Object.fromEntries(entries.value.flatMap((entry, index) => entry.id !== entryId && entry.scope === 'selected'
    ? entry.models.map(model => [model, index + 1])
    : []))
}

function selectEntry(id: string): void {
  editingModelsId.value = null
  selectedEntryId.value = id
  expandedId.value = id
  emitSelection()
}

function toggleEntry(id: string): void {
  if (props.disabled) return
  if (selectedEntryId.value !== id) return selectEntry(id)
  editingModelsId.value = null
  expandedId.value = expandedId.value === id ? null : id
}

function setModelEditorOpen(id: string, open: boolean): void {
  if (!open) {
    if (editingModelsId.value === id) editingModelsId.value = null
  } else if (!props.disabled) {
    selectEntry(id)
    editingModelsId.value = id
  }
}

function publish(): void {
  emit('update:config', writeSchedulingPolicies({
    ...props.config,
    default_policy: { ...props.config.default_policy, priority_mode: 'provider', scheduling_mode: fallbackSchedulingMode },
  }, entries.value))
}

function setScopeMode(scope: Scope): void {
  if (props.disabled || scopeMode.value === scope) return
  editingModelsId.value = null
  scopeDrafts[scopeMode.value] = entries.value
  const source = entries.value.find(entry => entry.scope === 'all') ?? entries.value[0] ?? createSchedulingPolicy(props.config, scope)
  entries.value = scopeDrafts[scope] ?? [{ ...createSchedulingPolicy(props.config, scope), schedulingMode: source.schedulingMode, policy: source.policy }]
  scopeMode.value = scope
  selectedEntryId.value = expandedId.value = entries.value[0]?.id ?? null
  publish()
}

function updateEntry(id: string, patch: Partial<SchedulingPolicy>): void {
  const current = entries.value.find(entry => entry.id === id)
  if (props.disabled || !current) return
  selectedEntryId.value = id
  if (Object.entries(patch).every(([field, value]) => current[field as keyof SchedulingPolicy] === value)) return
  const owners = otherModelOwners(id)
  entries.value = entries.value.map(entry => {
    if (entry.id !== id) return entry
    const updated = { ...entry, ...patch }
    if (updated.scope === 'selected') updated.models = updated.models.filter(model => !owners[model])
    return updated
  })
  publish()
}

function updateSelectedPolicy(policy: RoutingModelPolicy): void {
  const entry = selectedEntry.value
  if (!entry || props.disabled || (entry.scope === 'selected' && !entry.models.length)) return
  updateEntry(entry.id, { policy: { ...policy, model: DEFAULT_ROUTING_POLICY_MODEL } })
}

function addEntry(): void {
  if (!canAddEntry.value) return
  editingModelsId.value = null
  const entry = createSchedulingPolicy(props.config)
  entries.value.push(entry)
  selectedEntryId.value = expandedId.value = entry.id
  publish()
}

function removeEntry(id: string): void {
  if (props.disabled || entries.value.length === 1) return
  editingModelsId.value = null
  entries.value = entries.value.filter(entry => entry.id !== id)
  if (entries.value.every(entry => entry.scope === 'all')) {
    scopeMode.value = 'all'
    delete scopeDrafts.selected
  }
  if (expandedId.value === id) expandedId.value = entries.value[0]?.id ?? null
  if (selectedEntryId.value === id) selectedEntryId.value = entries.value[0]?.id ?? null
  publish()
}

defineExpose({ updateSelectedPolicy, selectEntry })
</script>

<style scoped>
.scheduling-switch {
  display: grid;
  width: 100%;
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: color-mix(in oklab, var(--muted) 40%, var(--background));
}

.scheduling-switch__option {
  display: flex;
  min-width: 0;
  min-height: 30px;
  align-items: center;
  justify-content: center;
  gap: 4px;
  padding: 4px;
  border: 1px solid transparent;
  border-radius: 5px;
  color: color-mix(in oklab, var(--foreground) 75%, var(--muted-foreground));
  font-size: 12px;
  font-weight: 600;
  line-height: 20px;
  cursor: pointer;
  transition: background-color 150ms, border-color 150ms, color 150ms, box-shadow 150ms;
}

.scheduling-switch__option:hover:not(:disabled) {
  background: color-mix(in oklab, var(--primary) 8%, var(--background));
  color: var(--foreground);
}

.scheduling-switch__option[aria-pressed='true'] {
  background: var(--primary);
  color: var(--primary-foreground);
  box-shadow: 0 1px 2px color-mix(in oklab, var(--primary) 20%, transparent);
}

.scheduling-switch__option[aria-pressed='true']:hover:not(:disabled) {
  background: color-mix(in oklab, var(--primary) 92%, black);
}

.scheduling-switch__option:focus-visible {
  z-index: 1;
  outline: 2px solid var(--ring);
  outline-offset: 2px;
}

.scheduling-switch__option:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

@media (prefers-reduced-motion: reduce) {
  .scheduling-switch__option {
    transition: none;
  }
}
</style>
