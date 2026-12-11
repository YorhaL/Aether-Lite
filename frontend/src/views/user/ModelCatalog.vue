<template>
  <div class="space-y-6 pb-8">
    <ResponsiveTableLayout
      :title="t('ui.availableModels')"
      :loading="loading"
      :empty="filteredModels.length === 0"
      breakpoint="xl"
      desktop-class="overflow-x-auto"
      mobile-class="divide-y divide-border/40"
    >
      <template #actions>
        <div class="relative">
          <Search class="absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-muted-foreground" />
          <Input
            id="model-search"
            v-model="searchQuery"
            type="text"
            :placeholder="t('ui.searchModels')"
            class="w-32 sm:w-44 pl-8 pr-3 h-8 text-sm bg-background/50 border-border/60 focus:border-primary/40 transition-colors"
          />
        </div>
        <RefreshButton
          :loading="loading"
          @click="loadModels"
        />
      </template>

      <template #empty>
        <div class="text-center py-12 text-muted-foreground">
          {{ t('ui.noMatchingModelsFound') }}
        </div>
      </template>

      <template #desktop>
        <Table class="table-fixed w-full">
          <TableHeader>
            <TableRow class="border-b border-border/60 hover:bg-transparent">
              <TableHead class="w-[140px] h-12 font-semibold">
                {{ t('ui.modelName') }}
              </TableHead>
              <TableHead class="w-[140px] h-12 font-semibold text-center">
                {{ t('ui.priceM') }}
              </TableHead>
              <TableHead class="w-[80px] h-12 font-semibold text-center">
                {{ t('ui.callCount') }}
              </TableHead>
              <TableHead class="w-[70px] h-12 font-semibold text-center">
                {{ t('ui.status6320b4a') }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="model in paginatedModels"
              :key="model.id"
              class="border-b border-border/40 hover:bg-muted/30 transition-colors cursor-pointer"
              @mousedown="handleMouseDown"
              @click="openModelDetail(model, $event)"
            >
              <TableCell class="py-4">
                <div>
                  <div class="flex items-center gap-2">
                    <span class="font-medium hover:text-primary transition-colors">{{ model.display_name || model.name }}</span>
                    <Badge
                      v-for="capability in getModelCapabilityLabels(model)"
                      :key="capability"
                      variant="secondary"
                      class="text-[10px] px-1.5 py-0"
                    >
                      {{ capability }}
                    </Badge>
                  </div>
                  <div class="text-xs text-muted-foreground flex items-center gap-1 mt-0.5">
                    <span>{{ model.name }}</span>
                    <button
                      class="p-0.5 rounded hover:bg-muted transition-colors"
                      :title="t('ui.copyModelId')"
                      @click.stop="copyToClipboard(model.name)"
                    >
                      <Copy class="w-3 h-3" />
                    </button>
                  </div>
                </div>
              </TableCell>
              <TableCell class="py-4 text-center">
                <ModelPriceSummary
                  :tiered-pricing="model.default_tiered_pricing"
                  :price-per-request="model.default_price_per_request"
                />
              </TableCell>
              <TableCell class="py-4 text-center">
                <span class="text-sm font-mono">{{ formatUsageCount(model.usage_count || 0) }}</span>
              </TableCell>
              <TableCell class="py-4 text-center">
                <Badge :variant="model.is_active ? 'success' : 'secondary'">
                  {{ model.is_active ? t('ui.available4d99c97') : t('ui.disable4e6fd0e') }}
                </Badge>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </template>

      <template #mobile>
        <div
          v-for="model in paginatedModels"
          :key="model.id"
          class="p-4 space-y-3 hover:bg-muted/30 cursor-pointer transition-colors"
          @click="selectedModel = model; drawerOpen = true"
        >
          <div class="flex items-start justify-between gap-3">
            <div class="flex-1 min-w-0">
              <span class="font-medium truncate block">{{ model.display_name || model.name }}</span>
              <div class="flex flex-wrap gap-1 mt-1">
                <Badge
                  v-for="capability in getModelCapabilityLabels(model)"
                  :key="capability"
                  variant="secondary"
                  class="text-[10px] px-1.5 py-0"
                >
                  {{ capability }}
                </Badge>
              </div>
              <div class="text-xs text-muted-foreground flex items-center gap-1 mt-0.5">
                <span class="truncate">{{ model.name }}</span>
                <button
                  class="p-0.5 rounded hover:bg-muted transition-colors shrink-0"
                  @click.stop="copyToClipboard(model.name)"
                >
                  <Copy class="w-3 h-3" />
                </button>
              </div>
            </div>
            <Badge :variant="model.is_active ? 'success' : 'secondary'">
              {{ model.is_active ? t('ui.available4d99c97') : t('ui.disable4e6fd0e') }}
            </Badge>
          </div>

          <div class="flex items-center gap-3 text-xs text-muted-foreground">
            <ModelPriceSummary
              compact
              compact-labeled
              :tiered-pricing="model.default_tiered_pricing"
            />
            <span class="font-mono">{{ formatUsageCount(model.usage_count || 0) }} {{ t('ui.times') }}</span>
          </div>
        </div>
      </template>

      <template #pagination>
        <Pagination
          v-if="!loading && filteredModels.length > 0"
          :current="currentPage"
          :total="filteredModels.length"
          :page-size="pageSize"
          cache-key="model-catalog-page-size"
          @update:current="currentPage = $event"
          @update:page-size="pageSize = $event"
        />
      </template>
    </ResponsiveTableLayout>

    <UserModelDetailDrawer
      v-model:open="drawerOpen"
      :model="selectedModel"
    />
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted, watch } from 'vue'
import { Search, Copy } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import { useToast } from '@/composables/useToast'
import { useClipboard } from '@/composables/useClipboard'
import { useClientPagination } from '@/composables/useClientPagination'
import { useRowClick } from '@/composables/useRowClick'
import {
  Table,
  TableHeader,
  TableBody,
  TableRow,
  TableHead,
  TableCell,
  Badge,
  Input,
  Pagination,
  RefreshButton,
} from '@/components/ui'
import ResponsiveTableLayout from '@/components/common/ResponsiveTableLayout.vue'
import UserModelDetailDrawer from '@/features/models/components/UserModelDetailDrawer.vue'
import ModelPriceSummary from '@/features/models/components/ModelPriceSummary.vue'
import { getModelCapabilityLabels } from '@/features/models/utils/model-catalog-helpers'
import type { PublicGlobalModel } from '@/api/public-models'
import { meApi } from '@/api/me'
import { formatUsageCount } from '@/utils/format'
import { log } from '@/utils/logger'
import { parseApiError } from '@/utils/errorParser'

