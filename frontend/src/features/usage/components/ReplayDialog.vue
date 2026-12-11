<template>
  <Teleport to="body">
    <Transition name="fade">
      <div
        v-if="isOpen"
        class="fixed inset-0 z-[60] flex items-center justify-center"
        @click.self="emit('close')"
      >
        <div
          class="absolute inset-0 bg-black/30 backdrop-blur-sm"
          @click="emit('close')"
        />
        <Card class="relative mx-4 flex max-h-[85vh] min-h-[60vh] w-full max-w-6xl flex-col shadow-2xl">
          <div class="flex shrink-0 flex-wrap items-center gap-3 border-b px-4 py-2.5">
            <h3 class="shrink-0 text-sm font-semibold">
              {{ t('ui.requestReplay') }}
            </h3>
            <Separator
              orientation="vertical"
              class="h-4"
            />
            <label class="flex min-w-0 items-center gap-1.5">
              <span class="shrink-0 text-xs text-muted-foreground">{{ t('nav.providers') }}</span>
              <select
                v-model="selectedProviderId"
                class="h-7 min-w-[140px] rounded-md border border-input bg-background px-2 text-xs"
                :disabled="replaying"
                @change="onProviderChange"
              >
                <option value="">
                  {{ t('ui.original') }}{{ detail?.provider || '-' }})
                </option>
                <option
                  v-for="p in providers"
                  :key="p.id"
                  :value="p.id"
                >
                  {{ p.name }}
                </option>
              </select>
            </label>
            <label class="flex min-w-0 items-center gap-1.5">
              <span class="shrink-0 text-xs text-muted-foreground">Key</span>
              <select
                v-model="selectedKeyId"
                class="h-7 min-w-[140px] rounded-md border border-input bg-background px-2 text-xs"
                :disabled="replaying || loadingKeys"
              >
                <option value="">
                  {{ loadingKeys ? t('common.loading') : selectedProviderId ? t('ui.automaticSelection') : t('ui.originalKey') }}
                </option>
                <option
                  v-for="k in keys"
                  :key="k.id"
                  :value="k.id"
                >
                  {{ k.name }} ({{ k.api_key_masked }})
                </option>
              </select>
            </label>
            <div class="ml-auto flex shrink-0 items-center gap-1">
              <Button
                size="sm"
                :disabled="replaying"
                class="h-7 gap-1.5 text-xs"
                @click="doReplay"
              >
                <component
                  :is="replaying ? Loader2 : Play"
                  class="h-3.5 w-3.5"
                  :class="{ 'animate-spin': replaying }"
                />
                {{ replaying ? t('ui.sendingRequest') : t('ui.send') }}
              </Button>
              <Button
                variant="ghost"
                size="icon"
                class="h-7 w-7"
                @click="emit('close')"
              >
                <X class="h-4 w-4" />
              </Button>
            </div>
          </div>

          <div class="flex min-h-0 flex-1">
            <section
              v-for="pane in panes"
              :key="pane.key"
              class="flex min-h-0 w-1/2 flex-col first:border-r"
            >
              <div class="flex shrink-0 items-center justify-between border-b bg-muted/30 px-4 py-1.5">
                <div class="flex min-w-0 items-center gap-2">
                  <span class="text-xs font-medium text-muted-foreground">{{ pane.title }}</span>
                  <template v-if="pane.key === 'request'">
                    <span
                      v-if="detail?.model"
                      class="truncate font-mono text-[11px] text-muted-foreground/60"
                    >{{ detail.model }}</span>
                  </template>
                  <template v-else-if="result">
                    <Badge
                      :variant="result.status_code < 400 ? 'success' : 'destructive'"
                      class="h-4 px-1.5 py-0 text-[10px]"
                    >
                      {{ result.status_code }}
                    </Badge>
                    <span class="text-[11px] text-muted-foreground/60">{{ result.response_time_ms }}ms</span>
                    <span class="truncate font-mono text-[11px] text-muted-foreground/60">{{ result.provider }}</span>
                  </template>
                </div>
                <button
                  v-if="pane.key === 'request' || result"
                  class="shrink-0 rounded p-1 text-muted-foreground transition-colors hover:bg-muted"
                  :title="copied === pane.key ? t('common.copied') : pane.copyTitle"
                  @click="copyBody(pane.key, pane.body)"
                >
                  <Check
                    v-if="copied === pane.key"
                    class="h-3 w-3 text-green-500"
                  />
                  <Copy
                    v-else
                    class="h-3 w-3"
                  />
                </button>
              </div>

              <div class="scrollbar-thin flex-1 overflow-y-auto [scrollbar-gutter:stable]">
                <template v-if="pane.key === 'response' && !result">
                  <div
                    v-if="replaying"
                    class="flex h-full items-center justify-center"
                  >
                    <Loader2 class="h-6 w-6 animate-spin text-muted-foreground" />
                  </div>
                  <div
                    v-else-if="replayError"
                    class="p-4"
                  >
                    <p class="rounded-lg border border-red-200 bg-red-50 p-3 text-sm text-red-600 dark:border-red-800 dark:bg-red-900/20 dark:text-red-400">
                      {{ replayError }}
                    </p>
                  </div>
                  <div
                    v-else
                    class="flex h-full flex-col items-center justify-center gap-2 text-muted-foreground/40"
                  >
                    <Play class="h-8 w-8" />
                    <span class="text-xs">{{ t('ui.sendARequestToViewTheResponse') }}</span>
                  </div>
                </template>

                <template v-else>
                  <div
                    v-if="pane.key === 'response' && result?.mapping"
                    class="flex flex-col gap-1 border-b px-4 py-2 text-[11px] text-muted-foreground"
                  >
                    <div class="flex flex-wrap items-center gap-2">
                      <span class="truncate font-mono">{{ result.mapping.source_model }}</span>
                      <span class="text-muted-foreground/50">→</span>
                      <span class="truncate font-mono">{{ result.mapping.resolved_model }}</span>
                      <Badge
                        variant="outline"
                        class="h-4 px-1.5 py-0 text-[10px]"
                      >
                        {{ labelOr(REPLAY_MODE_LABELS, result.mapping.replay_mode, result.mapping.replay_mode || '-') }}
                      </Badge>
                    </div>
                    <div class="flex flex-wrap gap-2 text-muted-foreground/60">
                      <span>Provider: {{ result.mapping.target_provider }}</span>
                      <span>Endpoint: {{ result.mapping.target_endpoint_id }}</span>
                      <span>Format: {{ result.mapping.target_api_format || '-' }}</span>
                    </div>
                    <div
                      v-if="result.mapping.mapping_source && result.mapping.mapping_source !== 'none'"
                      class="text-muted-foreground/50"
                    >
                      {{ labelOr(MAPPING_SOURCE_LABELS, result.mapping.mapping_source, `映射来源: ${result.mapping.mapping_source}`) }}
                    </div>
                  </div>
                  <div class="border-b">
                    <button
                      class="flex w-full items-center gap-1.5 px-4 py-1.5 text-xs text-muted-foreground transition-colors hover:bg-muted/30"
                      @click="expandedHeaders[pane.key] = !expandedHeaders[pane.key]"
                    >
                      <ChevronRight
                        class="h-3 w-3 shrink-0 transition-transform"
                        :class="{ 'rotate-90': expandedHeaders[pane.key] }"
                      />
                      <span class="font-medium">Headers</span>
                      <span class="ml-0.5 text-muted-foreground/60">({{ Object.keys(pane.headers).length }})</span>
                    </button>
                    <div
                      v-if="expandedHeaders[pane.key] && Object.keys(pane.headers).length > 0"
                      class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 px-4 pb-2.5 font-mono text-[11px]"
                    >
                      <template
                        v-for="(value, name) in pane.headers"
                        :key="name"
                      >
                        <span class="select-none text-right text-muted-foreground/70">{{ name }}</span>
                        <span class="break-all">{{ value }}</span>
                      </template>
                    </div>
                  </div>
                  <div class="flex items-center gap-1.5 border-b px-4 py-1.5 text-xs text-muted-foreground">
                    <span class="h-3 w-3 shrink-0" />
                    <span class="font-medium">Body</span>
                    <span
                      v-if="pane.key === 'response' && result?.url"
                      class="ml-1 truncate font-mono text-[10px] text-muted-foreground/40"
                    >{{ result.url }}</span>
                  </div>
                  <div class="px-4 py-3">
                    <pre
                      v-if="pane.body || pane.key === 'response'"
                      class="whitespace-pre-wrap break-all font-mono text-xs leading-relaxed"
                    >{{ pane.body }}</pre>
                    <div
                      v-else
                      class="text-xs italic text-muted-foreground/50"
                    >
                      {{ t('ui.noRequestBody') }}
                    </div>
                  </div>
                </template>
              </div>
            </section>
          </div>
        </Card>
      </div>
    </Transition>
  </Teleport>
