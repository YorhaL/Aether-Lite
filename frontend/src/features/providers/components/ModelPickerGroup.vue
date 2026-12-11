<template>
  <div>
    <div
      class="flex items-center justify-between px-3 py-2 bg-muted sticky top-0 transition-colors"
      :class="[collapsible ? 'z-20 cursor-pointer hover:bg-muted/80' : 'z-10']"
      @click="collapsible && $emit('toggleCollapse')"
    >
      <div class="flex items-center gap-2">
        <ChevronDown
          v-if="collapsible"
          class="w-4 h-4 transition-transform shrink-0"
          :class="collapsed ? '-rotate-90' : ''"
        />
        <span class="text-xs font-medium">{{ title }}</span>
        <span class="text-xs text-muted-foreground">({{ count }})</span>
        <slot name="header-extra" />
      </div>
      <button
        v-if="showSelectAll"
        type="button"
        class="text-xs text-primary hover:underline shrink-0"
        @click.stop="$emit('toggleAll')"
      >
        {{ allSelected ? t('ui.deselectAll') : t('ui.selectAll') }}
      </button>
    </div>
    <div
      v-show="!collapsed"
      class="space-y-1 p-2"
    >
      <div
        v-for="item in items"
        :key="item.id"
        class="flex items-center gap-2 px-2 py-1.5 rounded"
        :class="disabled ? 'opacity-80' : 'hover:bg-muted cursor-pointer'"
        :data-testid="itemTestIdPrefix ? `${itemTestIdPrefix}${item.id}` : undefined"
        @click="!disabled && $emit('selectItem', item)"
      >
        <div
          class="w-4 h-4 border rounded flex items-center justify-center shrink-0"
          :class="[
            item.selected ? 'bg-primary border-primary' : '',
            disabled ? 'opacity-50' : '',
          ]"
        >
          <Check
            v-if="item.selected"
            class="w-3 h-3 text-primary-foreground"
          />
        </div>
        <slot
          name="item"
          :item="item"
        >
          <span class="text-sm font-mono truncate flex-1">{{ item.label }}</span>
        </slot>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { Check, ChevronDown } from 'lucide-vue-next'
import { useI18n } from '@/i18n'

export interface ModelPickerGroupItem {
  id: string
  label: string
  subtitle?: string
  selected: boolean
  formats?: string[]
}

withDefaults(defineProps<{
  title: string
  count: number
  items: ModelPickerGroupItem[]
  collapsible?: boolean
  collapsed?: boolean
  showSelectAll?: boolean
  allSelected?: boolean
  disabled?: boolean
  itemTestIdPrefix?: string
}>(), {
  collapsible: true,
  collapsed: false,
  showSelectAll: false,
  allSelected: false,
  disabled: false,
  itemTestIdPrefix: undefined,
})

defineEmits<{
  toggleCollapse: []
  toggleAll: []
  selectItem: [item: ModelPickerGroupItem]
}>()

const { t } = useI18n()
</script>
