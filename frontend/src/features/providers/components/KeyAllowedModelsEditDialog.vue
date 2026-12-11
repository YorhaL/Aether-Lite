<template>
  <Dialog
    :model-value="isOpen"
    :title="props.apiKey?.name ? t('ui.modelPermissionsValue', { name: props.apiKey.name }) : t('guide.nav.concepts.modelPermission')"
    :description="isAutoFetchMode ? t('ui.automaticModeAllowsOnlySelectedModelsLockedModelsAreRetained') : t('ui.allowAccessToSelectedModelsSelectNoneToAllowAll')"
    :icon="Shield"
    size="2xl"
    @update:model-value="handleDialogUpdate"
  >
    <template #default>
      <div class="space-y-4">
        <ModelPickerSearchBar
          v-model:search-query="searchQuery"
          :placeholder="t('ui.searchModelsOrAddACustomModel')"
          show-upstream-fetch
          :upstream-loaded="upstreamModelsLoaded"
          :fetching="fetchingUpstreamModels"
          @fetch-upstream="refreshUpstreamModels"
        >
          <template #badge>
            <span
              v-if="selectedModels.length === 0 && !isAutoFetchMode"
              class="h-7 px-2.5 text-xs rounded-md flex items-center bg-muted text-muted-foreground shrink-0"
            > {{ t('ui.allModels') }} </span>
            <span
              v-else-if="selectedModels.length === 0 && isAutoFetchMode"
              class="h-7 px-2.5 text-xs rounded-md flex items-center bg-amber-500/10 text-amber-600 dark:text-amber-400 shrink-0"
            > {{ t('ui.noModelsSelected') }} </span>
            <span
              v-else
              class="h-7 px-2.5 text-xs rounded-md flex items-center bg-primary/10 text-primary shrink-0"
            > {{ t('ui.selected') }} {{ selectedModels.length }} {{ t('ui.items3a11681') }} </span>
          </template>
        </ModelPickerSearchBar>

        <div class="border rounded-lg overflow-hidden">
          <div class="max-h-96 overflow-y-auto">
            <div
              v-if="loadingProviderModels"
              class="flex items-center justify-center py-12"
            >
              <Loader2 class="w-6 h-6 animate-spin text-primary" />
            </div>

            <template v-else>
              <div
                v-if="searchQuery && canAddAsCustom"
                class="px-3 py-2 border-b bg-background sticky top-0 z-30"
              >
                <div
                  class="flex items-center justify-between px-3 py-2 rounded-lg border border-dashed hover:border-primary hover:bg-primary/5 cursor-pointer transition-colors"
                  @click="addCustomModel"
                >
                  <div class="flex items-center gap-2">
                    <Plus class="w-4 h-4 text-muted-foreground" />
                    <span class="text-sm font-mono">{{ searchQuery }}</span>
                  </div>
                  <span class="text-xs text-muted-foreground">{{ t('ui.addCustomModel') }}</span>
                </div>
              </div>

              <ModelPickerGroup
                v-for="section in pickerSections"
                :key="section.key"
                :title="section.title"
                :count="section.count"
                :items="section.items"
                :collapsed="collapsedGroups.has(section.key)"
                :show-select-all="section.showSelectAll"
                :all-selected="section.allSelected"
                :disabled="section.disabled"
                @toggle-collapse="collapsedGroups = toggleCollapsedGroup(collapsedGroups, section.key)"
                @toggle-all="section.onToggleAll?.()"
                @select-item="section.onSelect($event.id)"
              >
                <template
                  v-if="section.extraHint"
                  #header-extra
                >
                  <span class="text-xs text-muted-foreground">{{ section.extraHint }}</span>
                </template>
                <template #item="{ item }">
                  <div
                    v-if="section.key === 'global'"
                    class="flex-1 min-w-0"
                  >
                    <p class="text-sm font-medium truncate">
                      {{ item.label }}
                    </p>
                    <p
                      v-if="item.subtitle"
                      class="text-xs text-muted-foreground truncate font-mono"
                    >
                      {{ item.subtitle }}
                    </p>
                  </div>
                  <span
                    v-else
                    class="text-sm font-mono truncate flex-1"
                  >{{ item.label }}</span>
                  <div
                    v-if="item.formats?.length"
                    class="flex items-center gap-1 shrink-0"
                  >
                    <span
                      v-for="fmt in item.formats"
                      :key="fmt"
                      class="text-[10px] px-1.5 py-0.5 rounded bg-muted text-muted-foreground"
                    >
                      {{ formatApiFormatShort(fmt) }}
                    </span>
                  </div>
                  <button
                    v-if="item.selected"
                    type="button"
                    class="p-1 rounded hover:bg-muted-foreground/10 transition-colors shrink-0 text-muted-foreground"
                    :title="isLocked(item.id) ? t('ui.lockedClickToUnlock') : t('ui.lockToRetainDuringRefresh')"
                    @click="toggleLock(item.id, $event)"
                  >
                    <Lock
                      v-if="isLocked(item.id)"
                      class="w-3.5 h-3.5"
                    />
                    <LockOpen
                      v-else
                      class="w-3.5 h-3.5"
                    />
                  </button>
                </template>
              </ModelPickerGroup>

              <div
                v-if="pickerSections.length === 0"
                class="flex flex-col items-center justify-center py-12 text-muted-foreground"
              >
                <Shield class="w-10 h-10 mb-2 opacity-30" />
                <p class="text-sm">
                  {{ searchQuery ? t('ui.noMatchingResults') : t('ui.noModelsAvailableToSelect') }}
                </p>
              </div>
            </template>
          </div>
        </div>
      </div>
    </template>

    <template #footer>
      <div class="flex items-center justify-between w-full">
        <p class="text-xs text-muted-foreground">
          {{ hasChanges ? t('ui.unsavedChanges') : '' }}
        </p>
        <div class="flex items-center gap-2">
          <Button
            :disabled="saving || !hasChanges"
            @click="handleSave"
          >
            {{ saving ? t('ui.saving') : t('ui.save') }}
          </Button>
          <Button
            variant="outline"
            @click="handleCancel"
          >
            {{ t('common.cancel') }}
          </Button>
        </div>
      </div>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue'
