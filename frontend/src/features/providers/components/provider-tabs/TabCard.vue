<template>
  <Card class="overflow-hidden">
    <div class="p-4 border-b border-border/60 flex items-center justify-between gap-3">
      <h3 class="text-sm font-semibold">
        {{ title }}
      </h3>
      <Button
        variant="outline"
        size="sm"
        class="h-8 shrink-0"
        @click="$emit('action')"
      >
        <component
          :is="actionIcon"
          class="w-3.5 h-3.5 mr-1.5"
        /> {{ actionLabel }}
      </Button>
    </div>

    <div
      v-if="loading"
      class="flex items-center justify-center py-12"
    >
      <div class="animate-spin rounded-full h-8 w-8 border-b-2 border-primary" />
    </div>

    <div v-else-if="items.length > 0">
      <div ref="listRef">
        <slot :items="paginatedItems" />
      </div>
      <div
        v-if="shouldPaginate"
        class="px-4 py-2 border-t border-border/40 flex items-center justify-between text-xs text-muted-foreground"
      >
        <span>{{ t('ui.total76e547a') }} {{ items.length }} {{ unit }}</span>
        <div class="flex items-center gap-1.5">
          <Button
            v-for="step in [-1, 1]"
            :key="step"
            variant="ghost"
            size="sm"
            class="h-6 px-2 text-xs"
            :class="{ 'order-last': step > 0 }"
            :disabled="step < 0 ? currentPage <= 1 : currentPage >= totalPages"
            @click="currentPage += step"
          >
            {{ step < 0 ? '‹' : '›' }}
          </Button>
          <span class="tabular-nums">{{ currentPage }} / {{ totalPages }}</span>
        </div>
      </div>
    </div>

    <div
      v-else
      class="p-8 text-center text-muted-foreground"
    >
      <component
        :is="emptyIcon"
        class="w-12 h-12 mx-auto mb-3 opacity-50"
      />
      <p class="text-sm">
        {{ emptyText }}
      </p>
      <p class="text-xs mt-1">
        {{ emptyHint }}
      </p>
    </div>
  </Card>
</template>

<script setup lang="ts" generic="T">
import { ref, toRef, type Component } from 'vue'
import { Button, Card } from '@/components/ui'
import { useSmartPagination } from '@/composables/useSmartPagination'
import { useI18n } from '@/i18n'

/** Shared shell of the provider detail tabs: header action, loading, empty state and height-based paging. */
const props = defineProps<{
  title: string
  actionLabel: string
  actionIcon: Component
  items: T[]
  loading?: boolean
  unit: string
  emptyIcon: Component
  emptyText: string
  emptyHint: string
}>()

defineEmits<{ action: [] }>()

const { t } = useI18n()
const listRef = ref<HTMLElement | null>(null)
const { currentPage, totalPages, shouldPaginate, paginatedItems } = useSmartPagination(toRef(props, 'items'), listRef)
</script>
