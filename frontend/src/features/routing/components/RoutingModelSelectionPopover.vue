<template>
  <Popover v-model:open="open">
    <PopoverTrigger as-child>
      <Button
        type="button"
        variant="ghost"
        size="icon"
        class="h-7 w-7 shrink-0 text-muted-foreground"
        :disabled="disabled"
        :aria-label="t('ui.editModel')"
        :title="t('ui.editModel')"
      >
        <Pencil class="h-3.5 w-3.5" />
      </Button>
    </PopoverTrigger>
    <PopoverContent
      align="end"
      :side-offset="6"
      :collision-padding="12"
      class="w-[min(22rem,calc(100vw-1.5rem))] overflow-hidden p-0"
      :aria-label="t('ui.editApplicableModels')"
      @open-auto-focus.prevent="searchInput?.inputRef?.focus({ preventScroll: true })"
    >
      <div class="flex items-center justify-between gap-2 px-3 pt-2 text-xs font-medium">
        <span>{{ t('ui.applicableModels') }}</span>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          class="h-7 w-7 text-muted-foreground"
          :aria-label="t('ui.closeModelSelection')"
          @click="open = false"
        >
          <X class="h-3.5 w-3.5" />
        </Button>
      </div>
      <div
        class="min-w-0 space-y-1"
        role="group"
        :aria-label="t('ui.selectApplicableModels')"
      >
        <div
          class="flex min-w-0 flex-col"
          role="region"
          :aria-label="t('ui.globalModelSelectionList')"
          @keydown.esc.stop.prevent="open = false"
        >
          <div class="relative shrink-0 px-2 py-1.5">
            <Search class="pointer-events-none absolute left-5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-muted-foreground" />
            <Input
              ref="searchInput"
              v-model="search"
              size="sm"
              class="h-8 rounded-md border-border/60 bg-background pl-9 pr-3 text-sm"
              :placeholder="t('ui.searchModelNames5e72d9a')"
              :aria-label="t('ui.searchGlobalModels')"
              :disabled="disabled"
            />
          </div>
          <p
            v-if="loading"
            class="p-6 text-center text-xs text-muted-foreground"
          >
            {{ t('ui.loadingGlobalModels') }}
          </p>
          <div
            v-else-if="error"
            role="alert"
            class="flex items-center justify-between gap-3 p-4 text-xs text-destructive"
          >
            <span class="min-w-0 break-words">{{ error }}</span>
            <Button
              type="button"
              variant="outline"
              size="sm"
              class="shrink-0"
              :disabled="disabled"
              @click="emit('reload')"
            >
              {{ t('common.retry') }}
            </Button>
          </div>
          <template v-else>
            <div class="flex min-h-8 shrink-0 items-center justify-between gap-2 px-3 py-1 text-xs text-muted-foreground">
              <span>{{ t('ui.specifyGlobalModels') }}</span>
              <Button
                v-if="selectable.length"
                type="button"
                variant="ghost"
                size="sm"
                class="h-6 px-1.5 text-xs font-normal"
                :disabled="disabled"
                :aria-label="search.trim() ? t('ui.selectAllSearchResults') : t('ui.selectCurrentList')"
                :aria-pressed="allSelected"
                @click="toggle(selectable.map(model => model.name), !allSelected)"
              >
                {{ allSelected ? t('ui.clearCurrentSelection') : search.trim() ? t('ui.selectAllResults') : t('ui.selectAllDisplayed') }}
              </Button>
            </div>
            <div class="grid max-h-48 min-h-0 grid-cols-1 gap-1 overflow-y-auto overscroll-contain px-2 py-1">
              <label
                v-for="model in rows"
                :key="model.name"
                class="flex min-w-0 items-center gap-3 rounded-md px-2 py-1.5 text-sm"
                :class="[
                  model.owner ? 'cursor-not-allowed opacity-50' : 'cursor-pointer hover:bg-muted/50',
                  modelValue.includes(model.name) ? 'bg-accent/60' : '',
                ]"
              >
                <Checkbox
                  :checked="modelValue.includes(model.name)"
                  :disabled="disabled || Boolean(model.owner)"
                  :aria-label="t('models.management.selectModel', { name: model.name })"
                  @update:checked="selected => toggle([model.name], selected)"
                />
                <span class="min-w-0 flex-1">
                  <span
                    class="block truncate"
                    :title="model.displayName"
                  >{{ model.displayName }}</span>
                  <span
                    v-if="model.displayName !== model.name"
                    class="block truncate text-xs text-muted-foreground"
                    :title="model.name"
                  >{{ model.name }}</span>
                  <span
                    v-if="model.owner"
                    class="block text-xs text-muted-foreground"
                  > {{ t('ui.alreadyConfigured') }} {{ model.owner }}</span>
                </span>
              </label>
              <p
                v-if="rows.length === 0"
                class="col-span-full px-3 py-6 text-center text-xs text-muted-foreground"
              >
                {{ search.trim() ? t('ui.noMatchingGlobalModels') : t('ui.noModelsAvailableToSelect') }}
              </p>
            </div>
          </template>
        </div>
      </div>
      <div class="flex justify-end border-t border-border/50 px-2 py-1.5">
        <Button
          type="button"
          variant="ghost"
          size="sm"
          class="h-7 px-2 text-xs"
          :aria-label="t('ui.finishSelection')"
          @click="open = false"
        >
          {{ t('ui.completed') }}
        </Button>
      </div>
    </PopoverContent>
  </Popover>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Pencil, Search, X } from 'lucide-vue-next'
import { Button, Checkbox, Input, Popover, PopoverContent, PopoverTrigger } from '@/components/ui'
import type { GlobalModelResponse } from '@/api/global-models'
import { useI18n } from '@/i18n'

const props = defineProps<{
  modelValue: string[]
  models: GlobalModelResponse[]
  /** Model name -> 1-based index of the configuration that already owns it. */
  assignedModels: Record<string, number>
  loading?: boolean
  error?: string | null
  disabled?: boolean
  open: boolean
}>()

const emit = defineEmits<{
  'update:modelValue': [models: string[]]
  reload: []
  'update:open': [open: boolean]
}>()

const { t } = useI18n()
const open = computed({ get: () => props.open, set: value => emit('update:open', value) })
const searchInput = ref<InstanceType<typeof Input> | null>(null)
const search = ref('')

const rows = computed(() => {
  const models = new Map(props.models.map(model => [model.name, model.display_name || model.name]))
  for (const name of props.modelValue) if (!models.has(name)) models.set(name, name)
  const query = search.value.trim().toLowerCase()
  return [...models].map(([name, displayName]) => ({ name, displayName, owner: props.assignedModels[name] }))
    .filter(model => query ? `${model.name}\n${model.displayName}`.toLowerCase().includes(query) : !model.owner)
})
const selectable = computed(() => rows.value.filter(model => !model.owner))
const allSelected = computed(() => selectable.value.length > 0 && selectable.value.every(model => props.modelValue.includes(model.name)))

watch(open, value => { if (!value) search.value = '' })
watch(() => props.disabled, disabled => { if (disabled) open.value = false })

function toggle(names: string[], selected: boolean): void {
  if (props.disabled) return
  const changed = new Set(names.filter(name => !props.assignedModels[name]))
  emit('update:modelValue', selected ? [...new Set([...props.modelValue, ...changed])] : props.modelValue.filter(name => !changed.has(name)))
}
</script>