import { Loader2, Lock, LockOpen, Plus, Shield } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import { Button, Dialog } from '@/components/ui'
import { useToast } from '@/composables/useToast'
import { useDiscardConfirm } from '@/composables/useDiscardConfirm'
import { parseApiError } from '@/utils/errorParser'
import { getProviderModels, updateProviderKey, type AllowedModels, type EndpointAPIKey } from '@/api/endpoints'
import { formatApiFormatShort, type UpstreamModel } from '@/api/endpoints/types'
import { useUpstreamModelsCache } from '../composables/useUpstreamModelsCache'
import ModelPickerSearchBar from './ModelPickerSearchBar.vue'
import ModelPickerGroup, { type ModelPickerGroupItem } from './ModelPickerGroup.vue'
import { sortStringsByQueryMatch, toggleAllInArray, toggleCollapsedGroup } from './model-picker-helpers'

interface AvailableModel {
  name: string
  display_name: string
  global_model_name?: string
  global_model_display_name?: string
}

const props = defineProps<{
  open: boolean
  apiKey: EndpointAPIKey | null
  providerId: string
}>()

const emit = defineEmits<{
  close: []
  saved: []
}>()

const { t } = useI18n()
const { success, error: showError, warning: showWarning } = useToast()
const { confirmDiscard } = useDiscardConfirm(() => hasChanges.value)
const { fetchModels: fetchCachedModels } = useUpstreamModelsCache()

const isOpen = computed(() => props.open)
const saving = ref(false)
const loadingProviderModels = ref(false)
const fetchingUpstreamModels = ref(false)
const upstreamModelsLoaded = ref(false)
let loadingCancelled = false

const searchQuery = ref('')
const allProviderModels = ref<AvailableModel[]>([])
const upstreamModels = ref<UpstreamModel[]>([])
const selectedModels = ref<string[]>([])
const initialSelectedModels = ref<string[]>([])
const lockedModels = ref<string[]>([])
const initialLockedModels = ref<string[]>([])
const allCustomModels = ref<string[]>([])
const collapsedGroups = ref<Set<string>>(new Set())

const isAutoFetchMode = computed(() => props.apiKey?.auto_fetch_models ?? false)

function arraysEqualSorted(left: string[], right: string[]): boolean {
  if (left.length !== right.length) return false
  const sortedLeft = [...left].sort()
  const sortedRight = [...right].sort()
  return sortedLeft.every((value, index) => value === sortedRight[index])
}

const hasChanges = computed(() =>
  !arraysEqualSorted(selectedModels.value, initialSelectedModels.value)
  || !arraysEqualSorted(lockedModels.value, initialLockedModels.value),
)

const providerModelNamesSet = computed(() => new Set(allProviderModels.value.map(m => m.name)))
const upstreamModelList = computed(() => [...upstreamModels.value].sort((a, b) => a.id.localeCompare(b.id)))
const upstreamModelNames = computed(() => upstreamModelList.value.map(m => m.id))
const allKnownModels = computed(() => new Set([...providerModelNamesSet.value, ...upstreamModelNames.value]))
const selectedModelSet = computed(() => new Set(selectedModels.value))

