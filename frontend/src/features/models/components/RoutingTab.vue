<template>
  <Card class="overflow-hidden">
    <!-- 标题栏 -->
    <div class="px-4 py-3 border-b border-border/60">
      <div class="flex items-center justify-between gap-4">
        <div class="flex items-baseline gap-2">
          <h4 class="text-sm font-semibold">
            {{ t('ui.routePreview') }}
          </h4>
          <template v-if="routingData">
            <span class="text-xs text-muted-foreground">·</span>
            <span class="text-xs text-muted-foreground">
              {{ getSchedulingModeLabel(routingData.scheduling_mode) }}
            </span>
            <span class="text-xs text-muted-foreground">·</span>
            <span class="text-xs text-muted-foreground">
              {{ getPriorityModeLabel(routingData.priority_mode) }}
            </span>
          </template>
        </div>
        <div class="flex items-center gap-2">
          <Button
            variant="ghost"
            size="icon"
            class="h-8 w-8"
            :title="t('ui.linkedProviders')"
            @click="$emit('addProvider')"
          >
            <Link class="w-3.5 h-3.5" />
          </Button>
          <Button
            variant="ghost"
            size="icon"
            class="h-8 w-8"
            :title="t('ui.refresh')"
            @click="loadRoutingData"
          >
            <RefreshCw
              class="w-3.5 h-3.5"
              :class="loading ? 'animate-spin' : ''"
            />
          </Button>
        </div>
      </div>
    </div>

    <!-- 加载状态 -->
    <div
      v-if="loading"
      class="flex items-center justify-center py-12"
    >
      <Loader2 class="w-6 h-6 animate-spin text-primary" />
    </div>

    <template v-else-if="routingData">
      <div class="p-4 space-y-4">
        <!-- 空状态 -->
        <div
          v-if="apiFormatGroups.length === 0"
          class="text-center py-8"
        >
          <Route class="w-10 h-10 mx-auto text-muted-foreground/30 mb-3" />
          <p class="text-sm text-muted-foreground">
            {{ t('ui.noLinkedProviders') }}
          </p>
          <p class="text-xs text-muted-foreground mt-1">
            {{ t('ui.linkAProviderToThisModelFirst') }}
          </p>
        </div>

        <!-- API 格式分组 -->
        <div
          v-for="formatGroup in apiFormatGroups"
          :key="formatGroup.api_format"
          class="border border-border/60 rounded-lg overflow-hidden"
        >
          <!-- 格式标题栏 -->
          <div
            class="px-4 py-3 bg-muted/30 flex items-center justify-between cursor-pointer hover:bg-muted/50 transition-colors"
            @click="toggleFormat(formatGroup.api_format)"
          >
            <div class="flex items-center gap-3">
              <Badge
                variant="secondary"
                class="text-xs font-semibold px-2.5 py-1"
              >
                {{ formatApiFormat(formatGroup.api_format) }}
              </Badge>
            </div>
            <div class="flex items-center gap-3">
              <span class="text-sm text-muted-foreground">
                {{ formatGroup.active_keys }}/{{ formatGroup.total_keys }} Keys
                <span class="mx-1.5">·</span>
                {{ formatGroup.active_providers }}/{{ formatGroup.total_providers }} {{ t('nav.providers') }} </span>
              <ChevronDown
                class="w-4 h-4 text-muted-foreground transition-transform"
                :class="isFormatExpanded(formatGroup.api_format) ? 'rotate-180' : ''"
              />
            </div>
          </div>

          <!-- 展开的内容 -->
          <Transition name="collapse">
            <div v-if="isFormatExpanded(formatGroup.api_format)">
              <!-- ========== 全局 Key 优先模式 ========== -->
              <template v-if="isGlobalKeyMode">
                <div class="py-2 pl-3">
                  <template
                    v-for="(keyGroup, groupIndex) in formatGroup.keyGroups"
                    :key="groupIndex"
                  >
                    <!-- 第一组且有多个 key 时显示调度行为标签 -->
                    <div
                      v-if="groupIndex === 0 && keyGroup.keys.length > 1"
                      class="ml-6 mr-3 mb-1 flex items-center gap-1 text-[10px] text-muted-foreground/60"
                    >
                      <span>{{ samePriorityLabel }}</span>
                    </div>

                    <!-- 该优先级组内的 Keys -->
                    <div
                      v-for="(keyEntry, keyIndex) in keyGroup.keys"
                      :key="keyEntry.key.id"
                      class="flex py-1"
                    >
                      <!-- 左侧：节点 + 连线 -->
                      <div class="w-6 flex flex-col items-center shrink-0">
                        <!-- 上半段连线 -->
                        <div
                          class="w-0.5 flex-1"
                          :class="groupIndex === 0 && keyIndex === 0 ? 'bg-transparent' : 'bg-border'"
                        />
                        <!-- 节点圆点 -->
                        <div
                          class="w-3 h-3 rounded-full border-2 shrink-0"
                          :class="getTimelineNodeClass(keyEntry.key.is_active && keyEntry.provider.is_active && keyEntry.provider.model_is_active, groupIndex === 0 && keyIndex === 0)"
                        />
                        <!-- 下半段连线 -->
                        <div
                          class="w-0.5 flex-1"
                          :class="isLastKeyInFormat(formatGroup, groupIndex, keyIndex) ? 'bg-transparent' : 'bg-border'"
                        />
                      </div>

                      <!-- Key 卡片 -->
                      <div
                        class="flex-1 mr-3"
                        :class="!keyEntry.key.is_active ? 'opacity-50' : ''"
                      >
                        <div
                          class="group rounded-lg transition-all px-3 py-2"
                          :class="getTimelineCardClass(keyEntry.key.is_active && keyEntry.provider.is_active && keyEntry.provider.model_is_active, groupIndex === 0 && keyIndex === 0)"
                        >
                          <div class="flex items-center gap-3">
                            <!-- 优先级标签 -->
                            <div
                              v-if="keyEntry.key.is_active"
                              class="px-1.5 py-0.5 rounded text-[10px] font-medium shrink-0"
                              :class="groupIndex === 0 && keyIndex === 0
                                ? 'bg-primary text-primary-foreground'
                                : 'bg-muted-foreground/20 text-muted-foreground'"
                            >
                              <span v-if="groupIndex === 0 && keyIndex === 0">{{ t('ui.preferred') }}</span>
                              <span v-else>P{{ keyGroup.priority ?? '?' }}</span>
                            </div>

                            <!-- Key 信息：两行 -->
                            <div class="min-w-0 flex-1">
                              <!-- 第一行：Key 名称 -->
                              <div
                                class="text-sm font-medium truncate"
                                :class="keyEntry.key.circuit_breaker_open ? 'text-destructive' : ''"
                              >
                                {{ keyEntry.key.name }}
                              </div>
                              <!-- 第二行：提供商名 · sk · 模型映射 -->
                              <div class="flex items-center gap-1 text-[10px] text-muted-foreground">
                                <span>{{ keyEntry.provider.name }}</span>
                                <span>·</span>
                                <code class="text-muted-foreground/60">{{ keyEntry.key.masked_key }}</code>
                                <!-- Key 白名单映射显示 -->
                                <template v-if="getKeyMatchedModels(keyEntry.key).length > 0">
                                  <span>·</span>
                                  <span
                                    class="text-primary/70"
                                    :title="getKeyMatchedModels(keyEntry.key).join(', ')"
                                  >{{ formatMatchedModels(getKeyMatchedModels(keyEntry.key)) }}</span>
                                </template>
                                <!-- Provider 模型映射显示 -->
                                <template v-else-if="hasModelMapping(keyEntry.provider)">
                                  <span>·</span>
                                  <span class="text-primary/70">{{ keyEntry.provider.provider_model_name }}</span>
                                </template>
                              </div>
                            </div>

                            <RoutingKeyHealth
                              :routing-key="keyEntry.key"
                              :probe-countdown="getKeyProbeCountdown(keyEntry.key)"
                              @recover="handleRecoverKey(keyEntry.key.id, keyEntry.endpoint?.api_format || formatGroup.api_format)"
                            />

                            <!-- 操作按钮 -->
                            <div class="flex items-center shrink-0">
                              <Button
                                variant="ghost"
                                size="icon"
                                class="h-6 w-6"
                                :title="keyEntry.provider.model_is_active ? t('ui.disableThisLink') : t('ui.enableThisLink')"
                                @click.stop="$emit('toggleProviderStatus', keyEntry.provider)"
                              >
                                <Power class="w-3 h-3" />
                              </Button>
                            </div>
                          </div>
                        </div>
                      </div>
                    </div>

                    <!-- 降级标记 -->
                    <div
                      v-if="groupIndex < formatGroup.keyGroups.length - 1"
                      class="flex py-0.5"
                    >
                      <div class="w-6 flex justify-center shrink-0">
                        <div class="w-0.5 h-full bg-border" />
                      </div>
                      <div class="flex items-center gap-1 text-[10px] text-muted-foreground/50">
                        <ArrowDown class="w-3 h-3" />
                        <span>
                          {{ getDemoteLabel(formatGroup.keyGroups[groupIndex + 1].keys.length) }}
                        </span>
                      </div>
                    </div>
                  </template>
                </div>
              </template>

              <!-- ========== 提供商优先模式 ========== -->
              <template v-else>
                <div class="py-2 pl-3">
                  <div
                    v-for="(providerEntry, providerIndex) in formatGroup.providers"
                    :key="`${providerEntry.provider.id}-${providerEntry.endpoint?.id || providerIndex}`"
                  >
                    <!-- 提供商行 -->
                    <div class="flex py-1">
                      <!-- 左侧：节点 + 连线 -->
                      <div class="w-6 flex flex-col items-center shrink-0 self-stretch">
                        <!-- 上半段连线 -->
                        <div
                          class="w-0.5 h-5"
                          :class="providerIndex === 0 ? 'bg-transparent' : 'bg-border'"
                        />
                        <!-- 节点圆点 -->
                        <div
                          class="w-3 h-3 rounded-full border-2 shrink-0"
                          :class="getTimelineNodeClass(providerEntry.provider.is_active && providerEntry.provider.model_is_active, providerIndex === 0)"
                        />
                        <!-- 下半段连线（延伸到底部） -->
                        <div
                          class="w-0.5 flex-1"
                          :class="providerIndex === formatGroup.providers.length - 1 ? 'bg-transparent' : 'bg-border'"
                        />
                      </div>

                      <!-- 提供商卡片 -->
                      <div
                        class="flex-1 mr-3"
                        :class="!providerEntry.provider.is_active || !providerEntry.provider.model_is_active ? 'opacity-50' : ''"
                      >
                        <div
                          class="group rounded-lg transition-all"
                          :class="getTimelineCardClass(providerEntry.provider.is_active && providerEntry.provider.model_is_active, providerIndex === 0)"
                        >
                          <!-- 卡片头部 -->
                          <div
                            class="p-2.5 cursor-pointer"
                            @click="toggleProviderInFormat(formatGroup.api_format, providerEntry.provider.id, providerEntry.endpoint?.id)"
                          >
                            <div class="flex items-center gap-2">
                              <!-- 第一列：优先级标签（固定宽度，用于对齐） -->
                              <div
                                v-if="providerEntry.provider.is_active && providerEntry.provider.model_is_active"
                                class="min-w-8 px-1.5 py-0.5 rounded-full text-[10px] font-medium shrink-0 text-center"
                                :class="providerIndex === 0
                                  ? 'bg-primary text-primary-foreground'
                                  : 'bg-muted-foreground/20 text-muted-foreground'"
                              >
                                <span v-if="providerIndex === 0">{{ t('ui.preferred') }}</span>
                                <span v-else>P{{ providerEntry.provider.provider_priority }}</span>
                              </div>

                              <!-- 第二列：状态指示灯 -->
                              <span
                                class="w-1.5 h-1.5 rounded-full shrink-0"
                                :class="getProviderStatusClass(providerEntry.provider)"
                              />

                              <!-- 第三列：名称(第一行) + URL(第二行) -->
                              <div class="min-w-0 flex-1">
                                <!-- 第一行：提供商名称 + 模型映射 -->
                                <div class="flex items-center gap-1">
                                  <span class="text-sm font-medium truncate">{{ providerEntry.provider.name }}</span>
                                  <span
                                    v-if="hasModelMapping(providerEntry.provider)"
                                    class="text-[10px] text-muted-foreground shrink-0"
                                  >
                                    ({{ providerEntry.provider.provider_model_name }})
                                  </span>
                                </div>
                                <!-- 第二行：Endpoint URL -->
                                <div
                                  v-if="providerEntry.endpoint"
                                  class="text-[10px] text-muted-foreground truncate"
                                >
                                  {{ providerEntry.endpoint.base_url }}{{ providerEntry.endpoint.custom_path || '' }}
                                </div>
                              </div>

                              <!-- 第四列：操作区域 -->
                              <div class="flex items-center gap-1 shrink-0">
                                <!-- Keys 统计 -->
                                <span class="text-[10px] text-muted-foreground">
                                  {{ providerEntry.active_keys }}/{{ providerEntry.keys.length }} Keys
                                </span>
                                <!-- 操作按钮 -->
                                <Button
                                  variant="ghost"
                                  size="icon"
                                  class="h-6 w-6"
                                  :title="providerEntry.provider.model_is_active ? t('ui.disableThisLink') : t('ui.enableThisLink')"
                                  @click.stop="$emit('toggleProviderStatus', providerEntry.provider)"
                                >
                                  <Power class="w-3 h-3" />
                                </Button>
                                <!-- 展开图标 -->
                                <ChevronDown
                                  class="w-3.5 h-3.5 text-muted-foreground transition-transform"
                                  :class="isProviderInFormatExpanded(formatGroup.api_format, providerEntry.provider.id, providerEntry.endpoint?.id) ? 'rotate-180' : ''"
                                />
                              </div>
                            </div>
                          </div>

                          <!-- 展开的 Keys 详情 -->
                          <Transition name="collapse">
                            <div
                              v-if="isProviderInFormatExpanded(formatGroup.api_format, providerEntry.provider.id, providerEntry.endpoint?.id)"
                              class="border-t border-border/30 p-2.5"
                            >
                              <!-- 模型映射显示 -->
                              <div
                                v-if="hasModelMapping(providerEntry.provider)"
                                class="flex items-center gap-1.5 text-[10px] text-muted-foreground mb-2 px-1"
                              >
                                <span class="text-muted-foreground/60">{{ t('ui.mapping40df04b') }}</span>
                                <span class="text-primary/70 font-medium">{{ providerEntry.provider.provider_model_name }}</span>
                              </div>
                              <!-- Keys 列表 -->
                              <div
                                v-if="providerEntry.keys.length > 0"
                                class="relative"
                              >
                                <div
                                  v-for="(group, groupIndex) in providerEntry.keyPriorityGroups"
                                  :key="groupIndex"
                                >
                                  <!-- 第一组且有多个 key 时显示调度行为标签 -->
                                  <div
                                    v-if="groupIndex === 0 && group.keys.length > 1"
                                    class="flex items-center gap-1 text-[10px] text-muted-foreground/60 mb-0.5 ml-4"
                                  >
                                    <span>{{ samePriorityLabel }}</span>
                                  </div>

                                  <!-- 该优先级组内的 Keys -->
                                  <div class="relative">
                                    <!-- 垂直主干线 -->
                                    <div
                                      v-if="group.keys.length > 1"
                                      class="absolute left-1 top-2 w-px bg-border"
                                      :style="{ height: `calc(100% - 1rem)` }"
                                    />

                                    <div
                                      v-for="(key, keyIndex) in group.keys"
                                      :key="key.id"
                                      class="relative flex items-center gap-2"
                                    >
                                      <!-- 第一列：节点（与优先级标签对齐，min-w-8） -->
                                      <div class="min-w-8 flex items-center justify-center shrink-0">
                                        <div
                                          class="w-2 h-2 rounded-full border-2 z-10"
                                          :class="groupIndex === 0 && keyIndex === 0
                                            ? 'bg-primary border-primary'
                                            : 'bg-background border-muted-foreground/40'"
                                        />
                                      </div>

                                      <!-- 第二列：状态灯（与提供商状态灯对齐） -->
                                      <span
                                        class="w-1.5 h-1.5 rounded-full shrink-0"
                                        :class="getKeyStatusClass(key)"
                                      />

                                      <!-- 第三列：Key 信息 -->
                                      <div
                                        class="flex-1 min-w-0 flex items-center gap-1.5 px-2 py-1 my-0.5 rounded text-xs"
                                        :class="[
                                          groupIndex === 0 ? 'bg-primary/5' : 'bg-muted/30',
                                          !key.is_active ? 'opacity-50' : ''
                                        ]"
                                        :title="getKeyTooltip(key)"
                                      >
                                        <!-- 名称 + sk + 映射（垂直堆叠） -->
                                        <div class="min-w-0 flex flex-col">
                                          <span
                                            class="font-medium truncate"
                                            :class="key.circuit_breaker_open ? 'text-destructive' : ''"
                                          >
                                            {{ key.name }}
                                          </span>
                                          <div class="flex items-center gap-1">
                                            <code class="font-mono text-[10px] text-muted-foreground/60">
                                              {{ key.masked_key }}
                                            </code>
                                            <template v-if="getKeyMatchedModels(key).length > 0">
                                              <span class="text-[10px] text-muted-foreground/40">·</span>
                                              <span
                                                class="text-[10px] text-primary/70"
                                                :title="getKeyMatchedModels(key).join(', ')"
                                              >{{ formatMatchedModels(getKeyMatchedModels(key)) }}</span>
                                            </template>
                                          </div>
                                        </div>
                                        <span class="flex-1" />
                                        <RoutingKeyHealth
                                          :routing-key="key"
                                          :probe-countdown="getKeyProbeCountdown(key)"
                                          compact
                                          @recover="handleRecoverKey(key.id, providerEntry.endpoint?.api_format || formatGroup.api_format)"
                                        />
                                      </div>
                                    </div>
                                  </div>

                                  <!-- 优先级组之间的降级标记 -->
                                  <div
                                    v-if="groupIndex < providerEntry.keyPriorityGroups.length - 1"
                                    class="flex items-center my-0.5 text-[10px] text-muted-foreground/50"
                                  >
                                    <!-- 箭头居中于节点列 -->
                                    <div class="min-w-8 flex items-center justify-center shrink-0">
                                      <ArrowDown class="w-3 h-3" />
                                    </div>
                                    <span>
                                      {{ getDemoteLabel(providerEntry.keyPriorityGroups[groupIndex + 1].keys.length) }}
                                    </span>
                                  </div>
                                </div>
                              </div>

                              <div
                                v-else
                                class="text-[10px] text-muted-foreground"
                              >
                                {{ t('ui.noKeysAvailable') }}
                              </div>
                            </div>
                          </Transition>
                        </div>
                      </div>
                    </div>

                    <!-- 降级标记 -->
                    <div
                      v-if="providerIndex < formatGroup.providers.length - 1"
                      class="flex py-0.5"
                    >
                      <div class="w-6 flex justify-center shrink-0">
                        <div class="w-0.5 h-full bg-border" />
                      </div>
                      <div class="flex items-center gap-1 text-[10px] text-muted-foreground/50">
                        <ArrowDown class="w-3 h-3" />
                        <span>{{ t('ui.fallback') }}</span>
                      </div>
                    </div>
                  </div>
                </div>
              </template>
            </div>
          </Transition>
        </div>
      </div>
    </template>

    <!-- 错误状态 -->
    <div
      v-else-if="error"
      class="p-8 text-center"
    >
      <AlertCircle class="w-12 h-12 mx-auto text-destructive/50 mb-3" />
      <p class="text-sm text-destructive">
        {{ error }}
      </p>
      <Button
        variant="outline"
        size="sm"
        class="mt-4"
        @click="loadRoutingData"
      >
        {{ t('common.retry') }}
      </Button>
    </div>
  </Card>
