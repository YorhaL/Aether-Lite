<template>
  <ProviderSchedulingView
    ref="schedulingWorkspace"
    v-slot="{ panelCollapsed, togglePanel }"
    @context-change="updateSchedulingContext"
  >
    <div
      ref="providerListRef"
      class="flex h-full min-w-0 flex-col gap-4"
      :class="{ 'select-none [&_*]:!cursor-grabbing': draggingProvider }"
      @click.capture="handleSortClick"
    >
      <Card
        v-if="deleteProgress"
        class="border-primary/30 bg-primary/5"
      >
        <div class="px-5 py-4 space-y-4">
          <div>
            <div class="text-sm font-semibold text-foreground">
              {{ t('ui.deletingProvider') }}: {{ deleteProgress.name }}
            </div>
            <div class="mt-1 text-xs text-muted-foreground">
              {{ deleteProgress.stage }} · {{ deleteProgress.message || t('ui.processingInBackground') }}
            </div>
          </div>
          <div class="grid gap-3 md:grid-cols-2">
            <div
              v-for="(bar, index) in deleteProgress.bars"
              :key="bar.label"
              class="space-y-2"
              :class="{ 'md:col-span-2': index === 0 }"
            >
              <div class="flex items-center justify-between text-xs text-muted-foreground">
                <span>{{ bar.label }}</span>
                <span>{{ bar.count }}</span>
              </div>
              <div class="h-2 rounded-full bg-primary/10 overflow-hidden">
                <div
                  class="h-full transition-all duration-300"
                  :class="bar.color"
                  :style="{ width: `${bar.percent}%` }"
                />
              </div>
            </div>
          </div>
        </div>
      </Card>

      <Card
        variant="default"
        class="flex-1 overflow-hidden"
      >
        <div class="px-4 sm:px-6 py-3 sm:py-3.5 border-b border-border/50 flex flex-col sm:flex-row sm:items-center sm:justify-between gap-3 sm:gap-4">
          <div class="flex shrink-0 items-center gap-2">
            <Button
              variant="ghost"
              size="icon"
              class="-ml-2 h-8 w-8 shrink-0"
              :class="panelCollapsed ? 'text-muted-foreground' : 'text-primary'"
              :title="t(panelCollapsed ? 'ui.expandPolicyGroups' : 'ui.collapsePolicyGroups')"
              :aria-label="t(panelCollapsed ? 'ui.expandPolicyGroups' : 'ui.collapsePolicyGroups')"
              :aria-expanded="!panelCollapsed"
              aria-controls="provider-policy-editor"
              @click="togglePanel"
            >
              <SlidersHorizontal class="h-4 w-4" />
            </Button>
            <h3 class="text-sm sm:text-base font-semibold text-foreground">
              {{ t('ui.providerManagement') }}
            </h3>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <div class="relative">
              <Search class="absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-muted-foreground/70 z-10 pointer-events-none" />
              <Input
                id="provider-search"
                v-model="searchQuery"
                :placeholder="t('ui.searchProviders')"
                class="w-32 sm:w-44 pl-8 pr-3 h-8 text-sm bg-muted/30 border-border/50 focus:border-primary/50 transition-colors"
              />
            </div>
            <!-- Desktop filters API formats from the column header. -->
            <Select v-model="filterApiFormat">
              <SelectTrigger class="xl:hidden w-20 sm:w-28 h-8 text-xs border-border/60">
                <SelectValue :placeholder="t('ui.allFormats')" />
              </SelectTrigger>
              <SelectContent>
                <SelectItem
                  v-for="fmt in apiFormatFilters"
                  :key="fmt.value"
                  :value="fmt.value"
                >
                  {{ fmt.label }}
                </SelectItem>
              </SelectContent>
            </Select>
            <template
              v-for="action in toolbarActions"
              :key="action.title"
            >
              <div
                v-if="action.divider"
                class="hidden sm:block h-4 w-px bg-border"
              />
              <Button
                variant="ghost"
                size="icon"
                class="h-8 w-8"
                :title="action.title"
                :disabled="action.disabled"
                @click="action.run"
              >
                <component
                  :is="action.icon"
                  class="w-3.5 h-3.5"
                />
              </Button>
            </template>
            <RefreshButton
              :loading="loading"
              @click="loadProviders()"
            />
          </div>
        </div>

        <div
          v-if="loading"
          class="flex items-center justify-center py-12"
        >
          <div class="animate-spin rounded-full h-8 w-8 border-b-2 border-primary" />
        </div>

        <div
          v-else-if="displayedProviders.length === 0"
          class="flex flex-col items-center justify-center py-16 text-center"
        >
          <div class="mb-2 text-muted-foreground">
            {{ hasActiveFilters ? t('ui.noProvidersMatchTheCurrentFilters') : t('ui.noProvidersYetAddOneFromTheTopRight') }}
          </div>
          <Button
            v-if="hasActiveFilters"
            variant="outline"
            size="sm"
            @click="resetFilters"
          >
            {{ t('ui.clearFilters') }}
          </Button>
        </div>

        <template v-else>
          <!-- Desktop table -->
          <div class="hidden xl:block overflow-x-auto scrollbar-thin">
            <Table class="min-w-[720px]">
              <TableHeader>
                <TableRow>
                  <template
                    v-for="column in tableColumns"
                    :key="column.label"
                  >
                    <SortableTableHead
                      v-if="column.filter"
                      :class="column.class"
                      column-key="api_format"
                      :sortable="false"
                      :filter-active="filterApiFormat !== 'all'"
                      :filter-title="t('ui.filterApiFormat')"
                      filter-content-class="w-72 p-1 rounded-2xl border-border bg-card text-foreground shadow-2xl backdrop-blur-xl"
                    >
                      {{ column.label }}
                      <template #filter="{ close }">
                        <TableFilterMenu
                          v-model="filterApiFormat"
                          :options="apiFormatFilters"
                          @select="close"
                        />
                      </template>
                    </SortableTableHead>
                    <TableHead
                      v-else
                      :class="column.class"
                    >
                      <span :class="{ 'sr-only': column.srOnly }">{{ column.label }}</span>
                    </TableHead>
                  </template>
                </TableRow>
              </TableHeader>
              <TableBody>
                <TableRow
                  v-for="provider in displayedProviders"
                  :key="provider.id"
                  :data-provider-sort-id="provider.id"
                  class="border-b border-border/30 hover:bg-muted/20 transition-colors cursor-pointer"
                  :class="sortItemClass(provider.id)"
                  @mousedown="handleMouseDown"
                  @click="shouldTriggerRowClick($event) && openProviderDrawer(provider.id)"
                >
                  <TableCell
                    class="w-px whitespace-nowrap px-2 py-3.5 text-center"
                    v-bind="stopRowEvents"
                  >
                    <div class="flex items-center justify-center gap-0.5">
                      <DragHandle :provider="provider" />
                      <PriorityInput :provider="provider" />
                    </div>
                  </TableCell>
                  <TableCell class="px-2.5 py-3">
                    <Identity :provider="provider" />
                  </TableCell>
                  <TableCell class="px-2.5 py-3 text-center whitespace-nowrap">
                    <div class="inline-grid grid-cols-[1.75rem_1.5rem_1.5rem] gap-0.5 text-xs text-left">
                      <template
                        v-for="count in resourceCounts(provider)"
                        :key="count.label"
                      >
                        <span class="text-muted-foreground/70">{{ count.label }}</span>
                        <span class="font-medium text-foreground/90 tabular-nums text-right">{{ count.active }}</span>
                        <span class="text-muted-foreground/50 tabular-nums">/{{ count.total }}</span>
                      </template>
                    </div>
                  </TableCell>
                  <TableCell class="px-2.5 py-3 align-middle">
                    <ProviderEndpointHealthGrid
                      :endpoints="provider.endpoint_health_details"
                      show-empty
                    />
                  </TableCell>
                  <TableCell class="px-2 py-3 text-center">
                    <div class="flex flex-col items-center gap-1">
                      <GroupBadge
                        :provider="provider"
                        v-bind="stopRowEvents"
                      />
                      <GlobalBadge
                        :provider="provider"
                        class="h-5 px-1.5 py-0 text-[10px] font-medium"
                      />
                    </div>
                  </TableCell>
                  <TableCell
                    class="px-2 py-3"
                    @click.stop
                  >
                    <RowActions
                      :provider="provider"
                      muted
                    />
                  </TableCell>
                </TableRow>
              </TableBody>
            </Table>
          </div>

          <!-- Mobile cards -->
          <div class="xl:hidden divide-y divide-border/40">
            <div
              v-for="provider in displayedProviders"
              :key="provider.id"
              :data-provider-sort-id="provider.id"
              class="p-4 space-y-3 hover:bg-muted/20 transition-colors cursor-pointer"
              :class="sortItemClass(provider.id)"
              @click="openProviderDrawer(provider.id)"
            >
              <div
                class="flex flex-wrap items-center gap-x-4 gap-y-2 rounded-lg bg-muted/30 px-2.5 py-2 text-xs"
                v-bind="stopRowEvents"
              >
                <label class="flex items-center gap-2">
                  <span class="text-muted-foreground">{{ t('ui.priority565d646') }}</span>
                  <PriorityInput :provider="provider" />
                </label>
                <GroupBadge :provider="provider" />
              </div>
              <div class="flex items-start justify-between gap-3">
                <DragHandle
                  :provider="provider"
                  class="-ml-2 w-4"
                />
                <Identity
                  :provider="provider"
                  compact
                >
                  <GlobalBadge
                    :provider="provider"
                    class="text-xs shrink-0"
                  />
                </Identity>
                <RowActions :provider="provider" />
              </div>
              <div class="flex flex-wrap items-center gap-3 text-xs text-muted-foreground">
                <span
                  v-for="count in resourceCounts(provider)"
                  :key="count.label"
                >{{ count.short }} {{ count.active }}/{{ count.total }}</span>
              </div>
              <ProviderEndpointHealthGrid
                :endpoints="provider.endpoint_health_details"
                compact
              />
            </div>
          </div>
        </template>

        <Pagination
          v-if="!loading && filteredProviders.length > 0"
          :current="currentPage"
          :total="filteredProviders.length"
          :page-size="pageSize"
          cache-key="provider-management-page-size"
          @update:current="currentPage = $event"
          @update:page-size="pageSize = $event"
        />
      </Card>
      <span
        class="sr-only"
        role="status"
        aria-live="polite"
        aria-atomic="true"
      >{{ announcement }}</span>
    </div>
  </ProviderSchedulingView>

  <Teleport to="body">
    <div
      v-if="draggingProvider"
      class="pointer-events-none fixed z-[100] w-[200px] truncate rounded-xl border border-primary/40 bg-card px-3 py-2 text-sm font-medium text-foreground shadow-lg"
      :style="dragPreviewStyle"
      aria-hidden="true"
    >
      {{ draggingProvider.name }}
    </div>
  </Teleport>

  <ProviderFormDialog
    v-model="providerDialogOpen"
    :provider="providerToEdit"
    :routing-group-id="providerCreationGroup?.id"
    :routing-group-name="providerCreationGroup?.name"
    @provider-created="loadProviders(); schedulingWorkspace?.refreshGroups()"
    @provider-updated="mergeUpdatedProvider"
  />

  <ProviderBatchActionDialog
    v-model="providerBatchDialogOpen"
    :providers="displayedProviders"
    @changed="loadProviders"
  />

  <ProviderDetailDrawer
    v-if="providerDrawerMounted"
    :open="providerDrawerOpen"
    :provider-id="selectedProviderId"
    :initial-provider="selectedProvider"
    @update:open="providerDrawerOpen = $event"
    @edit="openEditProviderDialog"
    @toggle-status="toggleProviderStatus"
    @refresh="selectedProviderId && refreshProviderSnapshot(selectedProviderId)"
  />
