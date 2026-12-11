<template>
  <Dialog
    :model-value="internalOpen"
    :title="t('lite.textc13c568e')"
    :description="t('ui.manageApiEndpointsForValue', { name: provider?.name ?? '' })"
    :icon="Settings"
    size="2xl"
    @update:model-value="handleDialogUpdate"
  >
    <div class="flex flex-col gap-4">
      <!-- 已有端点列表（可滚动） -->
      <div
        v-if="localEndpoints.length > 0"
        class="space-y-3 max-h-[50vh] overflow-y-auto scrollbar-hide"
      >
        <Label class="text-muted-foreground"> {{ t('lite.text500dc530') }} </Label>

        <!-- 端点卡片列表 -->
        <div class="space-y-3">
          <div
            v-for="endpoint in localEndpoints"
            :key="endpoint.id"
            class="rounded-lg border bg-card"
            :class="{ 'opacity-60': !endpoint.is_active }"
          >
            <!-- 卡片头部：格式名称 + 状态 + 操作 -->
            <div class="flex items-center justify-between px-4 py-2.5 bg-muted/30 border-b">
              <div class="flex items-center gap-3">
                <span class="font-medium">{{ formatApiFormat(endpoint.api_format) }}</span>
                <Badge
                  v-if="!endpoint.is_active"
                  variant="secondary"
                  class="text-xs"
                >
                  {{ t('lite.textd989e551') }}
                </Badge>
              </div>
              <div class="flex items-center gap-1.5">
                <Button
                  variant="ghost"
                  size="icon"
                  class="h-7 w-7"
                  :title="endpoint.is_active ? '停用' : '启用'"
                  :disabled="togglingEndpointId === endpoint.id"
                  @click="handleToggleEndpoint(endpoint)"
                >
                  <Power class="w-3.5 h-3.5" />
                </Button>
                <Button
                  variant="ghost"
                  size="icon"
                  class="h-7 w-7 hover:text-destructive"
                  :title="t('lite.text3755f56f')"
                  :disabled="deletingEndpointId === endpoint.id"
                  @click="handleDeleteEndpoint(endpoint)"
                >
                  <Trash2 class="w-3.5 h-3.5" />
                </Button>
              </div>
            </div>

            <!-- 卡片内容 -->
            <div class="p-4 space-y-4">
              <!-- URL 配置区 -->
              <div class="flex items-end gap-3">
                <div class="flex-1 min-w-0 grid grid-cols-3 gap-3">
                  <div class="col-span-2 space-y-1.5">
                    <Label class="text-xs text-muted-foreground">Base URL</Label>
                    <Input
                      :model-value="ruleEditor.getEndpointEditState(endpoint.id)?.url ?? endpoint.base_url"
                      :placeholder="getEndpointBaseUrlPlaceholder(endpoint.api_format)"
                      @update:model-value="(v) => ruleEditor.updateEndpointField(endpoint.id, 'url', v)"
                    />
                  </div>
                  <div class="space-y-1.5">
                    <Label class="text-xs text-muted-foreground"> {{ t('lite.text74b154be') }} </Label>
                    <Input
                      :model-value="getDisplayedPath(endpoint)"
                      :placeholder="getEndpointDefaultPath(endpoint) || '留空使用默认'"
                      @update:model-value="(v) => ruleEditor.updateEndpointField(endpoint.id, 'path', v)"
                    />
                    <p
                      v-if="getEndpointDefaultPath(endpoint)"
                      class="text-[10px] text-muted-foreground truncate"
                      :title="getEndpointDefaultPath(endpoint)"
                    >
                      {{ t('lite.textbbb63fa7') }} {{ getEndpointDefaultPath(endpoint) }}
                    </p>
                  </div>
                </div>
                <!-- 保存/撤销按钮（URL/路径有修改时显示） -->
                <div
                  v-if="ruleEditor.hasUrlChanges(endpoint)"
                  class="flex items-center gap-1 shrink-0"
                >
                  <Button
                    variant="ghost"
                    size="icon"
                    class="h-9 w-9"
                    :title="t('lite.textfadf24db')"
                    :disabled="savingEndpointId === endpoint.id"
                    @click="saveEndpoint(endpoint)"
                  >
                    <Check class="w-4 h-4" />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon"
                    class="h-9 w-9"
                    :title="t('lite.text9fcefd8d')"
                    @click="ruleEditor.resetEndpointChanges(endpoint)"
                  >
                    <RotateCcw class="w-4 h-4" />
                  </Button>
                </div>
              </div>

              <EndpointRuleSection
                :endpoint="endpoint"
                :editor="ruleEditor"
                :saving="savingEndpointId === endpoint.id"
                @reveal="revealRulesEndpointId = endpoint.id"
                @save="saveEndpoint(endpoint)"
              />
            </div>
          </div>
        </div>
      </div>

      <!-- 添加新端点 -->
      <div
        v-if="availableFormats.length > 0"
        class="rounded-lg border border-dashed p-3"
      >
        <!-- 卡片头部：API 格式选择 + 添加按钮 -->
        <div class="flex items-center justify-between px-4 py-2.5 bg-muted/30 border-b border-dashed">
          <Select
            v-model="newEndpoint.api_format"
            :disable-portal="false"
            :open="formatSelectOpen"
            @update:open="handleFormatSelectOpen"
          >
            <SelectTrigger class="h-auto w-auto gap-1.5 !border-0 bg-transparent !shadow-none p-0 font-medium rounded-none flex-row-reverse !ring-0 !ring-offset-0 !outline-none [&>svg]:h-4 [&>svg]:w-4 [&>svg]:opacity-70">
              <SelectValue :placeholder="t('lite.text191bf841')" />
            </SelectTrigger>
            <SelectContent class="max-h-[var(--radix-select-content-available-height)] min-w-[var(--radix-select-trigger-width)]">
              <SelectItem
                v-for="format in availableFormats"
                :key="format.value"
                :value="format.value"
              >
                {{ format.label }}
              </SelectItem>
            </SelectContent>
          </Select>
          <Button
            variant="outline"
            size="sm"
            class="h-7 px-3"
            :disabled="!newEndpoint.api_format || (!newEndpoint.base_url?.trim() && !provider?.website?.trim()) || addingEndpoint"
            @click="handleAddEndpoint"
          >
            {{ t('lite.text94191ce2') }}
          </Button>
        </div>
        <!-- 卡片内容：URL 配置 -->
        <div class="p-4">
          <div class="flex items-end gap-3">
            <div class="flex-1 min-w-0 grid grid-cols-3 gap-3">
              <div class="col-span-2 space-y-1.5">
                <Label class="text-xs text-muted-foreground">Base URL</Label>
                <Input
                  v-model="newEndpoint.base_url"
                  size="sm"
                  :placeholder="newEndpointBaseUrlPlaceholder"
                />
              </div>
              <div class="space-y-1.5">
                <Label class="text-xs text-muted-foreground"> {{ t('lite.text74b154be') }} </Label>
                <Input
                  v-model="newEndpoint.custom_path"
                  size="sm"
                  :placeholder="newEndpointDefaultPath || '留空使用默认'"
                />
                <p
                  v-if="newEndpointDefaultPath"
                  class="text-[10px] text-muted-foreground truncate"
                  :title="newEndpointDefaultPath"
                >
                  {{ t('lite.textbbb63fa7') }} {{ newEndpointDefaultPath }}
                </p>
              </div>
            </div>
          </div>
        </div>
      </div>

      <!-- 空状态 -->
      <div
        v-if="localEndpoints.length === 0 && availableFormats.length === 0"
        class="text-center py-8 text-muted-foreground"
      >
        <p> {{ t('lite.text4457a659') }} </p>
      </div>
    </div>

    <template #footer>
      <Button
        variant="outline"
        @click="handleClose"
      >
        {{ t('lite.text6c14bd7f') }}
      </Button>
    </template>
  </Dialog>

  <EndpointRulesRevealDialog
    :model-value="modelValue && revealRulesEndpointId !== null"
    :endpoint-id="revealRulesEndpointId"
    @update:model-value="revealRulesEndpointId = null"
  />

  <!-- 删除端点确认弹窗 -->
  <AlertDialog
    :model-value="deleteConfirmOpen"
    :title="t('lite.text430a8c73')"
    :description="deleteConfirmDescription"
    :confirm-text="t('lite.text3755f56f')"
    :cancel-text="t('lite.text4d0b4688')"
    type="danger"
    @update:model-value="deleteConfirmOpen = $event"
    @confirm="confirmDeleteEndpoint"
    @cancel="deleteConfirmOpen = false"
  />