</template>

<script setup lang="ts">
import { useI18n, type MessageKey } from '@/i18n'

import { ref, computed, watch, onMounted } from 'vue'
import {
  RefreshCw,
  Loader2,
  ArrowDown,
  ChevronDown,
  Route,
  AlertCircle,
  Power,
  Link
} from 'lucide-vue-next'
import { Badge, Button, Card } from '@/components/ui'
import RoutingKeyHealth from './RoutingKeyHealth.vue'
import {
  getGlobalModelRoutingPreview,
  type ModelRoutingPreviewResponse,
  type RoutingProviderInfo,
  type RoutingKeyInfo,
  type RoutingEndpointInfo
} from '@/api/global-models'
import { API_FORMAT_ORDER } from '@/api/endpoints/types'
import { formatApiFormat } from '@/api/endpoints/types/api-format'
import { recoverKeyHealth } from '@/api/endpoints/health'
import { parseApiError } from '@/utils/errorParser'
import { useToast } from '@/composables/useToast'
import { useCountdownTimer, getProbeCountdown } from '@/composables/useCountdownTimer'
import { MAX_MODEL_NAME_LENGTH, createLRURegexCache, getCompiledModelMappingRegex } from '@/features/models/utils/model-mapping-regex'

const props = defineProps<{
  globalModelId: string
  routingData?: ModelRoutingPreviewResponse | null
  loading?: boolean
  error?: string | null
}>()

