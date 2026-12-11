<template>
  <div class="flex items-center gap-2">
    <div class="flex-1 relative">
      <Search class="absolute left-2.5 top-1/2 -translate-y-1/2 w-4 h-4 text-muted-foreground" />
      <Input
        :model-value="searchQuery"
        :placeholder="placeholder"
        class="pl-8 h-9"
        @update:model-value="$emit('update:searchQuery', String($event ?? ''))"
      />
    </div>
    <slot name="badge" />
    <template v-if="showUpstreamFetch">
      <button
        v-if="upstreamLoaded"
        type="button"
        class="p-2 hover:bg-muted rounded-md transition-colors shrink-0"
        :disabled="fetching"
        :title="t('ui.refreshUpstreamModels')"
        @click="$emit('fetchUpstream')"
      >
        <RefreshCw
          class="w-4 h-4"
          :class="{ 'animate-spin': fetching }"
        />
      </button>
      <button
        v-else-if="!fetching"
        type="button"
        class="p-2 hover:bg-muted rounded-md transition-colors shrink-0"
        :title="t('ui.fetchModelsFromProvider')"
        @click="$emit('fetchUpstream')"
      >
        <Zap class="w-4 h-4" />
      </button>
      <Loader2
        v-else
        class="w-4 h-4 animate-spin text-muted-foreground shrink-0"
      />
    </template>
    <slot name="actions" />
  </div>
</template>

<script setup lang="ts">
import { Loader2, RefreshCw, Search, Zap } from 'lucide-vue-next'
import { Input } from '@/components/ui'
import { useI18n } from '@/i18n'

withDefaults(defineProps<{
  searchQuery: string
  placeholder: string
  showUpstreamFetch?: boolean
  upstreamLoaded?: boolean
  fetching?: boolean
}>(), {
  showUpstreamFetch: false,
  upstreamLoaded: false,
  fetching: false,
})

defineEmits<{
  'update:searchQuery': [value: string]
  'fetchUpstream': []
}>()

const { t } = useI18n()
</script>
