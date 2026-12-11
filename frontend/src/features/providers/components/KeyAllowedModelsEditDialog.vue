<template>
  <Dialog
    :model-value="open"
    :title="apiKey?.name ? t('ui.modelPermissionsValue', { name: apiKey.name }) : t('guide.nav.concepts.modelPermission')"
    :description="autoFetch ? t('ui.automaticModeAllowsOnlySelectedModelsLockedModelsAreRetained') : t('ui.allowAccessToSelectedModelsSelectNoneToAllowAll')"
    :icon="Shield"
    size="2xl"
    @update:model-value="!$event && handleCancel()"
  >
    <ModelPicker
      v-model:selected="selected"
      v-model:search="search"
      v-model:collapsed="collapsed"
      :placeholder="t('ui.searchModelsOrAddACustomModel')"
      :sections="sections"
      :loading="loadingProviderModels"
      :upstream="apiKey ? { providerId, apiKeyId: apiKey.id, auto: autoFetch, readonly: autoFetch } : undefined"
      :seed="seed"
      :known="providerNames"
      :custom-label="t('ui.addCustomModel')"
      :empty-icon="Shield"
      :empty-text="t('ui.noModelsAvailableToSelect')"
      @refreshed="success(t('ui.upstreamModelsRefreshed')); collapsed = ['global', 'upstream', 'custom']"
    >
      <template #badge>
        <span
          class="h-7 px-2.5 text-xs rounded-md flex items-center shrink-0"
          :class="selected.length ? 'bg-primary/10 text-primary' : autoFetch ? 'bg-amber-500/10 text-amber-600 dark:text-amber-400' : 'bg-muted text-muted-foreground'"
        >{{ selected.length ? `${t('ui.selected')} ${selected.length} ${t('ui.items3a11681')}` : autoFetch ? t('ui.noModelsSelected') : t('ui.allModels') }}</span>
      </template>
      <template #item-extra="{ item }">
        <button
          v-if="item.selected"
          type="button"
          class="p-1 rounded hover:bg-muted-foreground/10 transition-colors shrink-0 text-muted-foreground"
          :title="locked.includes(item.id) ? t('ui.lockedClickToUnlock') : t('ui.lockToRetainDuringRefresh')"
          @click.stop="locked = toggleIn(locked, item.id)"
        >
          <component
            :is="locked.includes(item.id) ? Lock : LockOpen"
            class="w-3.5 h-3.5"
          />
        </button>
      </template>
    </ModelPicker>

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
import { Lock, LockOpen, Shield } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import { Button, Dialog } from '@/components/ui'
import { useToast } from '@/composables/useToast'
import { useDiscardConfirm } from '@/composables/useDiscardConfirm'
import { parseApiError } from '@/utils/errorParser'
import { getProviderModels, updateProviderKey, type EndpointAPIKey, type Model } from '@/api/endpoints'
import { toggleAllIn, toggleIn } from '../utils/modelMappingScope'
import ModelPicker, { type PickerSection } from './ModelPicker.vue'

const props = defineProps<{ open: boolean; apiKey: EndpointAPIKey | null; providerId: string }>()
const emit = defineEmits<{ close: []; saved: [] }>()

const { t } = useI18n()
const { success, error: showError } = useToast()
const { confirmDiscard } = useDiscardConfirm(() => hasChanges.value)

const saving = ref(false)
const loadingProviderModels = ref(false)
let cancelled = false

const search = ref('')
const collapsed = ref<string[]>([])
const providerModels = ref<Model[]>([])
const selected = ref<string[]>([])
const locked = ref<string[]>([])
const initial = ref({ selected: [] as string[], locked: [] as string[] })
const seed = ref<string[]>([])

const autoFetch = computed(() => props.apiKey?.auto_fetch_models ?? false)
const setKey = (ids: string[]) => [...ids].sort().join()
// Locks only count for selected models (save drops the rest), so compare the effective sets.
const effectiveLocks = (locks: string[], chosen: string[]) => setKey(locks.filter(id => chosen.includes(id)))
const hasChanges = computed(() => setKey(selected.value) !== setKey(initial.value.selected)
  || effectiveLocks(locked.value, selected.value) !== effectiveLocks(initial.value.locked, initial.value.selected))

const providerNames = computed(() => providerModels.value.map(model => model.provider_model_name))
const sections = computed<PickerSection[]>(() => {
  const query = search.value.trim().toLowerCase()
  const matches = providerModels.value.filter(model =>
    [model.provider_model_name, model.global_model_display_name, model.global_model_name].some(field => (field || '').toLowerCase().includes(query)))
  const ids = matches.map(model => model.provider_model_name)
  const allSelected = ids.length > 0 && ids.every(id => selected.value.includes(id))
  // In auto-fetch mode, selected provider models are locked so upstream refreshes keep them.
  const select = (picked: string[]) => {
    const added = picked.filter(id => !selected.value.includes(id))
    selected.value = toggleAllIn(selected.value, picked, picked.every(id => selected.value.includes(id)))
    // Deselecting a model drops its lock, as before.
    locked.value = locked.value.filter(id => selected.value.includes(id))
    if (autoFetch.value) locked.value = toggleAllIn(locked.value, added, false)
  }
  return [{
    key: 'global', title: t('ui.providerModel'), count: ids.length, allSelected,
    items: matches.map(model => ({
      id: model.provider_model_name,
      label: model.provider_model_name,
      subtitle: model.global_model_display_name || model.global_model_name || '',
      selected: selected.value.includes(model.provider_model_name),
    })),
    select: id => select([id]),
    toggleAll: () => select(ids),
  }]
})

// Locks only apply to selected models.

watch([() => props.open, () => props.apiKey], async ([open, apiKey]) => {
  cancelled = !(open && apiKey)
  if (!open || !apiKey) return
  selected.value = [...apiKey.allowed_models ?? []]
  locked.value = [...apiKey.locked_models ?? []]
  initial.value = { selected: [...selected.value], locked: [...locked.value] }
  seed.value = [...selected.value]
  search.value = ''
  collapsed.value = apiKey.auto_fetch_models ? ['global', 'custom'] : []
  loadingProviderModels.value = true
  try {
    const models = await getProviderModels(props.providerId, { limit: 1000 })
    if (!cancelled) providerModels.value = models
  } catch {
    if (!cancelled) showError(t('ui.failedToLoadProviderModels'), t('ui.error'))
  } finally {
    loadingProviderModels.value = false
  }
}, { immediate: true })

onUnmounted(() => { cancelled = true })

async function handleCancel() {
  if (await confirmDiscard()) emit('close')
}

async function handleSave() {
  if (!props.apiKey) return
  saving.value = true
  try {
    await updateProviderKey(props.apiKey.id, {
      allowed_models: selected.value.length > 0 ? [...selected.value] : null,
      locked_models: locked.value.filter(id => selected.value.includes(id)),
    })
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