const emit = defineEmits<{
  editProvider: [provider: RoutingProviderInfo]
  toggleProviderStatus: [provider: RoutingProviderInfo]
  deleteProvider: [provider: RoutingProviderInfo]
  addProvider: []
  refresh: []
}>()

const { t } = useI18n()

const { success: showSuccess, error: showError } = useToast()
const { tick: countdownTick, start: startCountdownTimer } = useCountdownTimer()

// 使用外部传入的数据或内部状态
const internalRoutingData = ref<ModelRoutingPreviewResponse | null>(null)
const internalLoading = ref(false)
const internalError = ref<string | null>(null)

// 计算属性：优先使用外部传入的数据
const routingData = computed(() => props.routingData ?? internalRoutingData.value)
const loading = computed(() => props.loading ?? internalLoading.value)
const error = computed(() => props.error ?? internalError.value)

const modelMappingRegexCache = createLRURegexCache(200)
const keyMatchedModelsCache = new Map<string, string[]>()
const compiledGlobalModelMappingRegexes = ref<RegExp[]>([])

// 是否为全局 Key 优先模式
const isGlobalKeyMode = computed(() => routingData.value?.priority_mode === 'global_key')

// ========== 数据结构定义 ==========

interface KeyPriorityGroup {
  priority: number | null
  keys: RoutingKeyInfo[]
}

