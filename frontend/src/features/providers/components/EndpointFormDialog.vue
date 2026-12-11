<template>
  <Dialog
    :model-value="modelValue"
    :title="t('lite.textc13c568e')"
    :description="t('ui.manageApiEndpointsForValue', { name: provider?.name ?? '' })"
    :icon="Settings"
    size="2xl"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <div class="flex flex-col gap-4">
      <div
        v-if="localEndpoints.length > 0"
        class="space-y-3 max-h-[50vh] overflow-y-auto scrollbar-hide"
      >
        <Label class="text-muted-foreground"> {{ t('lite.text500dc530') }} </Label>
        <div
          v-for="endpoint in editableEndpoints"
          :key="endpoint.id"
          class="rounded-lg border bg-card"
          :class="{ 'opacity-60': !endpoint.is_active }"
        >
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
                v-for="action in endpointActions(endpoint)"
                :key="action.key"
                variant="ghost"
                size="icon"
                :class="action.class"
                :title="action.title"
                :disabled="busy[action.key] === endpoint.id"
                @click="action.run"
              >
                <component
                  :is="action.icon"
                  class="w-3.5 h-3.5"
                />
              </Button>
            </div>
          </div>

          <div class="p-4 space-y-4">
            <div class="flex items-end gap-3">
              <div class="flex-1 min-w-0 grid grid-cols-3 gap-3">
                <div
                  v-for="field in urlFields(endpoint.api_format, endpoint.draft.url)"
                  :key="field.key"
                  :class="field.class"
                >
                  <Label class="text-xs text-muted-foreground">{{ field.label }}</Label>
                  <Input
                    v-model="endpoint.draft[field.key]"
                    :placeholder="field.placeholder"
                  />
                  <p
                    v-if="field.hint"
                    class="text-[10px] text-muted-foreground truncate"
                    :title="field.hint"
                  >
                    {{ t('lite.textbbb63fa7') }} {{ field.hint }}
                  </p>
                </div>
              </div>
              <div
                v-if="urlChanged(endpoint.draft, endpoint)"
                class="flex items-center gap-1 shrink-0"
              >
                <Button
                  variant="ghost"
                  size="icon"
                  class="h-9 w-9"
                  :title="t('lite.textfadf24db')"
                  :disabled="busy.save === endpoint.id"
                  @click="saveEndpoint(endpoint)"
                >
                  <Check class="w-4 h-4" />
                </Button>
                <Button
                  variant="ghost"
                  size="icon"
                  class="h-9 w-9"
                  :title="t('lite.text9fcefd8d')"
                  @click="resetDraft(endpoint.draft, endpoint)"
                >
                  <RotateCcw class="w-4 h-4" />
                </Button>
              </div>
            </div>

            <EndpointRuleSection
              v-model:draft="endpoint.draft"
              :endpoint="endpoint"
              :saving="busy.save === endpoint.id"
              @reveal="revealEndpointId = endpoint.id"
              @save="saveEndpoint(endpoint)"
            />
          </div>
        </div>
      </div>

      <div
        v-if="availableFormats.length > 0"
        class="rounded-lg border border-dashed p-3"
      >
        <div class="flex items-center justify-between px-4 py-2.5 bg-muted/30 border-b border-dashed">
          <Select
            v-model="newEndpoint.api_format"
            :disable-portal="false"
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
            :disabled="!newEndpoint.api_format || (!newEndpoint.url.trim() && !provider?.website?.trim()) || busy.add !== null"
            @click="addEndpoint"
          >
            {{ t('lite.text94191ce2') }}
          </Button>
        </div>
        <div class="p-4 flex-1 min-w-0 grid grid-cols-3 gap-3">
          <div
            v-for="field in urlFields(newEndpoint.api_format, newBaseUrl())"
            :key="field.key"
            :class="field.class"
          >
            <Label class="text-xs text-muted-foreground">{{ field.label }}</Label>
            <Input
              v-model="newEndpoint[field.key]"
              size="sm"
              :placeholder="field.placeholder"
            />
            <p
              v-if="field.hint"
              class="text-[10px] text-muted-foreground truncate"
              :title="field.hint"
            >
              {{ t('lite.textbbb63fa7') }} {{ field.hint }}
            </p>
          </div>
        </div>
      </div>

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
        @click="emit('update:modelValue', false)"
      >
        {{ t('lite.text6c14bd7f') }}
      </Button>
    </template>
  </Dialog>

  <EndpointRulesRevealDialog
    :model-value="modelValue && revealEndpointId !== null"
    :endpoint-id="revealEndpointId"
    @update:model-value="revealEndpointId = null"
  />

  <AlertDialog
    :model-value="endpointToDelete !== null"
    :title="t('lite.text430a8c73')"
    :description="endpointToDelete ? endpointMessage('Delete the {f} endpoint? Linked keys will no longer support this API format.', '确定要删除 {f} 端点吗？关联密钥将移除对该 API 格式的支持。', endpointToDelete.api_format) : ''"
    :confirm-text="t('lite.text3755f56f')"
    :cancel-text="t('lite.text4d0b4688')"
    type="danger"
    @update:model-value="endpointToDelete = null"
    @confirm="confirmDelete"
  />
