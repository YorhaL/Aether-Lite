<template>
  <!-- 模型详情抽屉 -->
  <Drawer
    :open="open && !!model"
    :close-on-backdrop="!hasBlockingDialogOpen"
    :close-on-escape="!hasBlockingDialogOpen"
    @close="handleClose"
  >
    <template v-if="model">
      <div class="sticky top-0 z-10 bg-background border-b p-4 sm:p-6">
        <div class="flex items-start justify-between gap-3 sm:gap-4">
          <div class="space-y-1 flex-1 min-w-0">
            <div class="flex items-center gap-2">
              <h3 class="text-lg sm:text-xl font-bold truncate">
                {{ model.display_name }}
              </h3>
              <Badge
                :variant="model.is_active ? 'default' : 'secondary'"
                class="text-xs shrink-0"
              >
                {{ model.is_active ? t('ui.activee85e590') : t('ui.disable4e6fd0e') }}
              </Badge>
            </div>
            <div class="flex items-center gap-2 text-sm text-muted-foreground min-w-0">
              <span class="font-mono shrink-0">{{ model.name }}</span>
              <button
                class="p-0.5 rounded hover:bg-muted transition-colors shrink-0"
                :title="t('ui.copyModelId')"
                @click="copyToClipboard(model.name)"
              >
                <Copy class="w-3 h-3" />
              </button>
              <template v-if="model.config?.description">
                <span class="shrink-0">·</span>
                <span
                  class="text-xs truncate"
                  :title="model.config?.description"
                >{{ model.config?.description }}</span>
              </template>
            </div>
          </div>
          <div class="flex items-center gap-1 shrink-0">
            <Button
              variant="ghost"
              size="icon"
              :title="t('ui.editModel')"
              @click="$emit('editModel', model)"
            >
              <Edit class="w-4 h-4" />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              :title="model.is_active ? t('ui.clickToDisable') : t('ui.clickToEnable')"
              @click="$emit('toggleModelStatus', model)"
            >
              <Power class="w-4 h-4" />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              :title="t('ui.close')"
              @click="handleClose"
            >
              <X class="w-4 h-4" />
            </Button>
          </div>
        </div>
      </div>

      <div class="p-4 sm:p-6">
        <!-- 自定义 Tab 切换 -->
        <div class="flex gap-1 p-1 bg-muted/40 rounded-lg mb-4">
          <button
            v-for="tab in detailTabs"
            :key="tab.value"
            type="button"
            class="flex-1 px-2 sm:px-4 py-2 text-xs sm:text-sm font-medium rounded-md transition-all duration-200"
            :class="detailTab === tab.value
              ? 'bg-primary text-primary-foreground shadow-sm'
              : 'text-muted-foreground hover:text-foreground hover:bg-background/50'"
            @click="detailTab = tab.value"
          >
            <template v-if="tab.shortLabel">
              <span class="hidden sm:inline">{{ tab.label }}</span>
              <span class="sm:hidden">{{ tab.shortLabel }}</span>
            </template>
            <template v-else>
              {{ tab.label }}
            </template>
          </button>
        </div>

        <!-- Tab 内容 -->
        <div
          v-show="detailTab === 'basic'"
          class="space-y-6"
        >
          <!-- 基础属性 -->
          <div class="space-y-4">
            <h4 class="font-semibold text-sm">
              {{ t('ui.basicProperties') }}
            </h4>
            <div class="grid grid-cols-2 gap-4">
              <div>
                <Label class="text-xs text-muted-foreground">{{ t('ui.createdAt') }}</Label>
                <p class="text-sm mt-1">
                  {{ formatDateOnly(model.created_at) }}
                </p>
              </div>
            </div>
          </div>

          <!-- 默认定价 -->
          <ModelPricingDetails
            :title="t('ui.defaultPricing38e2f59')"
            :pricing="model.default_tiered_pricing"
            :price-per-request="model.default_price_per_request"
            show-image-pricing
            detailed-cache-labels
          />

          <!-- 统计信息 -->
          <div class="space-y-3">
            <h4 class="font-semibold text-sm">
              {{ t('ui.statistics') }}
            </h4>
            <div class="grid grid-cols-2 gap-3">
              <div class="p-3 rounded-lg border bg-muted/20">
                <div class="flex items-center justify-between">
                  <Label class="text-xs text-muted-foreground">{{ t('ui.linkedProviders') }}</Label>
                  <Building2 class="w-4 h-4 text-muted-foreground" />
                </div>
                <p class="text-2xl font-bold mt-1">
                  {{ model.active_provider_count || 0 }}<span class="text-sm text-muted-foreground font-normal">/{{ model.provider_count || 0 }}</span>
                </p>
              </div>
              <div class="p-3 rounded-lg border bg-muted/20">
                <div class="flex items-center justify-between">
                  <Label class="text-xs text-muted-foreground">{{ t('ui.callCount') }}</Label>
                  <BarChart3 class="w-4 h-4 text-muted-foreground" />
                </div>
                <p class="text-2xl font-bold mt-1">
                  {{ model.usage_count || 0 }}
                </p>
              </div>
            </div>
          </div>
        </div>

        <!-- Tab 2: 链路控制 -->
        <div v-show="detailTab === 'routing'">
          <RoutingTab
            v-if="model"
            ref="routingTabRef"
            :global-model-id="model.id"
            :routing-data="routingData"
            :loading="routingLoading"
            :error="routingError"
            @refresh="loadRoutingData"
            @add-provider="$emit('addProvider')"
            @edit-provider="emitLegacyProvider('editProvider', $event)"
            @toggle-provider-status="emitLegacyProvider('toggleProviderStatus', $event)"
            @delete-provider="emitLegacyProvider('deleteProvider', $event)"
          />
        </div>

        <!-- Tab 3: 模型映射 -->
        <div v-show="detailTab === 'mappings'">
          <ModelMappingsTab
            v-if="model"
            ref="modelMappingsTabRef"
            :global-model-id="model.id"
            :model-name="model.name"
            :mappings="model.config?.model_mappings || []"
            :routing-data="routingData"
            :loading-preview="routingLoading"
            @update="handleMappingsUpdate"
            @refresh="loadRoutingData"
            @link-provider="(providerId) => $emit('linkProvider', providerId)"
            @link-providers="(providerIds) => $emit('linkProviders', providerIds)"
          />
        </div>
      </div>
    </template>
  </Drawer>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { BarChart3, Building2, Copy, Edit, Power, X } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import Drawer from '@/components/ui/drawer/Drawer.vue'