interface FormatProviderEntry {
  provider: RoutingProviderInfo
  endpoint: RoutingEndpointInfo | null
  keys: RoutingKeyInfo[]
  keyPriorityGroups: KeyPriorityGroup[]
  active_keys: number
  priority_api_format: string
}

interface GlobalKeyEntry {
  key: RoutingKeyInfo
  provider: RoutingProviderInfo
  endpoint: RoutingEndpointInfo | null
  priority_api_format: string
}

interface GlobalKeyGroup {
  priority: number | null
  keys: GlobalKeyEntry[]
}

interface ApiFormatGroup {
  api_format: string
  providers: FormatProviderEntry[]
  keyGroups: GlobalKeyGroup[]
  total_providers: number
  active_providers: number
  total_keys: number
  active_keys: number
}

function resolvedGlobalKeyPriority(keyEntry: GlobalKeyEntry): number {
  const value = keyEntry.key.global_priority_by_format?.[keyEntry.priority_api_format]
  return typeof value === 'number' ? value : 999
}

function groupKeysByPriority(keys: RoutingKeyInfo[]): KeyPriorityGroup[] {
  const groups = new Map<number, KeyPriorityGroup>()
  for (const key of keys) {
    const priority = key.internal_priority ?? 999
    let group = groups.get(priority)
    if (!group) {
      group = { priority: priority === 999 ? null : priority, keys: [] }
      groups.set(priority, group)
    }
    group.keys.push(key)
  }
  return Array.from(groups.values()).sort((a, b) => (a.priority ?? 999) - (b.priority ?? 999))
}