const filteredUpstreamModels = computed(() => {
  const query = searchQuery.value.trim().toLowerCase()
  return query ? upstreamModelList.value.filter(m => m.id.toLowerCase().includes(query)) : upstreamModelList.value
})

const filteredProviderModels = computed(() => {
  const query = searchQuery.value.trim().toLowerCase()
  if (!query) return allProviderModels.value
  return allProviderModels.value.filter(m =>
    [m.name, m.display_name, m.global_model_name, m.global_model_display_name]
      .some(field => (field || '').toLowerCase().includes(query)),
  )
})

const sortedCustomModels = computed(() => sortStringsByQueryMatch(allCustomModels.value, searchQuery.value))

const canAddAsCustom = computed(() => {
  const search = searchQuery.value.trim()
  return Boolean(search)
    && !selectedModelSet.value.has(search)
    && !allCustomModels.value.includes(search)
    && !allKnownModels.value.has(search)
})

const isAllProviderModelsSelected = computed(() =>
  filteredProviderModels.value.length > 0 && filteredProviderModels.value.every(m => selectedModelSet.value.has(m.name)),
)
const isAllUpstreamModelsSelected = computed(() =>
  filteredUpstreamModels.value.length > 0 && filteredUpstreamModels.value.every(m => selectedModelSet.value.has(m.id)),
)

const pickerSections = computed(() => {
  const sections: Array<{
    key: string
    title: string
    count: number
    items: ModelPickerGroupItem[]
    showSelectAll: boolean
    allSelected: boolean
    disabled: boolean
    extraHint?: string
    onToggleAll?: () => void
    onSelect: (id: string) => void
  }> = []

  if (allCustomModels.value.length > 0) {
    sections.push({
      key: 'custom',
      title: t('ui.customModel'),
      count: allCustomModels.value.length,
      items: sortedCustomModels.value.map(id => ({ id, label: id, selected: selectedModelSet.value.has(id) })),
      showSelectAll: false,
      allSelected: false,
      disabled: false,
      onSelect: toggleModel,
    })
  }
  if (filteredProviderModels.value.length > 0) {
    sections.push({
      key: 'global',
      title: t('ui.providerModel'),
      count: filteredProviderModels.value.length,
      items: filteredProviderModels.value.map(m => ({
        id: m.name,
        label: m.name,
        subtitle: m.global_model_display_name || m.global_model_name,
        selected: selectedModelSet.value.has(m.name),
      })),
      showSelectAll: true,
      allSelected: isAllProviderModelsSelected.value,
      disabled: false,
      onToggleAll: toggleAllProviderModels,
      onSelect: toggleModel,
    })
  }
  if (filteredUpstreamModels.value.length > 0) {
    sections.push({
      key: 'upstream',
      title: t('ui.upstreamModels'),
      count: upstreamModelNames.value.length,
      items: filteredUpstreamModels.value.map(m => ({
        id: m.id,
        label: m.id,
        selected: selectedModelSet.value.has(m.id),
        formats: m.api_formats,
      })),
      showSelectAll: !isAutoFetchMode.value,
      allSelected: isAllUpstreamModelsSelected.value,
      disabled: isAutoFetchMode.value,
      extraHint: isAutoFetchMode.value ? t('ui.automaticSync') : undefined,
      onToggleAll: () => {
        selectedModels.value = toggleAllInArray(
          selectedModels.value,
          filteredUpstreamModels.value.map(m => m.id),
          isAllUpstreamModelsSelected.value,
        )
      },
      onSelect: (id) => {
        if (!isAutoFetchMode.value) toggleModel(id)
      },
    })
  }
  return sections
})

function toggleModel(modelId: string) {
  const idx = selectedModels.value.indexOf(modelId)
  if (idx === -1) {
    selectedModels.value.push(modelId)
    if (isAutoFetchMode.value && providerModelNamesSet.value.has(modelId) && !lockedModels.value.includes(modelId)) {
      lockedModels.value.push(modelId)
    }
  } else {
    selectedModels.value.splice(idx, 1)
    const lockIdx = lockedModels.value.indexOf(modelId)
    if (lockIdx !== -1) lockedModels.value.splice(lockIdx, 1)
  }
}

function toggleLock(modelId: string, event: Event) {
  event.stopPropagation()
  if (!selectedModels.value.includes(modelId)) return
  const idx = lockedModels.value.indexOf(modelId)
  if (idx === -1) lockedModels.value.push(modelId)
  else lockedModels.value.splice(idx, 1)
}

const isLocked = (modelId: string) => lockedModels.value.includes(modelId)

function addCustomModel() {
  const model = searchQuery.value.trim()
  if (!model || selectedModels.value.includes(model)) return
  selectedModels.value.push(model)
  if (!allKnownModels.value.has(model) && !allCustomModels.value.includes(model)) {
    allCustomModels.value.push(model)
  }
  searchQuery.value = ''
}