</template>

<script setup lang="ts">
import { ref, computed, watch, onMounted, onUnmounted, defineAsyncComponent, h, type FunctionalComponent } from 'vue'
import { useEventListener } from '@vueuse/core'
import { Edit, Eye, FilterX, GripVertical, Plus, Power, Search, SlidersHorizontal, ToggleLeft, ToggleRight, Trash2, Users } from 'lucide-vue-next'
import {
  Badge, Button, Card, Input, Pagination, Select, SelectContent, SelectItem, SelectTrigger, SelectValue, SortableTableHead,
  Table, TableBody, TableCell, TableFilterMenu, TableHead, TableHeader, TableRow,
} from '@/components/ui'
import RefreshButton from '@/components/ui/refresh-button.vue'
import ProviderFormDialog from '@/features/providers/components/ProviderFormDialog.vue'
import ProviderBatchActionDialog from '@/features/providers/components/ProviderBatchActionDialog.vue'
import ProviderIdentityCell from '@/features/providers/components/ProviderIdentityCell.vue'
import ProviderEndpointHealthGrid from '@/features/providers/components/ProviderEndpointHealthGrid.vue'
import ProviderPriorityInput from '@/features/providers/components/ProviderPriorityInput.vue'
import { providerGroupPriority, sortGroupProviders, moveGroupProvider } from '@/features/providers/utils/groupPriority'
import { waitForProviderDelete } from '@/features/providers/utils/providerDelete'
import { getDefaultModelPolicy, isRoutingProviderEnabled, normalizeRoutingGroupConfig, type RoutingModelPolicy, type RoutingGroupConfig } from '@/features/routing/utils/routingPolicy'
import { useToast } from '@/composables/useToast'
import { useConfirm } from '@/composables/useConfirm'
import { useRowClick } from '@/composables/useRowClick'
import { useProviderPriorityOrder } from '@/features/providers/composables/useProviderPriorityOrder'
import {
  getProvidersSummary, getProvider, deleteProvider, updateProvider,
  type ProviderDeleteTaskResponse, type ProviderWithEndpointsSummary,
} from '@/api/endpoints'
import { API_FORMAT_ORDER, formatApiFormat } from '@/api/endpoints/types/api-format'
import { parseApiError } from '@/utils/errorParser'
import { useI18n } from '@/i18n'
import type { MessageKey } from '@/i18n/messages'

