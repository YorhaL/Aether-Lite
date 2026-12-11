<template>
  <Drawer
    :open="open && !!model"
    @close="emit('update:open', false)"
  >
    <template v-if="model">
      <!-- 标题栏 -->
      <div class="sticky top-0 z-10 bg-background border-b p-4 sm:p-6">
        <div class="flex items-start justify-between gap-3 sm:gap-4">
          <div class="space-y-1 flex-1 min-w-0">
            <h3 class="text-lg sm:text-xl font-bold truncate">
              {{ model.display_name || model.name }}
            </h3>
            <div class="flex items-center gap-2">
              <Badge
                :variant="model.is_active ? 'default' : 'secondary'"
                class="text-xs"
              >
                {{ model.is_active ? t('ui.available4d99c97') : t('ui.disable4e6fd0e') }}
              </Badge>
              <span class="text-sm text-muted-foreground font-mono">{{ model.name }}</span>
              <button
                class="p-0.5 rounded hover:bg-muted transition-colors"
                :title="t('ui.copyModelId')"
                @click="copyToClipboard(model.name)"
              >
                <Copy class="w-3 h-3 text-muted-foreground" />
              </button>
            </div>
            <p
              v-if="model.config?.description"
              class="text-xs text-muted-foreground"
            >
              {{ model.config?.description }}
            </p>
          </div>
          <Button
            variant="ghost"
            size="icon"
            :title="t('ui.close')"
            @click="emit('update:open', false)"
          >
            <X class="w-4 h-4" />
          </Button>
        </div>
      </div>

      <div class="p-4 sm:p-6 space-y-6">
        <!-- 模型能力 -->
        <div class="space-y-3">
          <h4 class="font-semibold text-sm">
            {{ t('ui.modelCapabilities') }}
          </h4>
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <div
              v-for="item in capabilities"
              :key="item.title"
              class="flex items-center gap-2 p-3 rounded-lg border"
            >
              <component
                :is="item.icon"
                class="w-5 h-5 text-muted-foreground"
              />
              <div class="flex-1">
                <p class="text-sm font-medium">
                  {{ item.title }}
                </p>
                <p class="text-xs text-muted-foreground">
                  {{ item.subtitle }}
                </p>
              </div>
              <Badge
                :variant="item.supported ? 'default' : 'secondary'"
                class="text-xs"
              >
                {{ item.supported ? t('ui.supported') : t('ui.notSupported') }}
              </Badge>
            </div>
          </div>
        </div>

        <!-- 定价信息 -->
        <ModelPricingDetails
          :title="t('ui.pricing')"
          :pricing="model.default_tiered_pricing"
          :price-per-request="model.default_price_per_request"
        />
      </div>
    </template>
  </Drawer>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { Brain, Copy, Database, Eye, Image as ImageIcon, Wrench, X, Zap } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import Drawer from '@/components/ui/drawer/Drawer.vue'
import { Badge, Button } from '@/components/ui'
import { useClipboard } from '@/composables/useClipboard'
import ModelPricingDetails from './ModelPricingDetails.vue'
import type { PublicGlobalModel } from '@/api/public-models'

interface Props {
  model: PublicGlobalModel | null
  open: boolean
}

const props = defineProps<Props>()

const emit = defineEmits<{
  'update:open': [value: boolean]
}>()

const { t } = useI18n()
const { copyToClipboard } = useClipboard()

function supportsEmbedding(model: PublicGlobalModel): boolean {
  return model.supports_embedding === true
    || model.supported_capabilities?.includes('embedding') === true
    || model.config?.embedding === true
    || model.config?.model_type === 'embedding'
    || (Array.isArray(model.config?.api_formats) && model.config.api_formats.some((format) => {
      const value = String(format).trim().toLowerCase()
      return value.endsWith(':embedding') || value === 'aliyun:multimodal_embedding'
    }))
}

const capabilities = computed(() => {
  const m = props.model
  if (!m) return []
  return [
    { icon: Zap, title: 'Streaming', subtitle: t('ui.streaming'), supported: m.config?.streaming !== false },
    { icon: ImageIcon, title: 'Image Generation', subtitle: t('ui.imageGeneration'), supported: m.config?.image_generation === true },
    { icon: Database, title: 'Embedding', subtitle: t('ui.embeddings'), supported: supportsEmbedding(m) },
    { icon: Eye, title: 'Vision', subtitle: t('ui.vision'), supported: m.config?.vision === true },
    { icon: Wrench, title: 'Tool Use', subtitle: t('ui.toolCalling'), supported: m.config?.function_calling === true },
    { icon: Brain, title: 'Extended Thinking', subtitle: t('ui.reasoning'), supported: m.config?.extended_thinking === true },
  ]
})
</script>