</template>

<script setup lang="ts">
import { ref, computed, onMounted, watch } from 'vue'
import {
  Dialog, Button, Input, Label, Badge, Select, SelectTrigger, SelectValue,
  SelectContent, SelectItem,
} from '@/components/ui'
import { Settings, Trash2, Check, Power, RotateCcw } from 'lucide-vue-next'
import { useToast } from '@/composables/useToast'
import { parseApiError } from '@/utils/errorParser'
import { log } from '@/utils/logger'
import { useI18n } from '@/i18n'
import AlertDialog from '@/components/common/AlertDialog.vue'
import EndpointRulesRevealDialog from './EndpointRulesRevealDialog.vue'
import EndpointRuleSection from './EndpointRuleSection.vue'
import { getDefaultEndpointBaseUrl, getDefaultEndpointPath } from './endpoint-default-paths'
import {
  endpointConfigWithResponseHeaderRules,
  rulesToBodyRules,
  rulesToHeaderRules,
} from './endpoint-rule-editing'
import {
  type HeaderRuleEditableField,
  getEndpointResponseHeaderRules,
  useEndpointRuleEditor,
} from '../composables/useEndpointRuleEditor'
import {
  createEndpoint,
  updateEndpoint,
  deleteEndpoint,
  type ProviderEndpoint,
  type ProviderWithEndpointsSummary,
} from '@/api/endpoints'
import { adminApi } from '@/api/admin'
import { formatApiFormat } from '@/api/endpoints/types/api-format'