type Provider = ProviderWithEndpointsSummary

const { t } = useI18n()
const { error: showError, success: showSuccess, info: showInfo } = useToast()
const { confirmDanger } = useConfirm()
const reportError = (err: unknown, fallback: string) => showError(parseApiError(err, fallback), t('ui.error'))

const ProviderDetailDrawer = defineAsyncComponent(
  () => import('@/features/providers/components/ProviderDetailDrawer.vue'),
)
const ProviderSchedulingView = defineAsyncComponent(
  () => import('@/features/providers/components/ProviderSchedulingView.vue'),
)

// Scheduling workspace context: the selected group and model configuration own the directory order.
interface SchedulingContext {
  groupId: string | null
  groupName: string
  config: RoutingGroupConfig | null
  busy: boolean
  activePolicy: {
    policy: RoutingModelPolicy | null
    scope: 'all' | 'selected' | null
    modelNames: string[]
  } | null
}
const schedulingContext = ref<SchedulingContext>({ groupId: null, groupName: '', config: null, busy: true, activePolicy: null })
const schedulingWorkspace = ref<{
  updatePriorityPolicy: (policy: RoutingModelPolicy) => void
  refreshGroups: () => Promise<void>
} | null>(null)
const schedulingBusy = computed(() => schedulingContext.value.busy || !schedulingContext.value.config)
const selectedPolicy = computed(() => schedulingContext.value.activePolicy)