const { t } = useI18n()
const { error: showError } = useToast()
const { copyToClipboard } = useClipboard()
const { handleMouseDown, shouldTriggerRowClick } = useRowClick()

const loading = ref(false)
const searchQuery = ref('')
const models = ref<PublicGlobalModel[]>([])
const drawerOpen = ref(false)
const selectedModel = ref<PublicGlobalModel | null>(null)

function openModelDetail(model: PublicGlobalModel, event: MouseEvent) {
  if (!shouldTriggerRowClick(event)) return
  selectedModel.value = model
  drawerOpen.value = true
}

const filteredModels = computed(() => {
  const keywords = searchQuery.value.toLowerCase().split(/\s+/).filter(Boolean)
  if (keywords.length === 0) return models.value
  return models.value.filter((m) => {
    const searchable = `${m.name} ${m.display_name || ''}`.toLowerCase()
    return keywords.every(keyword => searchable.includes(keyword))
  })
})

const { currentPage, pageSize, pageItems: paginatedModels, resetPage } = useClientPagination(filteredModels)
watch(searchQuery, resetPage)

async function loadModels() {
  loading.value = true
  try {
    const response = await meApi.getAvailableModels({ limit: 1000 })
    models.value = (response.models || []) as PublicGlobalModel[]
  } catch (err: unknown) {
    log.error('加载模型失败:', err)
    showError(parseApiError(err, ''), t('ui.failedToLoadModels'))
  } finally {
    loading.value = false
  }
}

onMounted(loadModels)
</script>
