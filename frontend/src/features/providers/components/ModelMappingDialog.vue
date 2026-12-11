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
          :model-value="modelId"
          :disabled="!!editingGroup"
          @update:model-value="modelId = String($event)"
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
        <ModelPicker
          v-model:selected="selected"
          :placeholder="t('ui.searchOrAddACustomProviderModel')"
          :upstream="{ providerId, auto: !!hasAutoFetchKey }"
          :seed="seed"
          :custom-label="t('ui.addCustomProviderModel')"
          :empty-icon="Tag"
          :empty-text="t('ui.noModelsAvailableToSelect')"
          :empty-hint="t('ui.enterAModelNameToAddACustomProviderModel')"
          list-class="min-h-60 max-h-80"
        >
          <template #badge>
            <span
              class="h-7 px-2.5 text-xs rounded-md flex items-center shrink-0"
              :class="selected.length ? 'bg-primary/10 text-primary' : 'bg-muted text-muted-foreground'"
            >{{ selected.length ? `${t('ui.selected')} ${selected.length} ${t('ui.items3a11681')}` : t('ui.notSelected') }}</span>
          </template>
        </ModelPicker>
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
            {{ formatEndpointScope(endpointIds, endpointList) }} · {{ formatRequestScope(operations) }}
          </span>
        </div>

        <div class="grid gap-4 sm:grid-cols-2">
          <div class="min-w-0 space-y-1.5">
            <Label class="text-xs">{{ t('ui.applicableEndpoints') }}</Label>
            <MultiSelect
              v-model="endpointIds"
              :options="endpointList.map(endpoint => ({ value: endpoint.id, label: formatEndpointLabel(endpoint, endpointList) }))"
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
                v-for="option in scopeOptions"
                :key="option.label"
                type="button"
                size="sm"
                :variant="isCurrentScope(option.operations) ? 'secondary' : 'ghost'"
                class="h-7 min-w-0 flex-1 basis-[9rem] px-2.5"
                role="radio"
                :aria-checked="isCurrentScope(option.operations)"
                :title="option.label"
                @click="operations = option.operations"
              >
                <span class="truncate">{{ option.label }}</span>
              </Button>
            </div>
            <p class="text-xs leading-5 text-muted-foreground">
              {{ scopeOptions.find(option => isCurrentScope(option.operations))?.description }}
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
        :disabled="submitting || !modelId || selected.length === 0"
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
import { Loader2, Tag } from 'lucide-vue-next'
import { Button, Dialog, Label, Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui'
import MultiSelect from '@/components/common/MultiSelect.vue'
import { useToast } from '@/composables/useToast'
import { useI18n } from '@/i18n'
import { parseApiError } from '@/utils/errorParser'
import type { Model, ProviderEndpoint, ProviderModelAlias } from '@/api/endpoints'
import { updateModel } from '@/api/endpoints/models'
import {
  type AliasGroup, formatEndpointLabel, formatEndpointScope, formatRequestScope, normalizeOperations,
  requestScopeOptions, supportsSessionCompaction, uniq, withoutAliasGroup,
} from '../utils/modelMappingScope'
import ModelPicker from './ModelPicker.vue'

const props = defineProps<{
  open: boolean
  providerId: string
  endpoints?: ProviderEndpoint[]
  models: Model[]
  editingGroup?: AliasGroup | null
  preselectedModelId?: string | null
  hasAutoFetchKey?: boolean
}>()

const emit = defineEmits<{ 'update:open': [value: boolean]; saved: [] }>()

const { t } = useI18n()
const { error: showError, success: showSuccess } = useToast()

const submitting = ref(false)
const modelId = ref('')
const selected = ref<string[]>([])
const seed = ref<string[]>([])
const endpointIds = ref<string[]>([])
const operations = ref<string[]>([])

const endpointList = computed(() => props.endpoints ?? [])
const compactAvailable = computed(() => supportsSessionCompaction(endpointIds.value, endpointList.value))
const scopeOptions = computed(() => requestScopeOptions(operations.value, compactAvailable.value))
const isCurrentScope = (ops: string[]) => ops.join() === normalizeOperations(operations.value).join()

// A compact-only scope needs every selected endpoint to be OpenAI Responses; fall back to all requests otherwise.
function dropUnavailableCompactScope() {
  if (endpointList.value.length && isCurrentScope(['compact']) && !compactAvailable.value) operations.value = []
}
watch([endpointList, endpointIds], dropUnavailableCompactScope, { deep: true })

watch(() => props.open, (isOpen) => {
  if (!isOpen) return
  const group = props.editingGroup
  modelId.value = group?.model.id ?? props.preselectedModelId ?? ''
  selected.value = group ? group.aliases.map(alias => alias.name) : []
  seed.value = [...selected.value]
  endpointIds.value = uniq(group?.endpointIds)
  operations.value = normalizeOperations(group?.operations)
  dropUnavailableCompactScope()
}, { immediate: true })

/** An empty endpoint or operation list matches everything, so it overlaps any other scope. */
const overlaps = (left: string[], right: string[]) =>
  left.length === 0 || right.length === 0 || left.some(value => right.includes(value))

async function handleSubmit() {
  if (submitting.value || !modelId.value || selected.value.length === 0) return
  const target = props.models.find(model => model.id === modelId.value)
  if (!target) return showError(t('ui.modelNotFound'), t('ui.error'))
  const nextEndpoints = uniq(endpointIds.value)
  const nextOperations = normalizeOperations(operations.value)
  const current = target.provider_model_mappings ?? []
  const base = props.editingGroup ? withoutAliasGroup(current, props.editingGroup) : current
  const names = uniq(selected.value)
  const duplicates = names.filter(name => base.some(alias => alias.name === name
    && overlaps(uniq(alias.endpoint_ids), nextEndpoints)
    && overlaps(normalizeOperations(alias.operations), nextOperations)))
  if (duplicates.length > 0) {
    return showError(t('providers.migration.theseMappingNamesAlreadyExistdcbf0a', { value: duplicates.join(', ') }), t('ui.error'))
  }
  const added: ProviderModelAlias[] = names.map(name => ({
    name,
    priority: 1,
    ...(nextEndpoints.length ? { endpoint_ids: nextEndpoints } : {}),
    ...(nextOperations.length ? { operations: nextOperations } : {}),
  }))
  submitting.value = true
  try {
    await updateModel(props.providerId, target.id, { provider_model_mappings: [...base, ...added] })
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
