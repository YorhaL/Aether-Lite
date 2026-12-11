<template>
  <Dialog
    :model-value="open"
    :title="editingGroup ? t('ui.editModelMapping') : t('ui.addModelMapping')"
    :description="editingGroup ? t('ui.editMappingSettings') : t('ui.mapProviderModelsToClientModels')"
    :icon="Tag"
    size="lg"
    @update:model-value="$emit('update:open', $event)"
  >
    <div class="space-y-4">
      <div class="space-y-1.5">
        <Label class="text-xs">{{ t('ui.clientModel') }}</Label>
        <Select
          :model-value="formData.modelId"
          :disabled="!!editingGroup"
          @update:model-value="formData.modelId = String($event)"
        >
          <SelectTrigger class="h-9">
            <SelectValue :placeholder="t('ui.selectAClientModel')" />
          </SelectTrigger>
          <SelectContent>
            <SelectItem
              v-for="model in models"
              :key="model.id"
              :value="model.id"
            >
              <div class="flex items-center gap-2">
                <span class="font-medium">{{ model.global_model_display_name || model.provider_model_name }}</span>
                <span class="text-xs text-muted-foreground font-mono">{{ model.provider_model_name }}</span>
              </div>
            </SelectItem>
          </SelectContent>
        </Select>
        <p class="text-xs text-muted-foreground">
          {{ t('ui.clientRequestsForThisModelAreRoutedToTheSelected') }}
        </p>
      </div>

      <div class="space-y-1.5">
        <Label class="text-xs">{{ t('ui.providerModel') }}</Label>
        <ModelPickerSearchBar
          v-model:search-query="searchQuery"
          :placeholder="t('ui.searchOrAddACustomProviderModel')"
          show-upstream-fetch
          :upstream-loaded="upstreamModelsLoaded"
          :fetching="fetchingUpstreamModels"
          @fetch-upstream="fetchUpstreamModels(true)"
        >
          <template #badge>
            <span
              v-if="selectedNames.length === 0"
              class="h-7 px-2.5 text-xs rounded-md flex items-center bg-muted text-muted-foreground shrink-0"
            > {{ t('ui.notSelected') }} </span>
            <span
              v-else
              class="h-7 px-2.5 text-xs rounded-md flex items-center bg-primary/10 text-primary shrink-0"
            > {{ t('ui.selected') }} {{ selectedNames.length }} {{ t('ui.items3a11681') }} </span>
          </template>
        </ModelPickerSearchBar>

        <div class="border rounded-lg overflow-hidden">
          <div class="min-h-60 max-h-80 overflow-y-auto">
            <div
              v-if="loadingModels"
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
                  @click="addCustomName"
                >
                  <div class="flex items-center gap-2">
                    <Plus class="w-4 h-4 text-muted-foreground" />
                    <span class="text-sm font-mono">{{ searchQuery }}</span>
                  </div>
                  <span class="text-xs text-muted-foreground">{{ t('ui.addCustomProviderModel') }}</span>
                </div>
              </div>

              <ModelPickerGroup
                v-if="customNames.length > 0"
                :title="t('ui.customModel')"
                :count="customNames.length"
                :items="customPickerItems"
                :collapsed="collapsedGroups.has('custom')"
                @toggle-collapse="collapsedGroups = toggleCollapsedGroup(collapsedGroups, 'custom')"
                @select-item="toggleName($event.id)"
              />

              <ModelPickerGroup
                v-if="filteredUpstreamModels.length > 0"
                :title="t('ui.upstreamModels')"
                :count="upstreamModelNames.length"
                :items="upstreamPickerItems"
                :collapsed="collapsedGroups.has('upstream')"
                show-select-all
                :all-selected="isAllUpstreamModelsSelected"
                @toggle-collapse="collapsedGroups = toggleCollapsedGroup(collapsedGroups, 'upstream')"
                @toggle-all="toggleAllUpstreamModels"
                @select-item="toggleName($event.id)"
              />

              <div
                v-if="showEmptyState"
                class="flex flex-col items-center justify-center py-12 text-muted-foreground"
              >
                <Tag class="w-10 h-10 mb-2 opacity-30" />
                <p class="text-sm">
                  {{ searchQuery ? t('ui.noMatchingResults') : t('ui.noModelsAvailableToSelect') }}
                </p>
                <p class="text-xs mt-1">
                  {{ t('ui.enterAModelNameToAddACustomProviderModel') }}
                </p>
              </div>
            </template>
          </div>
        </div>
      </div>

      <div class="space-y-3 border-t border-border/60 pt-4">
        <div class="flex flex-col gap-1.5 sm:flex-row sm:items-start sm:justify-between sm:gap-4">
          <div class="min-w-0 space-y-0.5">
            <h3 class="text-sm font-medium text-foreground">
              {{ t('ui.appliesTo') }}
            </h3>
            <p class="text-xs text-muted-foreground">
              {{ t('providers.modelMapping.scope.matchHelp') }}
            </p>
          </div>
          <span class="max-w-full break-words text-left text-xs text-muted-foreground sm:max-w-[55%] sm:text-right">
            {{ mappingScopeSummary }}
          </span>
        </div>

        <div class="grid gap-4 sm:grid-cols-2">
          <div class="min-w-0 space-y-1.5">
            <Label class="text-xs">{{ t('ui.applicableEndpoints') }}</Label>
            <MultiSelect
              v-model="selectedEndpointIds"
              :options="endpointOptions"
              :placeholder="t('providers.modelMapping.scope.allEndpoints')"
              :empty-text="t('ui.noEndpoints')"
              :no-results-text="t('ui.noEndpointsFound')"
              trigger-class="h-9 rounded-md"
              :search-threshold="4"
            />
            <p class="text-xs leading-5 text-muted-foreground">
              {{ t('providers.modelMapping.scope.endpointHelp') }}
            </p>
          </div>

          <div class="min-w-0 space-y-1.5">
            <Label class="text-xs">{{ t('ui.applicableRequests') }}</Label>
            <div
              class="flex min-h-9 w-full flex-wrap gap-1 rounded-md bg-muted/50 p-1"
              role="radiogroup"
              :aria-label="t('ui.applicableRequests')"
            >
              <Button
                v-for="option in requestScopeOptions"
                :key="option.value"
                type="button"
                size="sm"
                :variant="requestScopeValue === option.value ? 'secondary' : 'ghost'"
                class="h-7 min-w-0 flex-1 basis-[9rem] px-2.5"
                role="radio"
                :aria-checked="requestScopeValue === option.value"
                :title="option.label"
                @click="handleRequestScopeChange(option.value)"
              >
                <span class="truncate">{{ option.label }}</span>
              </Button>
            </div>
            <p class="text-xs leading-5 text-muted-foreground">
              {{ requestScopeDescription }}
            </p>
          </div>
        </div>
      </div>
    </div>

    <template #footer>
      <Button
        variant="outline"
        @click="$emit('update:open', false)"
      >
        {{ t('common.cancel') }}
      </Button>
      <Button
        :disabled="submitting || !formData.modelId || selectedNames.length === 0"
        @click="handleSubmit"
      >
        <Loader2
          v-if="submitting"
          class="w-4 h-4 mr-2 animate-spin"
        />
        {{ editingGroup ? t('ui.saveMapping') : t('ui.addMapping') }}
      </Button>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Loader2, Plus, Tag } from 'lucide-vue-next'