const props = defineProps<{
  modelValue: boolean
  provider: ProviderWithEndpointsSummary | null
  endpoints?: ProviderEndpoint[]
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  'endpointCreated': []
  'endpointUpdated': []
}>()

const { success, error: showError } = useToast()
const { t, locale } = useI18n()

const addingEndpoint = ref(false)
const savingEndpointId = ref<string | null>(null)
const revealRulesEndpointId = ref<string | null>(null)
const deletingEndpointId = ref<string | null>(null)
const togglingEndpointId = ref<string | null>(null)
const deleteConfirmOpen = ref(false)
const endpointToDelete = ref<ProviderEndpoint | null>(null)
const localEndpoints = ref<ProviderEndpoint[]>([])
const apiFormats = ref<Array<{ value: string; label: string; default_path: string }>>([])
const newEndpoint = ref({ api_format: '', base_url: '', custom_path: '' })
const fallbackEndpointBaseUrl = 'https://api.example.com'

const ruleEditor = useEndpointRuleEditor({ localEndpoints, t, locale, success, showError })
const {
  endpointEditStates,
  endpointRulesExpanded,
  endpointRulesJsonDirty,
  endpointRulesJsonDraft,
  enterEndpointRulesJsonMode,
  updateEndpointRulesJsonDraft,
  getEndpointEditRules,
  hasRulePanelChanges,
  getBodyValidationErrorForEndpoint,
} = ruleEditor

function updateEndpointRuleField(endpointId: string, index: number, field: HeaderRuleEditableField, value: string) {
  ruleEditor.updateHeaderRuleField('header', endpointId, index, field, value)
}

const internalOpen = computed(() => props.modelValue)
const formatSelectOpen = computed(() => ruleEditor.isSelectOpen('format'))
function handleFormatSelectOpen(open: boolean) {
  ruleEditor.setSelectOpen('format', open)
}

const availableFormats = computed(() => {
  const existingFormats = localEndpoints.value.map(e => e.api_format)
  return apiFormats.value.filter(f => !existingFormats.includes(f.value))
})

const deleteConfirmDescription = computed(() => {
  if (!endpointToDelete.value) return ''
  const formatLabel = formatApiFormat(endpointToDelete.value.api_format)
  return locale.value === 'en-US'
    ? `Delete the ${formatLabel} endpoint? Linked keys will no longer support this API format.`
    : `确定要删除 ${formatLabel} 端点吗？关联密钥将移除对该 API 格式的支持。`
})