</template>

<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { Check, ChevronRight, Copy, Loader2, Play, X } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import type { MessageKey } from '@/i18n/messages'
import { dashboardApi, type ReplayResponse, type RequestDetail } from '@/api/dashboard'
import { getProvidersSummary } from '@/api/endpoints/providers'
import { getProviderKeys } from '@/api/endpoints/keys'
import type { EndpointAPIKey } from '@/api/endpoints/types'
import { useClipboard } from '@/composables/useClipboard'
import { useEscapeKey } from '@/composables/useEscapeKey'
import Badge from '@/components/ui/badge.vue'
import Button from '@/components/ui/button.vue'
import Card from '@/components/ui/card.vue'
import Separator from '@/components/ui/separator.vue'
import { log } from '@/utils/logger'

const props = defineProps<{
  isOpen: boolean
  requestId: string | null
  detail: RequestDetail | null
}>()

const emit = defineEmits<{ close: [] }>()

type PaneKey = 'request' | 'response'

const REPLAY_MODE_LABELS: Partial<Record<string, MessageKey>> = {
  same_endpoint_reuse: 'ui.reuseTheSameEndpoint',
  same_provider_remap: 'ui.remapWithinTheSameProvider',
  cross_provider_remap: 'ui.remapAcrossProviders',
}
const MAPPING_SOURCE_LABELS: Partial<Record<string, MessageKey>> = {
  original_target_model: 'ui.mappingSourceOriginalTargetModel',
  model_mapping: 'ui.mappingSourceModelMapping',
}