function updateSchedulingContext(context: SchedulingContext) {
  if (context.groupId !== schedulingContext.value.groupId) {
    currentPage.value = 1
    cancelDrag()
  }
  schedulingContext.value = context
}

const priorityEditContext = computed(() => JSON.stringify([schedulingContext.value.groupId, selectedPolicy.value?.scope, selectedPolicy.value?.modelNames]))
const priorityEditingDisabled = computed(() => schedulingBusy.value || !selectedPolicy.value?.policy
  || (selectedPolicy.value.scope === 'selected' && selectedPolicy.value.modelNames.length === 0))
// The active configuration owns this shared order. Directory filters only narrow its display.
const priorityConfig = computed(() => {
  const config = schedulingContext.value.config
  const policy = selectedPolicy.value?.policy
  if (!config || !policy) return config
  const defaults = getDefaultModelPolicy(config).provider_priority_overrides
  return normalizeRoutingGroupConfig({
    ...config,
    model_policies: [{ ...policy, model: '*', provider_priority_overrides: { ...defaults, ...policy.provider_priority_overrides } }],
  })
})
const groupPriority = (provider: Provider) => providerGroupPriority(priorityConfig.value, provider)
function isGroupEnabled(providerId: string) {
  const config = schedulingContext.value.config
  return config ? isRoutingProviderEnabled(config, providerId, selectedPolicy.value?.policy) : true
}
function updatePolicy(patch: (policy: RoutingModelPolicy) => Partial<RoutingModelPolicy>) {
  const policy = selectedPolicy.value?.policy
  if (!policy || priorityEditingDisabled.value) return
  schedulingWorkspace.value?.updatePriorityPolicy({ ...policy, ...patch(policy) })
}
const setGroupEnabled = (id: string, enabled: boolean) => updatePolicy(policy => ({
  provider_enabled_overrides: { ...policy.provider_enabled_overrides, [id]: enabled },
}))
const setGroupPriority = (id: string, priority: number) => updatePolicy(policy => ({
  provider_priority_overrides: { ...policy.provider_priority_overrides, [id]: priority },
}))