function getDefaultPath(apiFormat: string, baseUrl?: string): string {
  return getDefaultEndpointPath({ apiFormat, baseUrl, apiFormats: apiFormats.value })
}

function getEndpointDefaultPath(endpoint: ProviderEndpoint): string {
  return getDefaultPath(endpoint.api_format, ruleEditor.getEndpointEditState(endpoint.id)?.url ?? endpoint.base_url)
}

function getEndpointBaseUrlPlaceholder(apiFormat: string): string {
  const seedBaseUrl = (props.provider?.website || fallbackEndpointBaseUrl).trim()
  return getDefaultEndpointBaseUrl({ apiFormat, baseUrl: seedBaseUrl }) || seedBaseUrl
}

function getNewEndpointBaseUrl(): string {
  const typedBaseUrl = newEndpoint.value.base_url.trim()
  if (typedBaseUrl) return typedBaseUrl
  return getDefaultEndpointBaseUrl({ apiFormat: newEndpoint.value.api_format, baseUrl: props.provider?.website || '' })
}

const newEndpointBaseUrlPlaceholder = computed(() => getEndpointBaseUrlPlaceholder(newEndpoint.value.api_format))
const newEndpointDefaultPath = computed(() => getDefaultPath(newEndpoint.value.api_format, getNewEndpointBaseUrl()))

function getDisplayedPath(endpoint: ProviderEndpoint): string {
  return ruleEditor.getEndpointEditState(endpoint.id)?.path ?? (endpoint.custom_path || '')
}

onMounted(async () => {
  try {
    const response = await adminApi.getApiFormats()
    apiFormats.value = response.formats
  } catch (error) {
    log.error('加载API格式失败:', error)
  }
})

watch(() => [props.modelValue, props.provider?.id] as const, ([open]) => {
  revealRulesEndpointId.value = null
  ruleEditor.resetAllRuleUiState()
  if (open) {
    localEndpoints.value = [...(props.endpoints || [])]
    endpointEditStates.value = {}
    endpointRulesExpanded.value = {}
    for (const endpoint of localEndpoints.value) {
      endpointEditStates.value[endpoint.id] = ruleEditor.initEndpointEditState(endpoint)
      const hasRules = (endpoint.header_rules?.length || 0)
        + getEndpointResponseHeaderRules(endpoint).length
        + (endpoint.body_rules?.length || 0) > 0
      endpointRulesExpanded.value[endpoint.id] = hasRules
    }
  } else {
    newEndpoint.value = { api_format: '', base_url: '', custom_path: '' }
    endpointEditStates.value = {}
    localEndpoints.value = []
  }
}, { immediate: true })

watch(() => props.endpoints, (endpoints) => {
  if (!props.modelValue) return
  localEndpoints.value = [...(endpoints || [])]
  for (const endpoint of localEndpoints.value) {
    if (!endpointEditStates.value[endpoint.id]) {
      endpointEditStates.value[endpoint.id] = ruleEditor.initEndpointEditState(endpoint)
    }
    if (ruleEditor.isEndpointRulesJsonMode(endpoint.id) && !endpointRulesJsonDirty.value[endpoint.id]) {
      ruleEditor.refreshEndpointRulesJsonDraft(endpoint.id)
    }
  }
}, { deep: true })

