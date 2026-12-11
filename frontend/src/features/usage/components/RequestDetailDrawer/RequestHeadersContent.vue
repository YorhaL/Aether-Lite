<template>
  <div v-if="viewMode === 'compare'">
    <div
      v-if="entries.length === 0"
      class="text-sm text-muted-foreground"
    >
      {{ emptyMessage ?? t('ui.noRequestHeaders1eaacce') }}
    </div>
    <Card
      v-else
      class="bg-muted/30 overflow-hidden"
    >
      <div class="flex border-b bg-muted/50">
        <div
          v-for="(side, sideIndex) in sides"
          :key="sideIndex"
          class="flex-1 px-3 py-2 text-xs text-muted-foreground flex items-center justify-between"
          :class="{ 'border-r': sideIndex === 0 }"
        >
          <span class="font-medium">{{ side.label }}</span>
          <span :class="side.countClass">{{ side.count }}</span>
        </div>
      </div>
      <div class="flex font-mono text-xs max-h-[500px]">
        <div
          v-for="(side, sideIndex) in sides"
          :key="sideIndex"
          ref="panels"
          class="w-1/2 min-w-0 overflow-x-auto overflow-y-auto"
          :class="{ 'border-r': sideIndex === 0 }"
          @scroll="syncScroll(sideIndex)"
        >
          <div
            v-for="entry in entries"
            :key="entry.key"
            class="flex items-start px-3 py-0.5"
            :class="CELL_STYLES[entry.status][sideIndex][0]"
          >
            <span :class="CELL_STYLES[entry.status][sideIndex][1]">
              {{ sideIndex === 0 && entry.status === 'added' ? t('ui.none')
                : `"${entry.key}": "${sideIndex === 1 && entry.status !== 'removed' ? entry.providerValue : entry.clientValue}"` }}
            </span>
          </div>
        </div>
      </div>
    </Card>
  </div>
  <JsonContent
    v-else
    :data="currentHeaderData"
    :expand-depth="currentExpandDepth"
    :is-dark="isDark"
    :empty-message="t('ui.noRequestHeaders1eaacce')"
  />
</template>

<script setup lang="ts">
import { computed, ref } from 'vue'
import Card from '@/components/ui/card.vue'
import { useI18n } from '@/i18n'
import JsonContent from './JsonContent.vue'
import type { RequestDetail } from '@/api/dashboard'

const props = defineProps<{
  detail: RequestDetail
  viewMode: 'compare' | 'formatted' | 'raw'
  currentHeaderData: Record<string, unknown> | null
  currentExpandDepth: number
  headerStats: { added: number; modified: number; removed: number; unchanged: number }
  isDark: boolean
  /** Header pair to diff; defaults to the request headers (client vs. provider). */
  clientHeaders?: Record<string, unknown> | null
  providerHeaders?: Record<string, unknown> | null
  clientLabel?: string
  providerLabel?: string
  emptyMessage?: string
  /** Accepted for the drawer's call sites; not needed for rendering. */
  dataSource?: 'client' | 'provider'
  hasProviderHeaders?: boolean
}>()

type Status = 'added' | 'removed' | 'modified' | 'unchanged'
const AMBER = ['bg-amber-500/10', 'text-amber-600 dark:text-amber-400']
const UNCHANGED = ['hover:bg-muted/50', 'text-muted-foreground']
/** [client column, provider column] → [row class, text class] */
const CELL_STYLES: Record<Status, string[][]> = {
  removed: [['bg-destructive/10', 'text-destructive'], ['bg-muted/30', 'text-muted-foreground/50 line-through']],
  modified: [AMBER, AMBER],
  added: [['bg-muted/30', 'text-muted-foreground/30 italic'], ['bg-green-500/10', 'text-green-600 dark:text-green-400']],
  unchanged: [UNCHANGED, UNCHANGED],
}

const { t } = useI18n()
const panels = ref<HTMLElement[]>([])
let syncing = false

const entries = computed(() => {
  const client = props.clientHeaders ?? props.detail.request_headers ?? {}
  const provider = props.providerHeaders ?? props.detail.provider_request_headers ?? {}
  const has = (headers: object, key: string) => Object.prototype.hasOwnProperty.call(headers, key)
  return [...new Set([...Object.keys(client), ...Object.keys(provider)])].sort().map(key => {
    const status: Status = !has(provider, key) ? 'removed' : !has(client, key) ? 'added'
      : client[key] === provider[key] ? 'unchanged' : 'modified'
    return { key, status, clientValue: client[key], providerValue: provider[key] }
  })
})

const sides = computed(() => [
  { label: props.clientLabel ?? t('ui.clientRequestHeaders'), count: `-${props.headerStats.removed + props.headerStats.modified}`, countClass: 'text-destructive' },
  { label: props.providerLabel ?? t('ui.providerRequestHeaders'), count: `+${props.headerStats.added + props.headerStats.modified}`, countClass: 'text-green-600 dark:text-green-400' },
])

function syncScroll(source: number) {
  if (syncing || panels.value.length < 2) return
  syncing = true
  panels.value[1 - source].scrollTop = panels.value[source].scrollTop
  requestAnimationFrame(() => { syncing = false })
}
</script>