// Directory: the full catalog is loaded once, then filtered, ordered and paginated locally.
const loading = ref(false)
const providers = ref<Provider[]>([])
const searchQuery = ref('')
const filterApiFormat = ref('all')
const currentPage = ref(1)
const pageSize = ref(20)
const apiFormatFilters = computed(() => [
  { value: 'all', label: t('ui.allFormats') },
  ...API_FORMAT_ORDER.map(value => ({ value, label: formatApiFormat(value) })),
])
const hasActiveFilters = computed(() => searchQuery.value !== '' || filterApiFormat.value !== 'all')
function resetFilters() {
  searchQuery.value = ''
  filterApiFormat.value = 'all'
}
const toolbarActions = computed(() => [
  ...hasActiveFilters.value ? [{ title: t('ui.resetFilters'), icon: FilterX, run: resetFilters }] : [],
  { title: t('ui.batchProcessProviders'), icon: Users, run: () => { providerBatchDialogOpen.value = true }, disabled: loading.value, divider: true },
  { title: t('ui.addProvider'), icon: Plus, run: openAddProviderDialog },
])
const filteredProviders = computed(() => {
  const search = searchQuery.value.trim().toLocaleLowerCase()
  return providers.value.filter(provider => (
    (!search || `${provider.name} ${provider.description ?? ''}`.toLocaleLowerCase().includes(search))
    && (filterApiFormat.value === 'all' || provider.api_formats?.includes(filterApiFormat.value))
  ))
})

const providerListRef = ref<HTMLElement | null>(null)
const {
  orderedProviders, draggingProvider, dragPreviewStyle, announcement,
  startDrag, cancelDrag, handleSortKeydown, handleSortClick, sortItemClass,
} = useProviderPriorityOrder(() => sortGroupProviders(priorityConfig.value, filteredProviders.value), providerListRef, {
  disabled: () => priorityEditingDisabled.value || loading.value,
  move(providerId, targetId) {
    const config = priorityConfig.value
    if (!config) return
    const { provider_priority_overrides } = getDefaultModelPolicy(moveGroupProvider(config, providers.value, providerId, targetId))
    updatePolicy(() => ({ provider_priority_overrides }))
  },
})
const displayedProviders = computed(() => {
  const start = (currentPage.value - 1) * pageSize.value
  return orderedProviders.value.slice(start, start + pageSize.value)
})
watch([searchQuery, filterApiFormat], () => { currentPage.value = 1 })
watch(() => filteredProviders.value.length, (length) => {
  currentPage.value = Math.min(currentPage.value, Math.max(1, Math.ceil(length / pageSize.value)))
}, { immediate: true })
watch(() => [schedulingContext.value.busy, selectedPolicy.value?.scope, selectedPolicy.value?.modelNames.join('|')], () => {
  cancelDrag()
  currentPage.value = 1
})
watch([loading, searchQuery, filterApiFormat, currentPage, pageSize], cancelDrag)

let providersRequestId = 0
async function loadProviders(options: { cacheTtlMs?: number } = {}) {
  const requestId = ++providersRequestId
  const fetchPage = (page: number) => getProvidersSummary({ page, page_size: 10_000 }, { cacheTtlMs: options.cacheTtlMs ?? 0 })
  loading.value = true
  try {
    const first = await fetchPage(1)
    const items = new Map(first.items.map(item => [item.id, item]))
    for (let page = 2; items.size < first.total; page += 1) {
      if (requestId !== providersRequestId) return
      const before = items.size
      ;(await fetchPage(page)).items.forEach(item => items.set(item.id, item))
      if (items.size === before) break
    }
    if (requestId !== providersRequestId) return
    // Keep existing objects so open dialogs and the drawer observe the refresh.
    const existing = new Map(providers.value.map(provider => [provider.id, provider]))
    providers.value = [...items.values()].map(item => Object.assign(existing.get(item.id) ?? item, item))
  } catch (err) {
    if (requestId === providersRequestId) reportError(err, t('ui.failedToLoadProviderList'))
  } finally {
    if (requestId === providersRequestId) loading.value = false
  }
}

