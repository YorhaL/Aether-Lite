<template>
  <div class="space-y-4">
    <div class="flex items-center gap-2">
      <div class="flex-1 relative">
        <Search class="absolute left-2.5 top-1/2 -translate-y-1/2 w-4 h-4 text-muted-foreground" />
        <Input
          v-model="search"
          :placeholder="placeholder"
          class="pl-8 h-9"
        />
      </div>
      <slot name="badge" />
      <button
        v-if="upstream"
        type="button"
        class="p-2 hover:bg-muted rounded-md transition-colors shrink-0"
        :disabled="fetching"
        :title="upstreamIds.length ? t('ui.refreshUpstreamModels') : t('ui.fetchModelsFromProvider')"
        @click="fetchUpstream(true)"
      >
        <component
          :is="upstreamIds.length ? RefreshCw : fetching ? Loader2 : Zap"
          class="w-4 h-4"
          :class="{ 'animate-spin': fetching }"
        />
      </button>
      <slot name="actions" />
    </div>

    <div class="border rounded-lg overflow-hidden">
      <div
        class="overflow-y-auto"
        :class="listClass"
      >
        <div
          v-if="loading || fetching"
          class="flex items-center justify-center py-12"
        >
          <Loader2 class="w-6 h-6 animate-spin text-primary" />
        </div>
        <template v-else>
          <div
            v-if="canAddCustom"
            class="px-3 py-2 border-b bg-background sticky top-0 z-30"
          >
            <div
              class="flex items-center justify-between px-3 py-2 rounded-lg border border-dashed hover:border-primary hover:bg-primary/5 cursor-pointer transition-colors"
              @click="addCustom"
            >
              <div class="flex items-center gap-2">
                <Plus class="w-4 h-4 text-muted-foreground" />
                <span class="text-sm font-mono">{{ search }}</span>
              </div>
              <span class="text-xs text-muted-foreground">{{ customLabel }}</span>
            </div>
          </div>

          <div
            v-for="section in visibleSections"
            :key="section.key"
          >
            <div
              class="flex items-center justify-between px-3 py-2 bg-muted sticky top-0 transition-colors"
              :class="collapsible ? 'z-20 cursor-pointer hover:bg-muted/80' : 'z-10'"
              @click="collapsible && (collapsed = toggleIn(collapsed, section.key))"
            >
              <div class="flex items-center gap-2">
                <ChevronDown
                  v-if="collapsible"
                  class="w-4 h-4 transition-transform shrink-0"
                  :class="{ '-rotate-90': collapsed.includes(section.key) }"
                />
                <span class="text-xs font-medium">{{ section.title }}</span>
                <span class="text-xs text-muted-foreground">({{ section.count }})</span>
                <span
                  v-if="section.hint"
                  class="text-xs text-muted-foreground"
                >{{ section.hint }}</span>
              </div>
              <button
                v-if="section.toggleAll"
                type="button"
                class="text-xs text-primary hover:underline shrink-0"
                @click.stop="section.toggleAll()"
              >
                {{ section.allSelected ? t('ui.deselectAll') : t('ui.selectAll') }}
              </button>
            </div>
            <div
              v-show="!collapsed.includes(section.key)"
              class="space-y-1 p-2"
            >
              <div
                v-for="item in section.items"
                :key="item.id"
                class="flex items-center gap-2 px-2 py-1.5 rounded"
                :class="section.disabled ? 'opacity-80' : 'hover:bg-muted cursor-pointer'"
                :data-testid="itemTestIdPrefix && `${itemTestIdPrefix}${item.id}`"
                @click="!section.disabled && section.select(item.id)"
              >
                <div
                  class="w-4 h-4 border rounded flex items-center justify-center shrink-0"
                  :class="[item.selected && 'bg-primary border-primary', section.disabled && 'opacity-50']"
                >
                  <Check
                    v-if="item.selected"
                    class="w-3 h-3 text-primary-foreground"
                  />
                </div>
                <div
                  v-if="item.subtitle !== undefined"
                  class="flex-1 min-w-0"
                >
                  <p class="text-sm font-medium truncate">
                    {{ item.label }}
                  </p>
                  <p
                    v-if="item.subtitle"
                    class="text-xs text-muted-foreground truncate font-mono"
                  >
                    {{ item.subtitle }}
                  </p>
                </div>
                <span
                  v-else
                  class="text-sm font-mono truncate flex-1"
                >{{ item.label }}</span>
                <span
                  v-for="format in item.formats"
                  :key="format"
                  class="text-[10px] px-1.5 py-0.5 rounded bg-muted text-muted-foreground shrink-0"
                >{{ formatApiFormatShort(format) }}</span>
                <slot
                  name="item-extra"
                  :item="item"
                />
              </div>
            </div>
          </div>

          <div
            v-if="visibleSections.length === 0"
            class="flex flex-col items-center justify-center py-12 text-muted-foreground"
          >
            <component
              :is="emptyIcon"
              class="w-10 h-10 mb-2 opacity-30"
            />
            <p class="text-sm">
              {{ search ? t('ui.noMatchingResults') : emptyText }}
            </p>
            <p
              v-if="emptyHint"
              class="text-xs mt-1"
            >
              {{ emptyHint }}
            </p>
          </div>
        </template>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, watch, type Component } from 'vue'