const apiFormatGroups = computed<ApiFormatGroup[]>(() => {
  if (!routingData.value) return []

  const formatMap = new Map<string, { providers: FormatProviderEntry[]; allKeys: GlobalKeyEntry[] }>()
  for (const provider of routingData.value.providers) {
    for (const endpoint of provider.endpoints || []) {
      const format = endpoint.api_format.trim().toLowerCase()
      let data = formatMap.get(format)
      if (!data) {
        data = { providers: [], allKeys: [] }
        formatMap.set(format, data)
      }
      const keys = endpoint.keys || []
      data.providers.push({
        provider,
        endpoint,
        keys,
        keyPriorityGroups: groupKeysByPriority(keys),
        active_keys: endpoint.active_keys || 0,
        priority_api_format: endpoint.api_format,
      })
      for (const key of keys) {
        data.allKeys.push({ key, provider, endpoint, priority_api_format: endpoint.api_format })
      }
    }
  }

  const groups: ApiFormatGroup[] = []
  for (const [format, data] of formatMap) {
    const sortedProviders = [...data.providers].sort((a, b) => {
      const aActive = a.provider.is_active && a.provider.model_is_active
      const bActive = b.provider.is_active && b.provider.model_is_active
      return aActive !== bActive ? (bActive ? 1 : -1) : a.provider.provider_priority - b.provider.provider_priority
    })

    const keyGroupMap = new Map<number, GlobalKeyGroup>()
    for (const keyEntry of data.allKeys) {
      const priority = resolvedGlobalKeyPriority(keyEntry)
      let group = keyGroupMap.get(priority)
      if (!group) {
        group = { priority: priority === 999 ? null : priority, keys: [] }
        keyGroupMap.set(priority, group)
      }
      group.keys.push(keyEntry)
    }

    const keyGroups = Array.from(keyGroupMap.values())
      .sort((a, b) => (a.priority ?? 999) - (b.priority ?? 999))
      .map(group => ({
        ...group,
        keys: group.keys.sort((a, b) => {
          const aActive = a.key.is_active && a.provider.is_active && a.provider.model_is_active
          const bActive = b.key.is_active && b.provider.is_active && b.provider.model_is_active
          return aActive !== bActive ? (bActive ? 1 : -1) : b.key.health_score - a.key.health_score
        }),
      }))

    groups.push({
      api_format: format,
      providers: sortedProviders,
      keyGroups,
      total_providers: sortedProviders.length,
      active_providers: sortedProviders.filter(e => e.provider.is_active && e.provider.model_is_active && e.endpoint?.is_active && e.active_keys > 0).length,
      total_keys: sortedProviders.reduce((sum, e) => sum + e.keys.length, 0),
      active_keys: sortedProviders.reduce((sum, e) => sum + e.active_keys, 0),
    })
  }

  return groups.sort((a, b) => {
    const aIndex = API_FORMAT_ORDER.indexOf(a.api_format)
    const bIndex = API_FORMAT_ORDER.indexOf(b.api_format)
    if (aIndex === -1 && bIndex === -1) return a.api_format.localeCompare(b.api_format)
    return aIndex === -1 ? 1 : bIndex === -1 ? -1 : aIndex - bIndex
  })
})

