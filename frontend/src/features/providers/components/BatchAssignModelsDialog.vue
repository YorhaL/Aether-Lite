<template>
  <Dialog
    :model-value="open"
    :title="providerName ? t('ui.manageModelsInBulkValue', { name: providerName }) : t('ui.manageModelsInBulk')"
    :description="t('ui.selectedModelsAreLinkedToThisProviderDeselectingAModel')"
    :icon="Layers"
    size="2xl"
    @update:model-value="!$event && handleClose()"
  >
    <ModelPicker
      v-model:search="search"
      :placeholder="t('ui.searchModelscd01488')"
      :sections="sections"
      :loading="loadingGlobalModels"
      :collapsible="false"
      :empty-icon="Layers"
      :empty-text="t('ui.noGlobalModelsAvailable')"
      :empty-hint="t('ui.createAGlobalModelInTheModelCatalogFirst')"
      item-test-id-prefix="batch-assign-model-"
    >
      <template #actions>
        <DropdownMenu :modal="false">
          <DropdownMenuTrigger as-child>
            <Button
              variant="ghost"
              size="icon"
              class="h-9 w-9 shrink-0"
              :disabled="loadingGlobalModels || loadingKeys || matching || keys.length === 0"
              :title="loadingKeys ? t('ui.loadingKeysdb73a97') : keys.length ? t('ui.selectAKeyToMatchGlobalModelsWithTheSame') : t('ui.noKeysAvailableForMatching')"
              :aria-label="t('ui.matchByKey')"
            >
              <component
                :is="loadingKeys || matching ? Loader2 : ListChecks"
                class="w-4 h-4"
                :class="{ 'animate-spin': loadingKeys || matching }"
              />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent
            align="end"
            class="w-72 max-h-80 overflow-y-auto"
          >
            <DropdownMenuItem
              v-for="key in keys"
              :key="key.id"
              class="flex-col items-start gap-0.5"
              :disabled="matching"
              @select="matchFromKey(key)"
            >
              <span class="w-full truncate font-medium">{{ keyLabel(key) }}</span>
              <span
                v-if="key.name"
                class="w-full truncate text-xs text-muted-foreground"
              >{{ key.api_key_masked || key.id.slice(0, 8) }}</span>
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <Button
          variant="outline"
          size="sm"
          class="shrink-0 gap-1.5"
          data-testid="batch-assign-create-model"
          @click="createModelDialogOpen = true"
        >
          <Plus class="w-4 h-4" /> {{ t('ui.createModel') }}
        </Button>
      </template>
    </ModelPicker>

    <!-- Mounted unconditionally: GlobalModelFormDialog loads its catalog when `open` changes. -->
    <GlobalModelFormDialog
      :open="createModelDialogOpen"
      :z-index="70"
      @update:open="createModelDialogOpen = $event"
      @success="loadGlobalModels"
    />

    <template #footer>
      <div class="flex items-center justify-between w-full">
        <p class="text-xs text-muted-foreground">
          {{ changeCount ? t('ui.valueChangesToSave', { count: changeCount }) : '' }}
        </p>
        <div class="flex items-center gap-2">
          <Button
            :disabled="!changeCount || saving"
            @click="handleSave"
          >
            <Loader2
              v-if="saving"
              class="w-4 h-4 mr-1 animate-spin"
            />
            {{ saving ? t('ui.saving') : t('ui.save') }}
          </Button>
          <Button
            variant="outline"
            @click="handleClose"
          >
            {{ t('ui.close') }}
          </Button>
        </div>
      </div>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Layers, ListChecks, Loader2, Plus } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import Dialog from '@/components/ui/dialog/Dialog.vue'
import Button from '@/components/ui/button.vue'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui'
import GlobalModelFormDialog from '@/features/models/components/GlobalModelFormDialog.vue'
import { useToast } from '@/composables/useToast'
import { useDiscardConfirm } from '@/composables/useDiscardConfirm'
import { parseApiError } from '@/utils/errorParser'
import { getGlobalModels, type GlobalModelResponse } from '@/api/endpoints/global-models'
import { batchAssignModelsToProvider, deleteModel, getProviderKeys, getProviderModels, type EndpointAPIKey, type Model } from '@/api/endpoints'
import { fetchUpstreamModels } from '../composables/useUpstreamModelsCache'
import { toggleAllIn, toggleIn } from '../utils/modelMappingScope'
import ModelPicker, { type PickerSection } from './ModelPicker.vue'

const props = defineProps<{ open: boolean; providerId: string; providerName?: string }>()
const emit = defineEmits<{ 'update:open': [value: boolean]; changed: [] }>()

const { t } = useI18n()
const { error: showError, success, warning: showWarning } = useToast()
const { confirmDiscard } = useDiscardConfirm(() => changeCount.value > 0)

const loadingGlobalModels = ref(false)
const loadingKeys = ref(false)
const saving = ref(false)
const matching = ref(false)
const createModelDialogOpen = ref(false)
const search = ref('')
const globalModels = ref<GlobalModelResponse[]>([])
const existing = ref<Model[]>([])
const keys = ref<EndpointAPIKey[]>([])
const selected = ref<string[]>([])
const initial = ref<string[]>([])

const toAdd = computed(() => selected.value.filter(id => !initial.value.includes(id)))
const toRemove = computed(() => initial.value.filter(id => !selected.value.includes(id)))
const changeCount = computed(() => toAdd.value.length + toRemove.value.length)
const keyLabel = (key: EndpointAPIKey) => key.name || key.api_key_masked || key.id.slice(0, 8)

