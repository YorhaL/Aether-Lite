<template>
  <TabCard
    :title="t('ui.modelList')"
    :action-label="t('guide.nav.concepts.linkModel')"
    :action-icon="Layers"
    :items="sorted"
    :loading="loading"
    :unit="t('ui.models')"
    :empty-icon="Box"
    :empty-text="t('ui.noModels')"
    :empty-hint="t('ui.addModelsFromTheModelCatalog')"
    @action="$emit('batchAssign')"
  >
    <template #default="{ items }">
      <table class="w-full text-sm table-fixed">
        <colgroup>
          <col class="w-[45%]">
          <col class="w-[30%]">
          <col class="w-[25%]">
        </colgroup>
        <tbody>
          <tr
            v-for="model in items"
            :key="model.id"
            class="border-b border-border/40 last:border-b-0 transition-colors hover:bg-muted/30"
          >
            <td class="align-top px-4 py-3">
              <div class="flex items-center gap-2.5">
                <div
                  class="w-2 h-2 rounded-full shrink-0"
                  :class="status(model).class"
                  :title="status(model).title"
                />
                <div class="text-left flex-1 min-w-0">
                  <span class="font-semibold text-sm">{{ model.global_model_display_name || model.provider_model_name }}</span>
                  <div class="text-xs text-muted-foreground mt-1 flex items-center gap-1">
                    <span class="font-mono truncate">{{ model.provider_model_name }}</span>
                    <button
                      class="p-0.5 hover:bg-muted rounded transition-colors shrink-0"
                      :title="t('ui.copyModelId')"
                      @click.stop="copyToClipboard(model.provider_model_name)"
                    >
                      <Copy class="w-3 h-3" />
                    </button>
                  </div>
                </div>
              </div>
            </td>
            <td class="align-top px-4 py-3 text-xs whitespace-nowrap">
              <div
                class="grid gap-1"
                style="grid-template-columns: auto 1fr;"
              >
                <template
                  v-for="row in priceRows(model)"
                  :key="row.label"
                >
                  <span class="text-muted-foreground text-right">{{ row.label }}</span>
                  <span class="font-mono font-semibold">{{ row.value }}</span>
                </template>
                <span
                  v-if="priceRows(model).length === 0"
                  class="text-muted-foreground"
                >—</span>
              </div>
            </td>
            <td class="align-top px-4 py-3">
              <div class="flex justify-end gap-1">
                <Button
                  variant="ghost"
                  size="icon"
                  class="h-8 w-8"
                  :title="t('ui.edit0518365')"
                  @click="$emit('editModel', model)"
                >
                  <Edit class="w-3.5 h-3.5" />
                </Button>
                <Button
                  variant="ghost"
                  size="icon"
                  class="h-8 w-8"
                  :disabled="togglingId === model.id"
                  :title="model.is_active ? t('ui.clickToDisable') : t('ui.clickToEnable')"
                  @click="toggleActive(model)"
                >
                  <Power class="w-3.5 h-3.5" />
                </Button>
              </div>
            </td>
          </tr>
        </tbody>
      </table>
    </template>
  </TabCard>
</template>

<script setup lang="ts">
import { computed, ref } from 'vue'
import { Box, Copy, Edit, Layers, Power } from 'lucide-vue-next'
import Button from '@/components/ui/button.vue'
import { useToast } from '@/composables/useToast'
import { useClipboard } from '@/composables/useClipboard'
import { useI18n } from '@/i18n'
import { parseApiError } from '@/utils/errorParser'
import type { Model, ProviderEndpoint, ProviderWithEndpointsSummary } from '@/api/endpoints'
import type { EndpointAPIKey } from '@/api/endpoints/keys'
import { updateModel } from '@/api/endpoints/models'
import TabCard from './TabCard.vue'

const props = defineProps<{
  provider: ProviderWithEndpointsSummary
  models?: Model[]
  endpoints?: ProviderEndpoint[]
  providerKeys?: EndpointAPIKey[]
  loading?: boolean
}>()

defineEmits<{ editModel: [model: Model]; batchAssign: []; refresh: [] }>()

const { t } = useI18n()
const { error: showError, success: showSuccess } = useToast()
const { copyToClipboard } = useClipboard()
const togglingId = ref<string | null>(null)

const displayName = (model: Model) => (model.global_model_display_name || model.provider_model_name || '').toLowerCase()
const sorted = computed(() => [...props.models ?? []].sort((a, b) => displayName(a).localeCompare(displayName(b))))

function formatPrice(price: number | null | undefined): string {
  if (price == null) return '-'
  if (price >= 0.01 || price === 0) return price.toFixed(2)
  return price < 0.0001 ? price.toExponential(2) : price.toFixed(4)
}

/** Label/value rows for the price column; only prices that are set are shown. */
function priceRows(model: Model) {
  const tier = (model.effective_tiered_pricing || model.tiered_pricing)?.tiers?.[0]
  const create = tier?.cache_creation_price_per_1m || 0
  const read = tier?.cache_read_price_per_1m || 0
  const create1h = tier?.cache_ttl_pricing?.find(item => item.ttl_minutes === 60)?.cache_creation_price_per_1m || 0
  const perRequest = model.effective_price_per_request ?? model.price_per_request
  const rows: Array<{ label: string; value: string }> = []
  if ((model.effective_input_price ?? 0) > 0 || (model.effective_output_price ?? 0) > 0) {
    rows.push({ label: t('ui.inOut'), value: `$${formatPrice(model.effective_input_price)}/$${formatPrice(model.effective_output_price)}` })
  }
  if (create > 0 || read > 0) {
    rows.push({ label: create1h > 0 ? t('ui.5MinuteCache') : t('ui.cache0df2353'), value: `$${formatPrice(create)}/$${formatPrice(read)}` })
  }
  if (create1h > 0) rows.push({ label: t('ui.1HourCacheWrited3ac130'), value: `$${formatPrice(create1h)}` })
  if (perRequest != null && perRequest > 0) rows.push({ label: t('ui.perRequest5b310fa'), value: `$${formatPrice(perRequest)}${t('ui.requestad9c0d7')}` })
  return rows
}

function status(model: Model) {
  if (!model.is_active) return { class: 'bg-gray-400 dark:bg-gray-600', title: t('ui.disable4e6fd0e') }
  return model.is_available
    ? { class: 'bg-green-500 dark:bg-green-400', title: t('ui.activeAndAvailable') }
    : { class: 'bg-red-500 dark:bg-red-400', title: t('ui.activeButUnavailable') }
}

async function toggleActive(model: Model) {
  if (togglingId.value) return
  togglingId.value = model.id
  try {
    const next = !model.is_active
    await updateModel(props.provider.id, model.id, { is_active: next })
    model.is_active = next
    showSuccess(next ? t('ui.modelEnabled') : t('ui.modelDisabledda3c032'))
  } catch (err: unknown) {
    showError(parseApiError(err, t('ui.operationFailed')), t('ui.error'))
  } finally {
    togglingId.value = null
  }
}
</script>