</template>

<script setup lang="ts">
import { computed, onMounted, reactive, ref, watch } from 'vue'
import { Dialog, Button, Input, Label, Badge, Select, SelectTrigger, SelectValue, SelectContent, SelectItem } from '@/components/ui'
import { Settings, Trash2, Check, Power, RotateCcw } from 'lucide-vue-next'
import { useToast } from '@/composables/useToast'
import { parseApiError } from '@/utils/errorParser'
import { log } from '@/utils/logger'
import { getI18nLocale, useI18n } from '@/i18n'
import AlertDialog from '@/components/common/AlertDialog.vue'
import EndpointRulesRevealDialog from './EndpointRulesRevealDialog.vue'
import EndpointRuleSection from './EndpointRuleSection.vue'
import { getDefaultEndpointBaseUrl, getDefaultEndpointPath } from './endpoint-default-paths'
import {
  applyJson, configWithResponseRules, createDraft, draftError, refreshJson, resetDraft, rulesChanged, rulesToApi, urlChanged,
  type EndpointDraft,
} from './endpoint-rules'
import { createEndpoint, updateEndpoint, deleteEndpoint, type ProviderEndpoint, type ProviderWithEndpointsSummary } from '@/api/endpoints'
import { adminApi } from '@/api/admin'
import { formatApiFormat } from '@/api/endpoints/types/api-format'

const props = defineProps<{ modelValue: boolean; provider: ProviderWithEndpointsSummary | null; endpoints?: ProviderEndpoint[] }>()
const emit = defineEmits<{ 'update:modelValue': [value: boolean]; 'endpointCreated': []; 'endpointUpdated': [] }>()

const { success, error: showError } = useToast()
const { t } = useI18n()

const busy = reactive<Record<'add' | 'save' | 'toggle' | 'delete', string | null>>({ add: null, save: null, toggle: null, delete: null })
const revealEndpointId = ref<string | null>(null)
const endpointToDelete = ref<ProviderEndpoint | null>(null)
const localEndpoints = ref<ProviderEndpoint[]>([])
const drafts = ref<Record<string, EndpointDraft>>({})
const apiFormats = ref<Array<{ value: string; label: string; default_path: string }>>([])
const newEndpoint = ref({ api_format: '', url: '', path: '' })

const editableEndpoints = computed(() => localEndpoints.value.filter(e => drafts.value[e.id]).map(e => ({ ...e, draft: drafts.value[e.id] })))
const availableFormats = computed(() => apiFormats.value.filter(f => !localEndpoints.value.some(e => e.api_format === f.value)))

const endpointMessage = (en: string, zh: string, apiFormat: string) =>
  (getI18nLocale() === 'en-US' ? en : zh).replace('{f}', formatApiFormat(apiFormat))
const defaultPath = (apiFormat: string, baseUrl?: string) => getDefaultEndpointPath({ apiFormat, baseUrl, apiFormats: apiFormats.value })
function baseUrlPlaceholder(apiFormat: string): string {
  const seed = (props.provider?.website || 'https://api.example.com').trim()
  return getDefaultEndpointBaseUrl({ apiFormat, baseUrl: seed }) || seed
}
const newBaseUrl = () => newEndpoint.value.url.trim()
  || getDefaultEndpointBaseUrl({ apiFormat: newEndpoint.value.api_format, baseUrl: props.provider?.website || '' })
const endpointActions = (endpoint: ProviderEndpoint) => [
  { key: 'toggle' as const, icon: Power, class: 'h-7 w-7', title: endpoint.is_active ? '停用' : '启用', run: () => toggleEndpoint(endpoint) },
  { key: 'delete' as const, icon: Trash2, class: 'h-7 w-7 hover:text-destructive', title: t('lite.text3755f56f'), run: () => { endpointToDelete.value = endpoint } },
]
/** Base URL + custom path inputs shared by existing endpoints and the new-endpoint form. */
function urlFields(apiFormat: string, baseUrl: string) {
  const hint = defaultPath(apiFormat, baseUrl)
  return [
    { key: 'url' as const, label: 'Base URL', class: 'col-span-2 space-y-1.5', placeholder: baseUrlPlaceholder(apiFormat), hint: '' },
    { key: 'path' as const, label: t('lite.text74b154be'), class: 'space-y-1.5', placeholder: hint || '留空使用默认', hint },
  ]
}

