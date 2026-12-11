<template>
  <span class="tabular-nums">{{ displayText }}</span>
</template>

<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue'
import { parseUsageTimestampMs } from '../utils/recordSync'

const props = defineProps<{
  createdAt?: string | null
  responseTimeUpdatedAt?: string | null
  status?: string | null
  responseTimeMs?: number | null
}>()

// Usage timestamps have second precision while durations have millisecond precision.
const TIMESTAMP_PRECISION_MS = 1000

const now = ref(Date.now())
const isActive = computed(() => props.status === 'pending' || props.status === 'streaming')
let rafId: number | null = null

function tick() {
  now.value = Date.now()
  rafId = requestAnimationFrame(tick)
}

function stop() {
  if (rafId != null) cancelAnimationFrame(rafId)
  rafId = null
}

watch(isActive, (active) => {
  stop()
  if (active) tick()
}, { immediate: true })
onUnmounted(stop)

const seconds = (ms: number | null) => (ms == null ? '-' : `${(ms / 1000).toFixed(2)}s`)

const displayText = computed(() => {
  const responseMs = typeof props.responseTimeMs === 'number' && Number.isFinite(props.responseTimeMs) && props.responseTimeMs >= 0
    ? props.responseTimeMs
    : null
  if (!isActive.value) return seconds(responseMs)

  const createdAt = parseUsageTimestampMs(props.createdAt)
  const createdElapsed = createdAt == null ? null : Math.max(0, now.value - createdAt)
  const updatedAt = parseUsageTimestampMs(props.responseTimeUpdatedAt)
  if (responseMs == null || updatedAt == null) return seconds(createdElapsed)

  // A difference within timestamp truncation keeps the created-at clock so the first-byte
  // snapshot cannot pause it; a larger one is a real calibration (e.g. audit row created early).
  const responseElapsed = responseMs + Math.max(0, now.value - updatedAt)
  return seconds(createdElapsed != null && Math.abs(responseElapsed - createdElapsed) <= TIMESTAMP_PRECISION_MS
    ? createdElapsed
    : responseElapsed)
})
</script>
