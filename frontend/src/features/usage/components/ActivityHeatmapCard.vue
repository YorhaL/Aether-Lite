<template>
  <Card class="p-4 overflow-hidden">
    <div class="flex items-center justify-between mb-3">
      <p class="text-sm font-semibold">
        {{ title }}
      </p>
      <div
        v-if="hasData"
        class="flex items-center gap-1 text-[11px] text-muted-foreground flex-shrink-0"
      >
        <span class="flex-shrink-0">{{ t('heatmap.less') }}</span>
        <div
          v-for="level in [0.08, 0.25, 0.45, 0.65, 0.85]"
          :key="level"
          class="w-3 h-3 rounded-[3px] flex-shrink-0"
          :style="{ backgroundColor: `rgba(var(--color-primary-rgb), ${level})` }"
        />
        <span class="flex-shrink-0">{{ t('heatmap.more') }}</span>
      </div>
    </div>
    <ActivityHeatmap
      v-if="!isLoading && !hasError && hasData && data"
      :data="data"
      :show-header="false"
    />
    <div
      v-else
      class="h-full min-h-[160px] flex items-center justify-center text-sm"
      :class="hasError && !isLoading ? 'text-destructive' : 'text-muted-foreground'"
    >
      <template v-if="isLoading">
        <Loader2 class="h-5 w-5 animate-spin mr-2" /> {{ t('common.loading') }}
      </template>
      <template v-else-if="hasError">
        <AlertCircle class="h-4 w-4 mr-1.5" /> {{ t('ui.failedToLoad') }}
      </template>
      <template v-else>
        {{ t('heatmap.empty') }}
      </template>
    </div>
  </Card>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { Loader2, AlertCircle } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import { Card } from '@/components/ui'
import ActivityHeatmap from '@/components/stats/ActivityHeatmap.vue'
import type { ActivityHeatmap as ActivityHeatmapData } from '@/types/activity'

const props = defineProps<{
  data: ActivityHeatmapData | null
  title: string
  isLoading?: boolean
  hasError?: boolean
}>()

const { t } = useI18n()

const hasData = computed(() => !!props.data?.days?.length)
</script>