import { Check, ChevronDown, Loader2, Plus, RefreshCw, Search, Zap } from 'lucide-vue-next'
import { Input } from '@/components/ui'
import { useI18n } from '@/i18n'
import { useToast } from '@/composables/useToast'
import { formatApiFormatShort, type UpstreamModel } from '@/api/endpoints/types'
import { fetchUpstreamModels } from '../composables/useUpstreamModelsCache'
import { matchesFirst, toggleAllIn, toggleIn, uniq } from '../utils/modelMappingScope'

export interface PickerItem { id: string; label: string; subtitle?: string; formats?: string[]; selected: boolean }
export interface PickerSection {
  key: string
  title: string
  count: number
  items: PickerItem[]
  select: (id: string) => void
  toggleAll?: () => void
  allSelected?: boolean
  disabled?: boolean
  hint?: string
}

/**
 * Searchable multi-select of model names. Given `upstream`, it also owns the upstream model list and
 * the custom names (`seed`, the selection and anything typed in) around the caller's own `sections`.
 */
const props = withDefaults(defineProps<{
  placeholder: string
  sections?: PickerSection[]
  emptyIcon: Component
  emptyText: string
  emptyHint?: string
  loading?: boolean
  collapsible?: boolean
  customLabel?: string
  upstream?: { providerId: string; apiKeyId?: string; auto: boolean; readonly?: boolean }
  seed?: string[]
  known?: string[]
  listClass?: string
  itemTestIdPrefix?: string
}>(), {
  sections: () => [], emptyHint: undefined, collapsible: true, customLabel: undefined, upstream: undefined,
  seed: () => [], known: () => [], listClass: 'max-h-96', itemTestIdPrefix: undefined,
})

const emit = defineEmits<{ refreshed: [] }>()

const selected = defineModel<string[]>('selected', { default: () => [] })
const search = defineModel<string>('search', { default: '' })
const collapsed = defineModel<string[]>('collapsed', { default: () => [] })
const { t } = useI18n()
const { error: showError, warning: showWarning } = useToast()

const fetching = ref(false)
const upstreamModels = ref<UpstreamModel[]>([])
const added = ref<string[]>([])

const upstreamIds = computed(() => [...new Set(upstreamModels.value.map(model => model.id))].sort())
const isKnown = (name: string) => upstreamIds.value.includes(name) || props.known.includes(name)
const customNames = computed(() => (props.upstream ? uniq([...props.seed, ...added.value, ...selected.value]).filter(name => !isKnown(name)) : []))
const canAddCustom = computed(() => {
  const name = search.value.trim()
  return !!props.customLabel && !!name && !selected.value.includes(name) && !customNames.value.includes(name) && !isKnown(name)
})

const visibleSections = computed(() => {
  const query = search.value.trim().toLowerCase()
  const select = (id: string) => { selected.value = toggleIn(selected.value, id) }
  const ids = upstreamIds.value.filter(id => id.toLowerCase().includes(query))
  const allSelected = ids.length > 0 && ids.every(id => selected.value.includes(id))
  const readonly = props.upstream?.readonly
  const sections: PickerSection[] = [
    {
      key: 'custom', title: t('ui.customModel'), count: customNames.value.length, select,
      items: matchesFirst(customNames.value, search.value).map(id => ({ id, label: id, selected: selected.value.includes(id) })),
    },
    ...props.sections,
    {
      key: 'upstream', title: t('ui.upstreamModels'), count: upstreamIds.value.length, select, allSelected,
      items: ids.map(id => ({ id, label: id, formats: upstreamModels.value.find(model => model.id === id)?.api_formats, selected: selected.value.includes(id) })),
      // Upstream models of an auto-fetch key sync automatically and are shown read-only.
      disabled: readonly,
      hint: readonly ? t('ui.automaticSync') : undefined,
      toggleAll: readonly ? undefined : () => { selected.value = toggleAllIn(selected.value, ids, allSelected) },
    },
  ]
  return sections.filter(section => section.items.length > 0)
})

function addCustom() {
  const name = search.value.trim()
  if (!name || selected.value.includes(name)) return
  selected.value = [...selected.value, name]
  added.value.push(name)
  search.value = ''
}

async function fetchUpstream(forceRefresh = false) {
  if (!props.upstream?.providerId) return
  fetching.value = true
  try {
    const result = await fetchUpstreamModels(props.upstream.providerId, props.upstream.apiKeyId, forceRefresh)
    if (result.models.length > 0) {
      upstreamModels.value = result.models
      if (forceRefresh) emit('refreshed')
    }
    if (result.warning) showWarning(result.warning, t('ui.failedToFetchSomeFormats'))
    if (result.error) showError(result.error, t('ui.failedToFetchUpstreamModels'))
  } finally {
    fetching.value = false
  }
}

// A new seed means the dialog (re)opened: start over and auto-fetch when asked to.
watch(() => props.seed, () => {
  added.value = []
  upstreamModels.value = []
  search.value = ''
  if (props.upstream?.auto) void fetchUpstream()
}, { immediate: true })
</script>
