<template>
  <div class="flex min-w-0 items-center gap-1">
    <div class="flex min-w-0 flex-1 flex-col gap-0.5">
      <span
        data-usage-provider="routing-group"
        class="truncate text-foreground"
        :title="groupLabel"
      >{{ groupLabel }}</span>
      <span
        data-usage-provider="provider-key"
        class="truncate text-muted-foreground"
        :title="providerKeyLabel"
      >{{ providerKeyLabel }}</span>
    </div>
    <component
      :is="marker.icon"
      v-for="marker in getAttemptMarkers(record)"
      :key="marker.key"
      :data-usage-attempt-marker="marker.key"
      class="w-3.5 h-3.5 flex-shrink-0"
      :class="marker.class"
      :title="marker.title"
      :aria-label="marker.ariaLabel"
    />
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import type { UsageRecord } from '../types'
import { getAttemptMarkers } from '../utils/usageRecordDisplay'

/** Routing group and provider Key, followed by failover / skipped-candidate / retry markers. */
const props = defineProps<{ record: UsageRecord }>()
const groupLabel = computed(() => props.record.routing_group_name?.trim() || props.record.routing_group_id?.trim() || '未记录分组')
const providerKeyLabel = computed(() => `${props.record.provider?.trim() || '-'} · ${props.record.provider_key_name?.trim() || '-'}`)
</script>