async function saveEndpoint(endpoint: ProviderEndpoint) {
  if (ruleEditor.isEndpointRulesJsonMode(endpoint.id) && endpointRulesJsonDirty.value[endpoint.id]) {
    if (!ruleEditor.applyEndpointRulesJsonDraft(endpoint.id, { notify: false })) return
  }

  const state = endpointEditStates.value[endpoint.id]
  if (!state || !state.url) return

  const validationError = ruleEditor.getHeaderValidationErrorForKind(endpoint.id, 'header')
    || ruleEditor.getHeaderValidationErrorForKind(endpoint.id, 'response')
    || getBodyValidationErrorForEndpoint(endpoint.id)
  if (validationError) {
    showError(validationError)
    return
  }

  savingEndpointId.value = endpoint.id
  try {
    const payload: Record<string, unknown> = {}
    if (state.url !== endpoint.base_url) payload.base_url = state.url
    if (state.path !== (endpoint.custom_path || '')) payload.custom_path = state.path || null
    if (ruleEditor.hasRulesChanges(endpoint)) payload.header_rules = rulesToHeaderRules(state.rules)
    if (ruleEditor.hasResponseHeaderRulesChanges(endpoint)) {
      payload.config = endpointConfigWithResponseHeaderRules(endpoint, rulesToHeaderRules(state.responseRules))
    }
    if (ruleEditor.hasBodyRulesChanges(endpoint)) payload.body_rules = rulesToBodyRules(state.bodyRules)
    if (Object.keys(payload).length === 0) return

    const submittedState = JSON.stringify(state)
    const submittedJsonDraft = endpointRulesJsonDraft.value[endpoint.id]
    const updatedEndpoint = await updateEndpoint(endpoint.id, payload)
    if (endpointEditStates.value[endpoint.id] === state) {
      localEndpoints.value = localEndpoints.value.map(current => current.id === endpoint.id ? updatedEndpoint : current)
      if (JSON.stringify(state) === submittedState && endpointRulesJsonDraft.value[endpoint.id] === submittedJsonDraft) {
        ruleEditor.resetEndpointChanges(updatedEndpoint)
      }
    }
    success(t('lite.texta8593ffc'))
    emit('endpointUpdated')
  } catch (error: unknown) {
    showError(parseApiError(error, '更新失败'), t('lite.textb859c7be'))
  } finally {
    savingEndpointId.value = null
  }
}

async function handleAddEndpoint() {
  if (!props.provider || !newEndpoint.value.api_format) return
  const baseUrl = getNewEndpointBaseUrl()
  if (!baseUrl) {
    showError(t('lite.text375dc0a7'))
    return
  }
  addingEndpoint.value = true
  try {
    await createEndpoint(props.provider.id, {
      provider_id: props.provider.id,
      api_format: newEndpoint.value.api_format,
      base_url: baseUrl,
      custom_path: newEndpoint.value.custom_path || undefined,
      is_active: true,
    })
    success(locale.value === 'en-US'
      ? `Added ${formatApiFormat(newEndpoint.value.api_format)} endpoint`
      : `已添加 ${formatApiFormat(newEndpoint.value.api_format)} 端点`)
    newEndpoint.value = { api_format: '', base_url: baseUrl, custom_path: '' }
    emit('endpointCreated')
  } catch (error: unknown) {
    showError(parseApiError(error, '添加失败'), t('lite.textb859c7be'))
  } finally {
    addingEndpoint.value = false
  }
}

async function handleToggleEndpoint(endpoint: ProviderEndpoint) {
  togglingEndpointId.value = endpoint.id
  try {
    const newStatus = !endpoint.is_active
    await updateEndpoint(endpoint.id, { is_active: newStatus })
    success(newStatus ? t('ui.endpointEnabled') : t('ui.endpointDisabledeac0740'))
    emit('endpointUpdated')
  } catch (error: unknown) {
    showError(parseApiError(error, '操作失败'), t('lite.textb859c7be'))
  } finally {
    togglingEndpointId.value = null
  }
}

function handleDeleteEndpoint(endpoint: ProviderEndpoint) {
  endpointToDelete.value = endpoint
  deleteConfirmOpen.value = true
}

async function confirmDeleteEndpoint() {
  if (!endpointToDelete.value) return
  const endpoint = endpointToDelete.value
  deleteConfirmOpen.value = false
  deletingEndpointId.value = endpoint.id
  try {
    await deleteEndpoint(endpoint.id)
    success(locale.value === 'en-US'
      ? `Deleted ${formatApiFormat(endpoint.api_format)} endpoint`
      : `已删除 ${formatApiFormat(endpoint.api_format)} 端点`)
    emit('endpointUpdated')
  } catch (error: unknown) {
    showError(parseApiError(error, '删除失败'), t('lite.textb859c7be'))
  } finally {
    deletingEndpointId.value = null
    endpointToDelete.value = null
  }
}

function handleDialogUpdate(value: boolean) {
  emit('update:modelValue', value)
}

function handleClose() {
  emit('update:modelValue', false)
}

defineExpose({
  enterEndpointRulesJsonMode,
  updateEndpointRulesJsonDraft,
  getEndpointEditRules,
  updateEndpointRuleField,
  hasRulePanelChanges,
})
</script>