/** Apply a change to the listed provider and to the caller's copy (e.g. the drawer's). */
function patchProvider(provider: Pick<Provider, 'id'>, patch: Partial<Provider>) {
  Object.assign(provider, patch)
  const listed = providers.value.find(item => item.id === provider.id)
  if (listed && listed !== provider) Object.assign(listed, patch)
}

// Inline notes
const editingDescriptionId = ref<string | null>(null)
async function saveDescription(provider: Provider, value: string) {
  const description = value.trim()
  if (description !== (provider.description || '')) {
    try {
      await updateProvider(provider.id, { description: description || null })
      patchProvider(provider, { description: description || undefined })
    } catch (err) {
      return reportError(err, t('ui.failedToUpdateNotes'))
    }
  }
  editingDescriptionId.value = null
}
// Clicking anywhere outside the note editor cancels it.
useEventListener(document, 'click', (event: MouseEvent) => {
  if (editingDescriptionId.value && !(event.target as HTMLElement).closest('[data-desc-editor]')) editingDescriptionId.value = null
}, true)

async function toggleProviderStatus(provider: Provider) {
  const isActive = !provider.is_active
  try {
    await updateProvider(provider.id, { is_active: isActive })
    patchProvider(provider, { is_active: isActive })
    showSuccess(isActive ? t('ui.providerEnabled') : t('ui.providerDisabled793b685'))
  } catch (err) {
    reportError(err, t('ui.operationFailed'))
  }
}

// Deletion runs as a background task whose progress is shown above the list.
const DELETE_STAGES: Record<string, MessageKey> = {
  preparing: 'ui.preparingDeletion',
  disabling: 'ui.disableProvider31f1572',
  cleaning_restrictions: 'ui.cleaningAccessLimits',
  cleaning_provider_refs: 'ui.cleaningHistoricalReferences',
  deleting_keys: 'ui.deletingPoolAccounts',
  deleting_endpoints: 'ui.deleteEndpoint',
  completed: 'ui.deletionComplete',
  failed: 'ui.deletionFailed',
}
const deleteTask = ref<ProviderDeleteTaskResponse & { name: string } | null>(null)
let deleteAbort: AbortController | null = null
const percent = (done: number, total: number) => (total > 0 ? Math.min(100, Math.round((done / total) * 100)) : 0)
const deleteProgress = computed(() => {
  const task = deleteTask.value
  if (!task) return null
  const total = task.total_keys + task.total_endpoints
  const done = Math.min(task.deleted_keys + task.deleted_endpoints, total)
  const overall = task.status === 'completed' ? 100 : percent(done, total)
  return {
    name: task.name,
    message: task.message,
    stage: t(DELETE_STAGES[task.stage] ?? 'ui.waitingToRun'),
    bars: [
      { label: t('ui.overallProgress'), count: `${done}/${total} · ${overall}%`, percent: overall, color: 'bg-primary' },
      { label: t('ui.accountDeletion'), count: `${task.deleted_keys}/${task.total_keys || '...'}`, percent: percent(task.deleted_keys, task.total_keys), color: 'bg-primary/80' },
      { label: t('ui.endpointDeletion'), count: `${task.deleted_endpoints}/${task.total_endpoints || '...'}`, percent: percent(task.deleted_endpoints, task.total_endpoints), color: 'bg-primary/60' },
    ],
  }
})

