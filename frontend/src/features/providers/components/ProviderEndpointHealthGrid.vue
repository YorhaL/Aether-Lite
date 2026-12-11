<template>
  <div
    v-if="endpoints && endpoints.length > 0"
    class="grid grid-cols-3"
    :class="compact ? 'gap-x-3 gap-y-2 max-w-[240px]' : 'gap-x-2 gap-y-1.5 max-w-[205px]'"
  >
    <div
      v-for="endpoint in sortEndpoints(endpoints)"
      :key="endpoint.api_format"
      class="flex flex-col"
      :class="compact ? 'gap-1.5' : 'gap-1'"
      :title="getEndpointTooltip(endpoint, locale)"
    >
      <div
        class="flex items-center justify-between text-[10px] leading-none"
        :class="compact ? '' : 'gap-1 whitespace-nowrap tabular-nums'"
      >
        <span class="font-medium text-muted-foreground/80">
          {{ formatApiFormatShort(endpoint.api_format) }}
        </span>
        <span class="font-medium text-muted-foreground/80">
          {{ getEndpointHealthLabel(endpoint) }}
        </span>
      </div>
      <div class="h-1.5 w-full bg-border dark:bg-border/80 rounded-full overflow-hidden">
        <div
          class="h-full rounded-full transition-all duration-300"
          :class="getEndpointDotColor(endpoint)"
          :style="{ width: getEndpointHealthBarWidth(endpoint) }"
        />
      </div>
    </div>
  </div>
  <span
    v-else-if="showEmpty"
    class="text-xs text-muted-foreground/50"
  >{{ t('ui.noEndpoints') }}</span>
</template>

<script setup lang="ts">
import { type EndpointHealthDetail, formatApiFormatShort } from '@/api/endpoints'
import {
  getEndpointDotColor,
  getEndpointHealthBarWidth,
  getEndpointHealthLabel,
  getEndpointTooltip,
  sortEndpoints,
} from '@/features/providers/composables/useEndpointStatus'
import { useI18n } from '@/i18n'

withDefaults(defineProps<{
  endpoints?: EndpointHealthDetail[] | null
  compact?: boolean
  showEmpty?: boolean
}>(), {
  endpoints: () => [],
  compact: false,
  showEmpty: false,
})

const { t, locale } = useI18n()
</script>