// Saved associations that are still checked float to the top; everything else stays in name order.
const filtered = computed(() => {
  const query = search.value.toLowerCase().trim()
  const pinned = (model: GlobalModelResponse) => (initial.value.includes(model.id) && selected.value.includes(model.id) ? 0 : 1)
  const name = (model: GlobalModelResponse) => (model.display_name || model.name || '').toLowerCase()
  return globalModels.value
    .filter(model => !query || model.name.toLowerCase().includes(query) || model.display_name.toLowerCase().includes(query))
    .sort((a, b) => pinned(a) - pinned(b) || name(a).localeCompare(name(b)))
})

const sections = computed<PickerSection[]>(() => {
  const ids = filtered.value.map(model => model.id)
  const allSelected = ids.length > 0 && ids.every(id => selected.value.includes(id))
  return [{
    key: 'global', title: t('ui.globalModel'), count: ids.length, allSelected,
    items: filtered.value.map(model => ({ id: model.id, label: model.display_name, subtitle: model.name, selected: selected.value.includes(model.id) })),
    select: (id) => { selected.value = toggleIn(selected.value, id) },
    toggleAll: () => { selected.value = toggleAllIn(selected.value, ids, allSelected) },
  }]
})

async function matchFromKey(key: EndpointAPIKey) {
  if (matching.value) return
  matching.value = true
  try {
    const result = await fetchUpstreamModels(props.providerId, key.id, true)
    if (!props.open) return
    if (result.warning) showWarning(t('providers.migration.someFormatsCouldNotBe4b64a3', { value: result.warning }))
    if (result.models.length === 0) {
      if (result.error) showError(result.error, t('ui.failedToFetchUpstreamModels'))
      else showWarning(t('ui.thisKeyReturnedNoAvailableModels'))
      return
    }
    const upstreamIds = new Set(result.models.map(model => model.id.trim()))
    const matched = globalModels.value.filter(model => upstreamIds.has(model.name.trim())).map(model => model.id)
    if (matched.length === 0) return showWarning(t('ui.noGlobalModelsMatchThisKeyUpstreamModelIds'))
    const isNew = matched.some(id => !selected.value.includes(id))
    selected.value = toggleAllIn(selected.value, matched, false)
    search.value = ''
    success(isNew
      ? t('providers.migration.selectedMatchingModelsFor0d8ce1', { value: keyLabel(key), value_2: String(matched.length) })
      : t('providers.migration.matchingModelsAreAlreadySelected529aca', { value: String(matched.length) }))
  } catch (err: unknown) {
    showError(parseApiError(err, t('ui.failedToMatchModelsAutomatically')), t('ui.error'))
  } finally {
    matching.value = false
  }
}

async function handleClose() {
  if (await confirmDiscard()) emit('update:open', false)
}

async function handleSave() {
  if (!changeCount.value || saving.value) return
  saving.value = true
  let succeeded = 0
  const errors: string[] = []
  for (const globalModelId of toRemove.value) {
    const model = existing.value.find(item => item.global_model_id === globalModelId)
    if (!model) continue
    try {
      await deleteModel(props.providerId, model.id)
      succeeded++
    } catch (err: unknown) {
      errors.push(parseApiError(err, t('ui.failedToRemove')))
    }
  }
  if (toAdd.value.length > 0) {
    try {
      const result = await batchAssignModelsToProvider(props.providerId, toAdd.value)
      succeeded += result.success.length
      errors.push(...result.errors.map(error => error.error))
    } catch (err: unknown) {
      errors.push(parseApiError(err, t('ui.failedToAddGlobalModelsInBulk')))
    }
  }
  if (succeeded > 0) success(t('providers.migration.processedModelsSuccessfullyef5475', { value: String(succeeded) }))
  if (errors.length > 0) {
    showError(t('providers.migration.someOperationsFailed6e0167', { value: errors.slice(0, 3).join(', '), value_2: errors.length > 3 ? '...' : '' }), t('ui.warning'))
  }
  saving.value = false
  emit('changed')
  emit('update:open', false)
}

async function loadGlobalModels() {
  loadingGlobalModels.value = true
  globalModels.value = await load(async () => (await getGlobalModels({ limit: 1000 })).models, t('ui.failedToLoadGlobalModels'))
  loadingGlobalModels.value = false
}

/** Loads one list, reporting a failure with its own message and falling back to empty. */
async function load<T>(request: () => Promise<T[]>, failure: string): Promise<T[]> {
  try {
    return await request()
  } catch (err: unknown) {
    showError(parseApiError(err, failure), t('ui.error'))
    return []
  }
}

watch(() => props.open, async (isOpen) => {
  search.value = ''
  selected.value = initial.value = []
  createModelDialogOpen.value = false
  if (!isOpen || !props.providerId) return
  loadingKeys.value = true
  const [, linked, providerKeys] = await Promise.all([
    loadGlobalModels(),
    load(() => getProviderModels(props.providerId), t('ui.failedToLoadLinkedModels')),
    load(() => getProviderKeys(props.providerId), t('ui.failedToLoadKeys')),
  ])
  existing.value = linked
  keys.value = providerKeys
  loadingKeys.value = false
  initial.value = linked.map(model => model.global_model_id).filter((id): id is string => !!id)
  selected.value = [...initial.value]
}, { immediate: true })
</script>
