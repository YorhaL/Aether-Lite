<template>
  <section class="space-y-3 rounded-lg border bg-card p-4">
    <div class="flex items-center justify-between gap-2">
      <h4 class="font-medium text-sm">
        {{ t('ui.selectBillingMode') }}
      </h4>
      <slot name="header-actions" />
    </div>
    <Tabs
      :model-value="billingMode"
      @update:model-value="$emit('update:billingMode', String($event))"
    >
      <TabsList class="grid w-full grid-cols-3">
        <TabsTrigger value="token">
          Token
        </TabsTrigger>
        <TabsTrigger value="request">
          {{ t('ui.perRequest') }}
        </TabsTrigger>
        <TabsTrigger value="image">
          {{ t('ui.image') }}
        </TabsTrigger>
      </TabsList>

      <TieredPricingEditor
        v-show="billingMode === 'token' || billingMode === 'image'"
        ref="tieredPricingEditorRef"
        :model-value="tieredPricing"
        class="mt-3"
        :auto-fill-missing-cache-prices="autoFillMissingCachePrices"
        :show-token-pricing="billingMode === 'token'"
        :show-image-pricing="showImagePricing"
        :show-image-editor="billingMode === 'image'"
        :show-processing-tier-controls="showProcessingTierControls"
        :show-processing-tier-multiplier-controls="true"
        @update:model-value="$emit('update:tieredPricing', $event)"
      />

      <TabsContent
        value="request"
        class="pt-2"
      >
        <div class="rounded-lg border bg-muted/20 p-4 space-y-2">
          <Label class="text-xs">{{ t('ui.pricePerRequestUsd') }}</Label>
          <Input
            :model-value="pricePerRequest ?? ''"
            type="number"
            step="0.001"
            min="0"
            class="max-w-48"
            :placeholder="requestPricePlaceholder"
            @update:model-value="$emit('update:pricePerRequest', $event)"
          />
          <p class="text-xs text-muted-foreground">
            {{ requestPriceHint }}
          </p>
        </div>
      </TabsContent>
    </Tabs>
  </section>
</template>

<script setup lang="ts">
import { ref } from 'vue'
import { useI18n } from '@/i18n'
import { Input, Label, Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui'
import TieredPricingEditor from './TieredPricingEditor.vue'
import type { TieredPricingConfig } from '@/api/endpoints/types'

withDefaults(defineProps<{
  billingMode: string
  tieredPricing: TieredPricingConfig | null
  pricePerRequest?: number
  autoFillMissingCachePrices?: boolean
  showImagePricing?: boolean
  showProcessingTierControls?: boolean
  requestPricePlaceholder: string
  requestPriceHint: string
}>(), {
  pricePerRequest: undefined,
  autoFillMissingCachePrices: true,
  showImagePricing: false,
  showProcessingTierControls: true,
})

defineEmits<{
  'update:billingMode': [value: string]
  'update:tieredPricing': [value: TieredPricingConfig | null]
  'update:pricePerRequest': [value: string | number]
}>()

const { t } = useI18n()
const tieredPricingEditorRef = ref<InstanceType<typeof TieredPricingEditor> | null>(null)

defineExpose({
  getValidationError: () => tieredPricingEditorRef.value?.getValidationError() ?? null,
  getFinalPricing: () => tieredPricingEditorRef.value?.getFinalPricing() ?? null,
})
</script>