const { t } = useI18n()
const { copyToClipboard } = useClipboard()

const selectedProviderId = ref('')
const selectedKeyId = ref('')
const providers = ref<Array<{ id: string, name: string }>>([])
const keys = ref<EndpointAPIKey[]>([])
const loadingKeys = ref(false)
const replaying = ref(false)
const result = ref<ReplayResponse | null>(null)
const replayError = ref<string | null>(null)
const copied = ref<PaneKey | null>(null)
const expandedHeaders = reactive<Record<PaneKey, boolean>>({ request: false, response: false })

function labelOr(labels: Partial<Record<string, MessageKey>>, value: string, fallback: string) {
  const key = labels[value]
  return key ? t(key) : fallback
}

const stringify = (value: unknown) => (value ? JSON.stringify(value, null, 2) : '')

const panes = computed(() => [
  {
    key: 'request' as const,
    title: t('ui.request'),
    copyTitle: t('ui.copyRequestBody'),
    // Prefer the headers actually sent to the provider.
    headers: props.detail?.provider_request_headers || props.detail?.request_headers || {},
    body: stringify(props.detail?.request_body),
  },
  {
    key: 'response' as const,
    title: t('ui.response'),
    copyTitle: t('ui.copyResponseBody'),
    headers: result.value?.response_headers ?? {},
    body: stringify(result.value?.response_body),
  },
])

watch(() => props.isOpen, async (isOpen) => {
  if (!isOpen) return
  result.value = null
  replayError.value = null
  selectedProviderId.value = ''
  selectedKeyId.value = ''
  keys.value = []
  Object.assign(expandedHeaders, { request: false, response: false })
  try {
    const response = await getProvidersSummary({ page_size: 9999 })
    providers.value = response.items
      .filter(p => p.is_active && p.active_endpoints > 0)
      .map(p => ({ id: p.id, name: p.name }))
  } catch (e) {
    log.error('Failed to load providers:', e)
  }
})

async function onProviderChange() {
  selectedKeyId.value = ''
  keys.value = []
  if (!selectedProviderId.value) return
  loadingKeys.value = true
  try {
    const allKeys = await getProviderKeys(selectedProviderId.value)
    const healthy = allKeys.filter(k => k.health_score > 0 || allKeys.length <= 3)
    keys.value = healthy.length > 0 ? healthy : allKeys
  } catch (e) {
    log.error('Failed to load keys:', e)
  } finally {
    loadingKeys.value = false
  }
}

async function doReplay() {
  if (!props.requestId || replaying.value) return
  replaying.value = true
  replayError.value = null
  result.value = null
  try {
    const params = {
      ...(selectedProviderId.value ? { provider_id: selectedProviderId.value } : {}),
      ...(selectedKeyId.value ? { api_key_id: selectedKeyId.value } : {}),
    }
    result.value = await dashboardApi.replayRequest(props.requestId, Object.keys(params).length > 0 ? params : undefined)
  } catch (e: unknown) {
    const err = e as { response?: { data?: { detail?: string } }, message?: string }
    replayError.value = err?.response?.data?.detail || err?.message || '请求失败'
    log.error('Replay failed:', e)
  } finally {
    replaying.value = false
  }
}

function copyBody(pane: PaneKey, body: string) {
  if (pane === 'request' && !body) return
  copyToClipboard(body, false)
  copied.value = pane
  setTimeout(() => { if (copied.value === pane) copied.value = null }, 2000)
}

useEscapeKey(() => {
  if (props.isOpen) emit('close')
}, { disableOnInput: true, once: false })
</script>

<style scoped>
.fade-enter-active,
.fade-leave-active {
  transition: opacity 0.2s ease;
}
.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}
</style>