const expandedFormats = ref<Set<string>>(new Set())
const expandedProvidersInFormat = ref<Set<string>>(new Set())

function toggleSetEntry(target: Set<string>, key: string) {
  if (target.has(key)) target.delete(key)
  else target.add(key)
}

const isFormatExpanded = (format: string) => expandedFormats.value.has(format)
const toggleFormat = (format: string) => toggleSetEntry(expandedFormats.value, format)
const providerFormatKey = (format: string, providerId: string, endpointId?: string) =>
  endpointId ? `${format}:${providerId}:${endpointId}` : `${format}:${providerId}`
const isProviderInFormatExpanded = (format: string, providerId: string, endpointId?: string) =>
  expandedProvidersInFormat.value.has(providerFormatKey(format, providerId, endpointId))
const toggleProviderInFormat = (format: string, providerId: string, endpointId?: string) =>
  toggleSetEntry(expandedProvidersInFormat.value, providerFormatKey(format, providerId, endpointId))

function syncCompiledMappingRegexes(patterns?: string[] | null) {
  modelMappingRegexCache.clear()
  keyMatchedModelsCache.clear()
  compiledGlobalModelMappingRegexes.value = (patterns || [])
    .map(pattern => getCompiledModelMappingRegex(pattern, modelMappingRegexCache))
    .filter((regex): regex is RegExp => regex !== null)
}