import { Badge, Button, Label } from '@/components/ui'
import { useClipboard } from '@/composables/useClipboard'
import RoutingTab from './RoutingTab.vue'
import ModelMappingsTab from './ModelMappingsTab.vue'
import ModelPricingDetails from './ModelPricingDetails.vue'
import { parseApiError } from '@/utils/errorParser'
import { formatDateOnly } from '@/utils/format'
import { getGlobalModelRoutingPreview, type GlobalModelResponse, type RoutingProviderInfo } from '@/api/global-models'
import type { ModelProviderReference, ModelRoutingPreviewResponse } from '@/api/endpoints/types'

interface Props {
  model: GlobalModelResponse | null
  open: boolean
  hasBlockingDialogOpen?: boolean
}

const props = withDefaults(defineProps<Props>(), {
  hasBlockingDialogOpen: false,
})

const emit = defineEmits<{
  'update:open': [value: boolean]
  'editModel': [model: GlobalModelResponse]
  'toggleModelStatus': [model: GlobalModelResponse]
  'addProvider': []
  'editProvider': [provider: ModelProviderReference]
  'deleteProvider': [provider: ModelProviderReference]
  'toggleProviderStatus': [provider: ModelProviderReference]
  'refreshModel': []
  'linkProvider': [providerId: string]
  'linkProviders': [providerIds: string[]]
}>()

const { t } = useI18n()
const { copyToClipboard } = useClipboard()

const routingTabRef = ref<InstanceType<typeof RoutingTab> | null>(null)
const modelMappingsTabRef = ref<InstanceType<typeof ModelMappingsTab> | null>(null)

const routingData = ref<ModelRoutingPreviewResponse | null>(null)
const routingLoading = ref(false)
const routingError = ref<string | null>(null)
const detailTab = ref<'basic' | 'routing' | 'mappings'>('basic')

const detailTabs = computed<Array<{ value: 'basic' | 'routing' | 'mappings'; label: string; shortLabel?: string }>>(() => [
  { value: 'basic', label: t('ui.basicInformation') },
  { value: 'routing', label: t('ui.routeControl'), shortLabel: t('ui.route') },
  { value: 'mappings', label: t('guide.nav.concepts.modelMapping'), shortLabel: t('ui.mapping') },
])

async function loadRoutingData() {
  if (!props.model?.id) return
  routingLoading.value = true
  routingError.value = null
  try {
    routingData.value = await getGlobalModelRoutingPreview(props.model.id)
  } catch (err: unknown) {
    routingError.value = parseApiError(err, t('ui.failedToLoad'))
  } finally {
    routingLoading.value = false
  }
}

function emitLegacyProvider(
  eventName: 'editProvider' | 'toggleProviderStatus' | 'deleteProvider',
  provider: RoutingProviderInfo,
) {
  const payload: ModelProviderReference = {
    id: provider.id,
    model_id: provider.model_id,
    name: provider.name,
    is_active: provider.model_is_active,
  }
  if (eventName === 'editProvider') emit('editProvider', payload)
  else if (eventName === 'toggleProviderStatus') emit('toggleProviderStatus', payload)
  else emit('deleteProvider', payload)
}

function handleMappingsUpdate(_mappings: string[]) {
  emit('refreshModel')
}

function handleClose() {
  if (!props.hasBlockingDialogOpen) {
    emit('update:open', false)
  }
}

watch(() => props.open, (newOpen) => {
  if (newOpen) {
    detailTab.value = 'basic'
    loadRoutingData()
  } else {
    routingData.value = null
    routingError.value = null
  }
})

defineExpose({
  refreshRoutingData: loadRoutingData,
})
</script>