function toggleAllProviderModels() {
  const allNames = filteredProviderModels.value.map(m => m.name)
  const wasAllSelected = isAllProviderModelsSelected.value
  const newlySelected = wasAllSelected
    ? []
    : allNames.filter(name => !selectedModelSet.value.has(name))
  selectedModels.value = toggleAllInArray(selectedModels.value, allNames, wasAllSelected)
  if (wasAllSelected) {
    lockedModels.value = lockedModels.value.filter(id => !allNames.includes(id))
  } else if (isAutoFetchMode.value) {
    lockedModels.value = toggleAllInArray(lockedModels.value, newlySelected, false)
  }
}

async function loadProviderModels() {
  loadingProviderModels.value = true
  try {
    const response = await getProviderModels(props.providerId, { limit: 1000 })
    if (loadingCancelled) return
    allProviderModels.value = response.map(m => ({
      name: m.provider_model_name,
      display_name: m.global_model_display_name || m.global_model_name || m.provider_model_name,
      global_model_name: m.global_model_name,
      global_model_display_name: m.global_model_display_name,
    }))
  } catch {
    if (!loadingCancelled) showError(t('ui.failedToLoadProviderModels'), t('ui.error'))
  } finally {
    loadingProviderModels.value = false
  }
}

async function fetchUpstreamModels(forceRefresh = false) {
  if (!props.providerId || !props.apiKey) return
  try {
    fetchingUpstreamModels.value = true
    const result = await fetchCachedModels(props.providerId, props.apiKey.id, forceRefresh)
    if (loadingCancelled) return
    if (result.models.length > 0) {
      upstreamModels.value = result.models
      upstreamModelsLoaded.value = true
      const upstreamIds = new Set(result.models.map((m: UpstreamModel) => m.id))
      allCustomModels.value = allCustomModels.value.filter(m => !upstreamIds.has(m))
      if (result.warning) showWarning(result.warning, t('ui.failedToFetchSomeFormats'))
    } else if (result.error) {
      showError(result.error, t('ui.failedToFetchUpstreamModels'))
    }
  } finally {
    fetchingUpstreamModels.value = false
  }
}

async function refreshUpstreamModels() {
  await fetchUpstreamModels(true)
  if (upstreamModels.value.length > 0) {
    success(t('ui.upstreamModelsRefreshed'))
    collapsedGroups.value = new Set(['global', 'upstream', 'custom'])
  }
}

async function initializeDialogState(apiKey: EndpointAPIKey) {
  loadingCancelled = false
  const parsed = apiKey.allowed_models ? [...apiKey.allowed_models] : []
  selectedModels.value = [...parsed]
  initialSelectedModels.value = [...parsed]
  const locked = apiKey.locked_models ?? []
  lockedModels.value = [...locked]
  initialLockedModels.value = [...locked]
  searchQuery.value = ''
  upstreamModels.value = []
  upstreamModelsLoaded.value = false
  allCustomModels.value = []
  collapsedGroups.value = apiKey.auto_fetch_models ? new Set(['global', 'custom']) : new Set()

  await loadProviderModels()
  if (apiKey.auto_fetch_models) await fetchUpstreamModels()

  const upstreamIds = new Set(upstreamModels.value.map(m => m.id))
  allCustomModels.value = selectedModels.value.filter(
    m => !providerModelNamesSet.value.has(m) && !upstreamIds.has(m),
  )
}

watch([() => props.open, () => props.apiKey], async ([open, apiKey]) => {
  if (open && apiKey) await initializeDialogState(apiKey)
  else loadingCancelled = true
}, { immediate: true })

onUnmounted(() => {
  loadingCancelled = true
})

async function handleDialogUpdate(value: boolean) {
  if (!value && !(await confirmDiscard())) return
  if (!value) emit('close')
}

async function handleCancel() {
  if (!(await confirmDiscard())) return
  emit('close')
}

async function handleSave() {
  if (!props.apiKey) return
  saving.value = true
  try {
    const newAllowed: AllowedModels = selectedModels.value.length > 0 ? [...selectedModels.value] : null
    const newLocked = lockedModels.value.filter(m => selectedModels.value.includes(m))
    await updateProviderKey(props.apiKey.id, { allowed_models: newAllowed, locked_models: newLocked })
    success(t('ui.modelPermissionsUpdated'), t('ui.success'))
    emit('saved')
    emit('close')
  } catch (err: unknown) {
    showError(parseApiError(err, t('ui.failedToSave')), t('ui.error'))
  } finally {
    saving.value = false
  }
}
</script>