async function loadRoutingData() {
  if (props.routingData !== undefined) {
    emit('refresh')
    return
  }
  if (!props.globalModelId) return
  syncCompiledMappingRegexes([])
  internalLoading.value = true
  internalError.value = null
  try {
    const data = await getGlobalModelRoutingPreview(props.globalModelId)
    internalRoutingData.value = data
    syncCompiledMappingRegexes(data.global_model_mappings)
  } catch (err: unknown) {
    internalError.value = parseApiError(err, t('ui.failedToLoad'))
  } finally {
    internalLoading.value = false
  }
}

watch(() => props.routingData, (data) => {
  if (data) syncCompiledMappingRegexes(data.global_model_mappings)
}, { immediate: true })

const SCHEDULING_MODE_KEYS: Record<string, MessageKey> = {
  cache_affinity: 'ui.cacheAffinity951ca1e',
  fixed_order: 'ui.fixedOrder2d32d74',
  load_balance: 'ui.loadBalancing9550295',
}

function getSchedulingModeLabel(mode: string): string {
  const key = SCHEDULING_MODE_KEYS[mode]
  return key ? t(key) : mode
}

const samePriorityLabel = computed(() =>
  getSchedulingModeLabel(routingData.value?.scheduling_mode || 'cache_affinity'),
)

const getDemoteLabel = (nextGroupKeyCount: number) =>
  nextGroupKeyCount > 1 ? `降级 · ${samePriorityLabel.value}` : t('ui.fallback')

const PRIORITY_MODE_KEYS: Record<string, MessageKey> = {
  provider: 'ui.providerFirst',
  global_key: 'ui.globalKeyFirst',
}