async function handleDeleteProvider(provider: Provider) {
  if (!await confirmDanger(t('ui.deleteProvider'), t('ui.deleteProviderValueThisAlsoDeletesAllItsEndpointsKeys', { name: provider.name }))) return
  try {
    const result = await deleteProvider(provider.id)
    const message = result.message || t('ui.deleteTaskSubmittedAndProcessingInTheBackground')
    deleteTask.value = {
      name: provider.name, task_id: result.task_id, provider_id: provider.id, status: result.status, stage: 'queued', message,
      total_keys: provider.total_keys || 0, deleted_keys: 0, total_endpoints: provider.total_endpoints || 0, deleted_endpoints: 0,
    }
    showInfo(message)
    deleteAbort?.abort()
    deleteAbort = new AbortController()
    const task = await waitForProviderDelete(provider.id, result.task_id, {
      signal: deleteAbort.signal,
      onProgress: (update) => {
        if (deleteTask.value?.task_id === update.task_id) deleteTask.value = { ...update, name: provider.name }
      },
    })
    if (!task) return
    showSuccess(t('ui.providerDeleted'))
    deleteTask.value = null
    void loadProviders()
  } catch (err) {
    deleteTask.value = null
    reportError(err, t('ui.failedToDeleteProvider'))
  }
}

// Dialogs and the detail drawer
const providerDialogOpen = ref(false)
const providerBatchDialogOpen = ref(false)
const providerToEdit = ref<Provider | null>(null)
const providerCreationGroup = ref<{ id: string; name: string } | null>(null)
const providerDrawerOpen = ref(false)
const providerDrawerMounted = ref(false)
const selectedProviderId = ref<string | null>(null)
const selectedProvider = computed(() => providers.value.find(provider => provider.id === selectedProviderId.value) ?? null)

const { handleMouseDown, shouldTriggerRowClick } = useRowClick()
function openProviderDrawer(providerId: string) {
  selectedProviderId.value = providerId
  providerDrawerMounted.value = true
  providerDrawerOpen.value = true
}

function openAddProviderDialog() {
  const { groupId, groupName, config } = schedulingContext.value
  if (!groupId || schedulingBusy.value) {
    showInfo(!groupId && config ? t('ui.saveTheNewGroupBeforeAddingProviders') : t('ui.createOrSelectAPolicyGroupFirst'))
    return
  }
  providerCreationGroup.value = { id: groupId, name: groupName }
  providerToEdit.value = null
  providerDialogOpen.value = true
}

const mergeUpdatedProvider = (updated: Provider) => patchProvider(updated, updated)
async function refreshProviderSnapshot(providerId: string, fallback = t('ui.failedToRefreshProviderData')) {
  try {
    const updated = await getProvider(providerId)
    mergeUpdatedProvider(updated)
    return updated
  } catch (err) {
    reportError(err, fallback)
    return null
  }
}
async function openEditProviderDialog(provider: Provider) {
  providerToEdit.value = await refreshProviderSnapshot(provider.id, t('ui.failedToRefreshProviderStatus')) ?? provider
  providerDialogOpen.value = true
}

// Row widgets shared by the desktop table and the mobile cards.
const tableColumns = computed(() => [
  { label: t('ui.priority565d646'), class: 'w-px px-2 text-center', srOnly: true },
  { label: t('nav.providers'), class: 'min-w-[148px] px-2.5' },
  { label: t('ui.resourceStats'), class: 'min-w-[92px] px-2.5 text-center' },
  { label: t('ui.endpointHealth'), class: 'min-w-[186px] px-2.5', filter: true },
  { label: t('ui.status6320b4a'), class: 'min-w-[80px] px-2 text-center' },
  { label: t('ui.actionsed31fbb'), class: 'min-w-[152px] px-2 text-center' },
])
const stop = (event: Event) => event.stopPropagation()
const stopRowEvents = { onClick: stop, onMousedown: stop, onPointerdown: stop }
const resourceCounts = (provider: Provider) => [
  { label: t('ui.endpoints'), short: t('ui.endpoint52fff16'), active: provider.active_endpoints, total: provider.total_endpoints },
  { label: `${t('lite.text0d1965e1')}:`, short: t('lite.text0d1965e1'), active: provider.active_keys, total: provider.total_keys },
  { label: t('ui.models306a305'), short: t('ui.model'), active: provider.active_models, total: provider.total_models },
]