onMounted(async () => {
  try {
    apiFormats.value = (await adminApi.getApiFormats()).formats
  } catch (error) {
    log.error('加载API格式失败:', error)
  }
})

watch(() => [props.modelValue, props.provider?.id] as const, ([open]) => {
  revealEndpointId.value = null
  localEndpoints.value = open ? [...(props.endpoints || [])] : []
  drafts.value = Object.fromEntries(localEndpoints.value.map(e => [e.id, createDraft(e)]))
  if (!open) newEndpoint.value = { api_format: '', url: '', path: '' }
}, { immediate: true })

watch(() => props.endpoints, (endpoints) => {
  if (!props.modelValue) return
  localEndpoints.value = [...(endpoints || [])]
  for (const endpoint of localEndpoints.value) {
    const draft = drafts.value[endpoint.id] ??= createDraft(endpoint)
    if (draft.json !== null && !draft.jsonDirty) refreshJson(draft)
  }
}, { deep: true })

async function run(key: keyof typeof busy, id: string, fallback: string, action: () => Promise<void>) {
  busy[key] = id
  try {
    await action()
  } catch (error: unknown) {
    showError(parseApiError(error, fallback), t('lite.textb859c7be'))
  } finally {
    busy[key] = null
  }
}

async function saveEndpoint(endpoint: ProviderEndpoint) {
  const draft = drafts.value[endpoint.id]
  if (!draft) return
  const jsonError = draft.json !== null && draft.jsonDirty ? applyJson(draft) : null
  if (jsonError) return showError(jsonError)
  if (!draft.url) return
  const error = draftError(draft)
  if (error) return showError(error)

  const payload: Record<string, unknown> = {}
  if (draft.url !== endpoint.base_url) payload.base_url = draft.url
  if (draft.path !== (endpoint.custom_path || '')) payload.custom_path = draft.path || null
  if (rulesChanged(draft, endpoint, 'header')) payload.header_rules = rulesToApi(draft.rules.header, 'header')
  if (rulesChanged(draft, endpoint, 'response')) payload.config = configWithResponseRules(endpoint, rulesToApi(draft.rules.response, 'response'))
  if (rulesChanged(draft, endpoint, 'body')) payload.body_rules = rulesToApi(draft.rules.body, 'body')
  if (Object.keys(payload).length === 0) return

  await run('save', endpoint.id, '更新失败', async () => {
    const submitted = JSON.stringify([draft.url, draft.path, draft.rules, draft.json])
    const updated = await updateEndpoint(endpoint.id, payload)
    // Ignore the response if the dialog was closed/reset, and keep edits made while saving.
    if (drafts.value[endpoint.id] === draft) {
      localEndpoints.value = localEndpoints.value.map(e => e.id === endpoint.id ? updated : e)
      if (JSON.stringify([draft.url, draft.path, draft.rules, draft.json]) === submitted) resetDraft(draft, updated)
    }
    success(t('lite.texta8593ffc'))
    emit('endpointUpdated')
  })
}

async function addEndpoint() {
  const { api_format, path } = newEndpoint.value
  const provider = props.provider
  if (!provider || !api_format) return
  const baseUrl = newBaseUrl()
  if (!baseUrl) return showError(t('lite.text375dc0a7'))
  await run('add', provider.id, '添加失败', async () => {
    await createEndpoint(provider.id, { provider_id: provider.id, api_format, base_url: baseUrl, custom_path: path || undefined, is_active: true })
    success(endpointMessage('Added {f} endpoint', '已添加 {f} 端点', api_format))
    newEndpoint.value = { api_format: '', url: baseUrl, path: '' }
    emit('endpointCreated')
  })
}

const toggleEndpoint = (endpoint: ProviderEndpoint) => run('toggle', endpoint.id, '操作失败', async () => {
  await updateEndpoint(endpoint.id, { is_active: !endpoint.is_active })
  success(endpoint.is_active ? t('ui.endpointDisabledeac0740') : t('ui.endpointEnabled'))
  emit('endpointUpdated')
})

async function confirmDelete() {
  const endpoint = endpointToDelete.value
  endpointToDelete.value = null
  if (!endpoint) return
  await run('delete', endpoint.id, '删除失败', async () => {
    await deleteEndpoint(endpoint.id)
    success(endpointMessage('Deleted {f} endpoint', '已删除 {f} 端点', endpoint.api_format))
    emit('endpointUpdated')
  })
}
</script>