import { Button, Dialog, Label, Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui'
import MultiSelect from '@/components/common/MultiSelect.vue'
import { useToast } from '@/composables/useToast'
import { useI18n } from '@/i18n'
import { parseApiError } from '@/utils/errorParser'
import type { Model, ProviderEndpoint, ProviderModelAlias, UpstreamModel } from '@/api/endpoints'
import { updateModel } from '@/api/endpoints/models'
import { useUpstreamModelsCache } from '../composables/useUpstreamModelsCache'
import {
  ALL_REQUESTS_SCOPE_VALUE,
  COMPACT_REQUEST_SCOPE_VALUE,
  formatModelMappingEndpointLabel,
  formatModelMappingRequestScope,
  modelMappingEndpointScopeSupportsSessionCompaction,
  modelMappingOperationsFromScopeValue,
  modelMappingRequestScopeOptions,
  modelMappingRequestScopeValue,
  normalizeModelMappingOperations,
} from '../utils/modelMappingScope'
import ModelPickerSearchBar from './ModelPickerSearchBar.vue'
import ModelPickerGroup, { type ModelPickerGroupItem } from './ModelPickerGroup.vue'
import {
  createRequestScopeLabels,
  filterOutAliasGroup,
  normalizeStringList,
  sortStringsByQueryMatch,
  toggleAllInArray,
  toggleCollapsedGroup,
} from './model-picker-helpers'

export interface AliasGroup {
  model: Model
  /** @deprecated */
  apiFormatsKey: string
  /** @deprecated */
  apiFormats: string[]
  endpointIdsKey: string
  endpointIds: string[]
  operationsKey: string
  operations: string[]
  aliases: ProviderModelAlias[]
}

const props = defineProps<{
  open: boolean
  providerId: string
  /** @deprecated */
  providerApiFormats?: string[]
  endpoints?: ProviderEndpoint[]
  models: Model[]
  editingGroup?: AliasGroup | null
  preselectedModelId?: string | null
  hasAutoFetchKey?: boolean
}>()

const emit = defineEmits<{
  'update:open': [value: boolean]
  'saved': []
}>()

const { t } = useI18n()
const { error: showError, success: showSuccess, warning: showWarning } = useToast()
const { fetchModels: fetchCachedModels } = useUpstreamModelsCache()

const submitting = ref(false)
const loadingModels = ref(false)
const fetchingUpstreamModels = ref(false)
const upstreamModelsLoaded = ref(false)
const searchQuery = ref('')
const collapsedGroups = ref<Set<string>>(new Set())
const upstreamModels = ref<UpstreamModel[]>([])
const formData = ref({ modelId: '' })
const selectedNames = ref<string[]>([])
const selectedEndpointIds = ref<string[]>([])
const selectedOperations = ref<string[]>([])
const allCustomNames = ref<string[]>([])

const endpointOptions = computed(() => {
  const endpoints = props.endpoints ?? []
  return endpoints.map(endpoint => ({
    value: endpoint.id,
    label: formatModelMappingEndpointLabel(endpoint, endpoints),
  }))
})

const normalizedSelectedEndpointIds = computed(() => {
  const selected = normalizeStringList(selectedEndpointIds.value)
  return selected.length > 0 ? selected : undefined
})

const sessionCompactionScopeAvailable = computed(() =>
  modelMappingEndpointScopeSupportsSessionCompaction(normalizedSelectedEndpointIds.value, props.endpoints ?? []),
)

const endpointScopeSummary = computed(() => {
  const selected = normalizedSelectedEndpointIds.value
  if (!selected?.length) return t('providers.modelMapping.scope.allEndpoints')
  if (selected.length === 1) {
    return endpointOptions.value.find(option => option.value === selected[0])?.label
      ?? t('providers.modelMapping.scope.endpointCount', { count: 1 })
  }
  return t('providers.modelMapping.scope.endpointCount', { count: selected.length })
})

const requestScopeLabels = computed(() => createRequestScopeLabels(t))
const normalizedSelectedOperations = computed(() => {
  const selected = normalizeModelMappingOperations(selectedOperations.value)
  return selected.length > 0 ? selected : undefined
})
const mappingScopeSummary = computed(() =>
  `${endpointScopeSummary.value} · ${formatModelMappingRequestScope(normalizedSelectedOperations.value, requestScopeLabels.value)}`,
)
const requestScopeValue = computed(() => modelMappingRequestScopeValue(selectedOperations.value))
const requestScopeOptions = computed(() =>
  modelMappingRequestScopeOptions(
    selectedOperations.value,
    { sessionCompaction: sessionCompactionScopeAvailable.value },
    requestScopeLabels.value,
  ),
)
const requestScopeDescription = computed(() => {
  if (requestScopeValue.value === ALL_REQUESTS_SCOPE_VALUE) {
    return sessionCompactionScopeAvailable.value
      ? t('providers.modelMapping.scope.allRequestsDescription')
      : t('providers.modelMapping.scope.allRequestsDefaultDescription')
  }
  if (requestScopeValue.value === COMPACT_REQUEST_SCOPE_VALUE) {
    return t('providers.modelMapping.scope.sessionCompactionDescription')
  }
  return t('providers.modelMapping.scope.customOperationsDescription', {
    operations: normalizeModelMappingOperations(selectedOperations.value).join(', '),
  })
})

watch([() => props.endpoints, () => selectedEndpointIds.value], () => normalizeUnavailableSessionCompactionScope(), { deep: true })

const upstreamModelNames = computed(() => Array.from(new Set(upstreamModels.value.map(m => m.id))).sort())
const upstreamNameSet = computed(() => new Set(upstreamModelNames.value))
const selectedNameSet = computed(() => new Set(selectedNames.value))
const customNames = computed(() => allCustomNames.value.filter(name => !upstreamNameSet.value.has(name)))
const sortedCustomNames = computed(() => sortStringsByQueryMatch(customNames.value, searchQuery.value))

const canAddAsCustom = computed(() => {
  const search = searchQuery.value.trim()
  return Boolean(search)
    && !selectedNameSet.value.has(search)
    && !allCustomNames.value.includes(search)
    && !upstreamNameSet.value.has(search)
})

const filteredUpstreamModels = computed(() => {
  const query = searchQuery.value.trim().toLowerCase()
  return query ? upstreamModelNames.value.filter(name => name.toLowerCase().includes(query)) : upstreamModelNames.value
})

const customPickerItems = computed<ModelPickerGroupItem[]>(() =>
  sortedCustomNames.value.map(name => ({ id: name, label: name, selected: selectedNameSet.value.has(name) })),
)
const upstreamPickerItems = computed<ModelPickerGroupItem[]>(() =>
  filteredUpstreamModels.value.map(name => ({ id: name, label: name, selected: selectedNameSet.value.has(name) })),
)
const showEmptyState = computed(() => filteredUpstreamModels.value.length === 0 && customNames.value.length === 0)
const isAllUpstreamModelsSelected = computed(() =>
  filteredUpstreamModels.value.length > 0 && filteredUpstreamModels.value.every(name => selectedNameSet.value.has(name)),
)

function toggleName(name: string) {
  const idx = selectedNames.value.indexOf(name)
  if (idx === -1) selectedNames.value.push(name)
  else selectedNames.value.splice(idx, 1)
}

function addCustomName() {
  const name = searchQuery.value.trim()
  if (!name || selectedNames.value.includes(name)) return
  selectedNames.value.push(name)
  if (!upstreamNameSet.value.has(name) && !allCustomNames.value.includes(name)) {
    allCustomNames.value.push(name)
  }
  searchQuery.value = ''
}

function toggleAllUpstreamModels() {
  selectedNames.value = toggleAllInArray(selectedNames.value, filteredUpstreamModels.value, isAllUpstreamModelsSelected.value)
}

function listOverlap(
  left: string[] | undefined,
  right: string[] | undefined,
  normalizer: (values: string[] | undefined) => string[] = normalizeStringList,
): boolean {
  const leftValues = normalizer(left)
  const rightValues = normalizer(right)
  if (leftValues.length === 0 || rightValues.length === 0) return true
  const rightSet = new Set(rightValues)
  return leftValues.some(value => rightSet.has(value))
}

function findDuplicateNames(
  existingAliases: ProviderModelAlias[],
  names: string[],
  endpointIds: string[] | undefined,
  operations: string[] | undefined,
): string[] {
  const duplicates = new Set<string>()
  for (const rawName of names) {
    const name = rawName.trim()
    if (!name) continue
    if (existingAliases.some(alias =>
      alias.name === name
      && listOverlap(alias.endpoint_ids, endpointIds)
      && listOverlap(alias.api_formats, undefined)
      && listOverlap(alias.operations, operations, normalizeModelMappingOperations),
    )) {
      duplicates.add(name)
    }
  }
  return Array.from(duplicates)
}

async function fetchUpstreamModels(forceRefresh = false) {
  if (!props.providerId) return
  try {
    loadingModels.value = true
    fetchingUpstreamModels.value = true
    const result = await fetchCachedModels(props.providerId, undefined, forceRefresh)
    if (result.models.length > 0) {
      upstreamModels.value = result.models
      upstreamModelsLoaded.value = true
      const upstreamIds = new Set(result.models.map(m => m.id))
      const mergedCustom = new Set([...allCustomNames.value, ...selectedNames.value.filter(name => !upstreamIds.has(name))])
      allCustomNames.value = Array.from(mergedCustom).filter(name => !upstreamIds.has(name))
    }
    if (result.warning) showWarning(result.warning, t('ui.failedToFetchSomeFormats'))
    if (result.error) showError(result.error, t('ui.failedToFetchUpstreamModels'))
  } catch (err: unknown) {
    showError(parseApiError(err, t('ui.failedToFetchUpstreamModelList')), t('ui.error'))
  } finally {
    loadingModels.value = false
    fetchingUpstreamModels.value = false
  }
}

watch(() => props.open, async (isOpen) => {
  if (!isOpen) return
  initForm()
  if (props.hasAutoFetchKey) await fetchUpstreamModels()
}, { immediate: true })

function initForm() {
  if (props.editingGroup) {
    formData.value = { modelId: props.editingGroup.model.id }
    const existingNames = props.editingGroup.aliases.map(a => a.name)
    selectedNames.value = [...existingNames]
    selectedEndpointIds.value = normalizeStringList(props.editingGroup.endpointIds)
    selectedOperations.value = normalizeModelMappingOperations(props.editingGroup.operations)
    allCustomNames.value = [...existingNames]
  } else {
    formData.value = { modelId: props.preselectedModelId || '' }
    selectedNames.value = []
    selectedEndpointIds.value = []
    selectedOperations.value = []
    allCustomNames.value = []
  }
  searchQuery.value = ''
  upstreamModels.value = []
  upstreamModelsLoaded.value = false
  collapsedGroups.value = new Set()
  normalizeUnavailableSessionCompactionScope()
}

function handleRequestScopeChange(value: string) {
  if (value === COMPACT_REQUEST_SCOPE_VALUE && !sessionCompactionScopeAvailable.value) return
  selectedOperations.value = modelMappingOperationsFromScopeValue(value) ?? []
}

function normalizeUnavailableSessionCompactionScope() {
  if (!props.endpoints?.length) return
  if (requestScopeValue.value === COMPACT_REQUEST_SCOPE_VALUE && !sessionCompactionScopeAvailable.value) {
    selectedOperations.value = []
  }
}

async function handleSubmit() {
  if (submitting.value || !formData.value.modelId || selectedNames.value.length === 0) return
  submitting.value = true
  try {
    const targetModel = props.models.find(m => m.id === formData.value.modelId)
    if (!targetModel) {
      showError(t('ui.modelNotFound'), t('ui.error'))
      return
    }

    const currentAliases = targetModel.provider_model_mappings || []
    const nextEndpointIds = normalizedSelectedEndpointIds.value
    const nextOperations = normalizedSelectedOperations.value
    const baseAliases = props.editingGroup ? filterOutAliasGroup(currentAliases, props.editingGroup) : currentAliases

    const duplicates = findDuplicateNames(baseAliases, selectedNames.value, nextEndpointIds, nextOperations)
    if (duplicates.length > 0) {
      showError(t('providers.migration.theseMappingNamesAlreadyExistdcbf0a', { value: String(duplicates.join(', ')) }), t('ui.error'))
      return
    }

    const addedAliases: ProviderModelAlias[] = selectedNames.value.map((name) => ({
      name: name.trim(),
      priority: 1,
      ...(nextEndpointIds?.length ? { endpoint_ids: nextEndpointIds } : {}),
      ...(nextOperations?.length ? { operations: nextOperations } : {}),
    }))

    await updateModel(props.providerId, targetModel.id, {
      provider_model_mappings: [...baseAliases, ...addedAliases],
    })
    showSuccess(props.editingGroup ? t('ui.mappingGroupUpdated') : t('ui.mappingAdded'))
    emit('update:open', false)
    emit('saved')
  } catch (err: unknown) {
    showError(parseApiError(err, t('ui.operationFailed')), t('ui.error'))
  } finally {
    submitting.value = false
  }
}
</script>