type RowProps = { provider: Provider; muted?: boolean; compact?: boolean }
const PriorityInput: FunctionalComponent<RowProps> = ({ provider }) => h(ProviderPriorityInput, {
  providerName: provider.name,
  priority: groupPriority(provider),
  editContext: priorityEditContext.value,
  disabled: priorityEditingDisabled.value,
  'onUpdate:priority': (priority: number) => setGroupPriority(provider.id, priority),
})
const Identity: FunctionalComponent<RowProps> = ({ provider, compact }, { slots }) => h(ProviderIdentityCell, {
  provider,
  compact,
  editing: editingDescriptionId.value === provider.id,
  onStartEdit: () => { editingDescriptionId.value = provider.id },
  onSave: (value: string) => saveDescription(provider, value),
  onCancel: () => { editingDescriptionId.value = null },
}, slots)
const GlobalBadge: FunctionalComponent<RowProps> = ({ provider }) => h(Badge, { variant: provider.is_active ? 'success' : 'secondary' },
  () => (provider.is_active ? t('ui.enableGlobally') : t('ui.disableGlobally')))
const GroupBadge: FunctionalComponent<RowProps> = ({ provider }) => {
  const enabled = isGroupEnabled(provider.id)
  return h(Badge, { variant: enabled ? 'success' : 'secondary', class: 'h-5 px-1.5 py-0 text-[10px] font-medium' },
    () => (enabled ? t('ui.enabledInGroup') : t('ui.disabledInGroup')))
}
const DragHandle: FunctionalComponent<RowProps> = ({ provider }) => h(Button, {
  variant: 'ghost',
  size: 'icon',
  class: 'h-8 w-5 touch-none select-none cursor-grab text-muted-foreground/50 hover:text-primary active:cursor-grabbing disabled:cursor-default',
  disabled: loading.value || priorityEditingDisabled.value || displayedProviders.value.length < 2,
  title: t('ui.dragToChangeSchedulingPriorityInThisGroupOrUse'),
  'aria-label': `${t('ui.adjustSchedulingPriority')}: ${provider.name}`,
  'data-provider-drag-handle': '',
  onPointerdown: (event: PointerEvent) => { stop(event); startDrag(provider.id, event) },
  onKeydown: (event: KeyboardEvent) => { stop(event); handleSortKeydown(provider.id, event) },
  onMousedown: stop,
  onClick: stop,
  onDragstart: (event: DragEvent) => event.preventDefault(),
}, () => h(GripVertical, { class: 'h-4 w-4' }))
const RowActions: FunctionalComponent<RowProps> = ({ provider, muted }) => {
  const enabled = isGroupEnabled(provider.id)
  const mutedClass = muted ? 'text-muted-foreground/70 hover:text-foreground' : ''
  const actions = [
    {
      icon: enabled ? ToggleRight : ToggleLeft,
      title: enabled ? t('ui.disableProviderInThisGroup') : t('ui.enableProviderInThisGroup'),
      run: () => setGroupEnabled(provider.id, !enabled),
      class: enabled ? 'text-primary hover:text-primary' : 'text-muted-foreground/70 hover:text-foreground',
      attrs: { 'aria-label': `${provider.name} ${t('ui.enabledInGroup')}`, 'aria-pressed': enabled, disabled: priorityEditingDisabled.value },
    },
    { icon: Eye, title: t('ui.viewDetails'), run: () => openProviderDrawer(provider.id) },
    { icon: Edit, title: t('ui.editProvider'), run: () => openEditProviderDialog(provider) },
    { icon: Power, title: provider.is_active ? t('lite.text19518a28') : t('lite.text47843453'), run: () => toggleProviderStatus(provider) },
    { icon: Trash2, title: t('ui.deleteProvider'), run: () => handleDeleteProvider(provider), class: muted ? 'text-muted-foreground/70 hover:text-destructive' : '' },
  ]
  return h('div', { class: ['flex items-center gap-0.5', muted ? 'justify-center' : 'shrink-0'], ...stopRowEvents }, actions.map((action, index) => h(Button, {
    key: index,
    variant: 'ghost',
    size: 'icon',
    class: ['h-7 w-7', action.class ?? mutedClass],
    title: action.title,
    ...action.attrs,
    onClick: action.run,
  }, () => h(action.icon, { class: index === 0 ? 'h-4 w-4' : 'h-3.5 w-3.5', 'aria-hidden': index === 0 || undefined }))))
}

onMounted(() => loadProviders({ cacheTtlMs: 10_000 }))
onUnmounted(() => deleteAbort?.abort())
</script>