function getPriorityModeLabel(mode: string): string {
  const key = PRIORITY_MODE_KEYS[mode]
  return key ? t(key) : mode
}

const hasModelMapping = (provider: RoutingProviderInfo) => !!provider.provider_model_name

function getKeyMatchedModels(key: RoutingKeyInfo): string[] {
  const cached = keyMatchedModelsCache.get(key.id)
  if (cached !== undefined) return cached
  const globalModelName = routingData.value?.global_model_name
  const patterns = compiledGlobalModelMappingRegexes.value
  const matched = (!key.allowed_models?.length || !globalModelName || patterns.length === 0)
    ? []
    : key.allowed_models.filter(allowed =>
        allowed !== globalModelName
        && allowed.length <= MAX_MODEL_NAME_LENGTH
        && patterns.some(regex => regex.test(allowed)),
      )
  keyMatchedModelsCache.set(key.id, matched)
  return matched
}

const formatMatchedModels = (models: string[]) =>
  models.length <= 1 ? (models[0] || '') : `${models[0]} +${models.length - 1}`

const getProviderStatusClass = (provider: RoutingProviderInfo) =>
  !provider.is_active ? 'bg-gray-400' : !provider.model_is_active ? 'bg-yellow-500' : 'bg-green-500'

const getTimelineNodeClass = (active: boolean, isFirst: boolean) =>
  !active ? 'bg-muted border-muted-foreground/30' : isFirst ? 'bg-primary border-primary' : 'bg-background border-border'

const getTimelineCardClass = (active: boolean, isFirst: boolean) =>
  !active ? 'bg-muted/30 border border-border/40' : isFirst ? 'bg-primary/5 border border-primary/30 shadow-sm' : 'bg-muted/20 border border-border/50 hover:border-border'

const isLastKeyInFormat = (formatGroup: ApiFormatGroup, groupIndex: number, keyIndex: number) =>
  groupIndex === formatGroup.keyGroups.length - 1 && keyIndex === formatGroup.keyGroups[groupIndex].keys.length - 1

function getKeyStatusClass(key: RoutingKeyInfo): string {
  if (!key.is_active) return 'bg-gray-400'
  if (key.circuit_breaker_open || (key.health_score ?? 1) < 0.5) return 'bg-red-500'
  return (key.health_score ?? 1) < 0.8 ? 'bg-yellow-500' : 'bg-green-500'
}

function getKeyTooltip(key: RoutingKeyInfo): string {
  const parts = [`名称: ${key.name}`, `健康度: ${((key.health_score || 0) * 100).toFixed(0)}%`]
  if (!key.is_active) parts.push('状态: 禁用')
  else if (key.circuit_breaker_open) parts.push(`熔断中: ${key.circuit_breaker_formats.join(', ')}`)
  return parts.join('\n')
}

function getKeyProbeCountdown(key: RoutingKeyInfo): string {
  if (!key.circuit_breaker_open) return ''
  const countdown = getProbeCountdown(key.next_probe_at, countdownTick.value)
  return countdown ? ` · ${countdown}` : ''
}

// 恢复 Key 健康状态（仅恢复指定 API 格式）
async function handleRecoverKey(keyId: string, apiFormat: string) {
  try {
    const result = await recoverKeyHealth(keyId, apiFormat)
    // 通知父组件刷新数据
    emit('refresh')
    showSuccess(result.message || t('ui.keyRestored'))
  } catch (err: unknown) {
    showError(parseApiError(err, t('ui.failedToRestoreKeyb310eed')), t('ui.error'))
  }
}

// 监听 globalModelId 变化
watch(() => props.globalModelId, () => {
  expandedFormats.value.clear()
  expandedProvidersInFormat.value.clear()
  // 如果没有外部数据，才自己加载
  if (props.routingData === undefined) {
    loadRoutingData()
  }
}, { immediate: false })

onMounted(() => {
  // 如果没有外部数据，才自己加载
  if (props.routingData === undefined) {
    loadRoutingData()
  }
  startCountdownTimer()
})

// 暴露方法给父组件
defineExpose({
  loadRoutingData
})

</script>

<style scoped>
.collapse-enter-active,
.collapse-leave-active {
  transition: all 0.2s ease;
  overflow: hidden;
}

.collapse-enter-from,
.collapse-leave-to {
  opacity: 0;
  max-height: 0;
}

.collapse-enter-to,
.collapse-leave-from {
  opacity: 1;
  max-height: 500px;
}
</style>
