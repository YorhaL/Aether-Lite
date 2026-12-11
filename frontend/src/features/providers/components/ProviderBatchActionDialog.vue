<template>
  <Dialog
    :model-value="modelValue"
    :title="t('ui.providerBulkActions')"
    :description="t('providers.migration.batchUpdateTheGlobalStatusd11f2c')"
    :icon="Users"
    size="2xl"
    persistent
    @update:model-value="open => (open || !executing) && emit('update:modelValue', open)"
  >
    <div class="space-y-3.5">
      <div>
        <div class="grid grid-cols-3 gap-1.5 rounded-xl border bg-muted/30 p-1.5">
          <button
            v-for="option in actionOptions"
            :key="option.value"
            type="button"
            class="group flex items-center justify-center gap-2 rounded-lg px-3 py-2 text-sm font-medium transition-all disabled:opacity-60"
            :class="action === option.value ? option.accent : 'text-muted-foreground hover:bg-background/60 hover:text-foreground'"
            :disabled="executing"
            @click="action = option.value"
          >
            <component
              :is="option.icon"
              class="h-4 w-4 shrink-0"
            />
            <span>{{ option.label }}</span>
          </button>
        </div>
        <p
          class="mt-2 flex items-center gap-1.5 px-1 text-xs leading-relaxed"
          :class="destructive ? 'text-destructive' : 'text-muted-foreground'"
        >
          <AlertTriangle
            v-if="destructive"
            class="h-3.5 w-3.5 shrink-0"
          />
          <span>{{ current.hint }}</span>
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <div class="relative min-w-0 flex-1">
          <Search class="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-muted-foreground" />
          <Input
            v-model="searchText"
            class="h-9 w-full pl-9"
            :placeholder="t('ui.searchProviderNameTypeNotes')"
            :disabled="executing"
          />
        </div>
        <label class="flex h-9 cursor-pointer items-center gap-2 rounded-md border bg-background px-3 text-xs text-muted-foreground transition-colors hover:bg-muted/40">
          <Checkbox v-bind="selectAll" />
          <span>{{ t('ui.selectAll') }}{{ searchText.trim() ? t('ui.filteredResults') : t('ui.thisPage') }}</span>
        </label>
        <Button
          variant="ghost"
          size="sm"
          class="h-9 px-3 text-xs"
          :disabled="selected.size === 0 || executing"
          @click="selected = new Set()"
        >
          {{ t('ui.clearSelection') }}
        </Button>
      </div>

      <div class="flex min-w-0 flex-col overflow-hidden rounded-lg border">
        <div class="grid grid-cols-[1.75rem_minmax(0,1fr)_8.5rem] items-center gap-2 border-b bg-muted/30 px-3 py-2 text-[11px] font-medium text-muted-foreground">
          <Checkbox v-bind="selectAll" />
          <span>{{ t('nav.providers') }}</span>
          <span class="text-right">{{ t('ui.resourcesActiveTotal') }}</span>
        </div>
        <div class="max-h-[min(52vh,440px)] overflow-y-auto">
          <div
            v-if="filteredProviders.length === 0"
            class="flex flex-col items-center justify-center gap-1.5 py-14 text-center"
          >
            <Search class="h-6 w-6 text-muted-foreground/50" />
            <span class="text-sm text-muted-foreground">{{ t('ui.noMatchingProviders0a5b7ee') }}</span>
          </div>
          <label
            v-for="provider in filteredProviders"
            :key="provider.id"
            class="grid cursor-pointer grid-cols-[1.75rem_minmax(0,1fr)_8.5rem] items-center gap-2 border-b px-3 py-2.5 transition-colors last:border-b-0"
            :class="!selected.has(provider.id) ? 'hover:bg-muted/40' : destructive ? 'bg-destructive/5 hover:bg-destructive/10' : 'bg-primary/5 hover:bg-primary/10'"
          >
            <Checkbox
              :checked="selected.has(provider.id)"
              :disabled="executing"
              @update:checked="(checked: boolean) => setSelected([provider.id], checked)"
            />
            <div class="min-w-0">
              <div class="flex items-center gap-1.5">
                <span class="truncate text-sm font-medium">{{ provider.name }}</span>
                <Badge
                  :variant="provider.is_active ? 'success' : 'secondary'"
                  class="shrink-0 text-[10px]"
                >
                  {{ provider.is_active ? t('ui.activee85e590') : t('ui.disable4e6fd0e') }}
                </Badge>
              </div>
              <div
                v-if="provider.description"
                class="mt-0.5 truncate text-[11px] text-muted-foreground"
              >
                {{ provider.description }}
              </div>
            </div>
            <div class="flex flex-col items-end gap-0.5 text-[11px] leading-tight text-muted-foreground">
              <span
                v-for="count in [
                  [t('ui.endpoint52fff16'), provider.active_endpoints, provider.total_endpoints],
                  [t('ui.account'), provider.active_keys, provider.total_keys],
                  [t('ui.model'), provider.active_models, provider.total_models],
                ]"
                :key="count[0]"
              ><span class="text-muted-foreground/70">{{ count[0] }}</span> <span class="font-medium tabular-nums text-foreground/80">{{ count[1] }}/{{ count[2] }}</span></span>
            </div>
          </label>
        </div>
      </div>

      <div
        v-if="executing"
        class="space-y-1.5 rounded-lg border bg-muted/15 px-3 py-2.5"
      >
        <div class="flex items-center justify-between text-xs">
          <span class="truncate text-foreground">{{ progress.label }}</span>
          <span class="shrink-0 font-medium tabular-nums text-muted-foreground">{{ progress.done }} / {{ progress.total }}</span>
        </div>
        <div class="h-1.5 overflow-hidden rounded-full bg-muted">
          <div
            class="h-full rounded-full transition-all duration-150"
            :class="destructive ? 'bg-destructive' : 'bg-primary'"
            :style="{ width: `${progress.total ? Math.round((progress.done / progress.total) * 100) : 0}%` }"
          />
        </div>
      </div>
      <div
        v-else-if="resultMessage"
        class="rounded-lg border bg-background px-3 py-2.5 text-xs text-muted-foreground"
      >
        {{ resultMessage }}
      </div>
    </div>

    <template #footer>
      <div class="flex w-full flex-wrap items-center justify-between gap-3">
        <div class="flex items-center gap-2 text-xs text-muted-foreground">
          <span
            v-for="stat in footerStats"
            :key="stat.label"
            :class="stat.class"
          >{{ stat.label }} <span class="tabular-nums">{{ stat.value }}</span></span>
        </div>
        <div class="flex items-center gap-2">
          <Button
            variant="outline"
            :disabled="executing"
            @click="emit('update:modelValue', false)"
          >
            {{ t('ui.close') }}
          </Button>
          <Button
            :variant="destructive ? 'destructive' : 'default'"
            :disabled="selected.size === 0 || executing"
            @click="confirmAndExecute"
          >
            {{ executing ? t('ui.runningfeed25e')
              : selected.size ? t('providers.migration.items41e151', { value: current.label, value_2: String(selected.size) })
                : t('providers.migration.execute2e1e8c', { value: current.label }) }}
          </Button>
        </div>
      </div>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { AlertTriangle, Power, PowerOff, Search, Trash2, Users } from 'lucide-vue-next'
import { Badge, Button, Checkbox, Dialog, Input } from '@/components/ui'
import { deleteProvider, updateProvider, type ProviderWithEndpointsSummary } from '@/api/endpoints'
import { waitForProviderDelete } from '../utils/providerDelete'
import { useConfirm } from '@/composables/useConfirm'
import { useToast } from '@/composables/useToast'
import { useI18n } from '@/i18n'
import { log } from '@/utils/logger'

type BatchAction = 'enable' | 'disable' | 'delete'

const props = defineProps<{ modelValue: boolean; providers: ProviderWithEndpointsSummary[] }>()
const emit = defineEmits<{ 'update:modelValue': [value: boolean]; changed: [] }>()

const { t } = useI18n()
const { confirm } = useConfirm()
const { success, warning } = useToast()

const actionOptions = computed(() => [
  { value: 'enable' as const, label: t('ui.enablef4f0ead'), hint: t('providers.migration.enableSelectedProvidersGloballyEach9d0f23'), icon: Power, accent: 'bg-background text-emerald-600 shadow-sm ring-1 ring-emerald-500/25 dark:text-emerald-400' },
  { value: 'disable' as const, label: t('ui.disable4e6fd0e'), hint: t('providers.migration.stopSelectedProvidersFromScheduling7244c5'), icon: PowerOff, accent: 'bg-background text-primary shadow-sm ring-1 ring-primary/25' },
  { value: 'delete' as const, label: t('ui.delete'), hint: t('ui.permanentlyDeleteTheSelectedProvidersEndpointsAccountsAndConfigurationThis'), icon: Trash2, accent: 'bg-background text-destructive shadow-sm ring-1 ring-destructive/30' },
])

const searchText = ref('')
const selected = ref(new Set<string>())
const action = ref<BatchAction>('disable')
const executing = ref(false)
const progress = ref({ done: 0, total: 0, label: '' })
const resultMessage = ref('')

const current = computed(() => actionOptions.value.find(option => option.value === action.value) ?? actionOptions.value[1])
const destructive = computed(() => action.value === 'delete')
const footerStats = computed(() => {
  const active = props.providers.filter(provider => provider.is_active).length
  return [
    { label: t('ui.selected'), value: selected.value.size, class: '[&>span]:font-semibold [&>span]:text-foreground' },
    { label: t('ui.thisPage'), value: props.providers.length, class: 'before:mr-2 before:text-border before:content-["·"]' },
    { label: t('ui.activee85e590'), value: active, class: 'text-emerald-600 dark:text-emerald-400' },
    { label: t('ui.disable4e6fd0e'), value: props.providers.length - active, class: '' },
  ]
})
const filteredProviders = computed(() => {
  const keyword = searchText.value.trim().toLowerCase()
  return props.providers.filter(provider => !keyword
    || [provider.name, provider.description, provider.website].some(value => (value || '').toLowerCase().includes(keyword)))
})
const allFilteredSelected = computed(() => filteredProviders.value.length > 0
  && filteredProviders.value.every(provider => selected.value.has(provider.id)))

function setSelected(ids: string[], checked: boolean) {
  const next = new Set(selected.value)
  ids.forEach(id => (checked ? next.add(id) : next.delete(id)))
  selected.value = next
}
const selectAll = computed(() => ({
  checked: allFilteredSelected.value,
  disabled: filteredProviders.value.length === 0 || executing.value,
  'onUpdate:checked': (checked: boolean) => setSelected(filteredProviders.value.map(provider => provider.id), checked),
}))

async function confirmAndExecute() {
  if (selected.value.size === 0 || executing.value) return
  const count = String(selected.value.size)
  const confirmed = await confirm({
    title: t('providers.migration.batchProviders9d3da1', { value: current.value.label }),
    message: destructive.value
      ? t('providers.migration.deleteProvidersAndAllTheira6a45b', { value: count })
      : t('providers.migration.applyToProviders7d8b7d', { value: count, value_2: current.value.label }),
    confirmText: destructive.value ? t('ui.confirmDeletion') : t('ui.confirmAction'),
    ...(destructive.value ? { variant: 'destructive' as const } : {}),
  })
  if (confirmed) await execute()
}

async function execute() {
  const targets = props.providers.filter(provider => selected.value.has(provider.id))
  if (targets.length === 0) return warning(t('ui.selectProvidersFirst'))
  executing.value = true
  resultMessage.value = ''
  progress.value = { done: 0, total: targets.length, label: '' }
  let succeeded = 0
  for (const provider of targets) {
    progress.value.label = t('providers.migration.message9bfe53', { value: current.value.label, value_2: provider.name })
    try {
      if (action.value === 'delete') {
        const { task_id } = await deleteProvider(provider.id)
        await waitForProviderDelete(provider.id, task_id)
      } else {
        await updateProvider(provider.id, { is_active: action.value === 'enable' })
      }
      succeeded += 1
    } catch (err) {
      log.error('Provider batch action failed', err)
    }
    progress.value.done += 1
  }
  const failed = targets.length - succeeded
  resultMessage.value = t('providers.migration.completedSucceededFaileded7158', { value: String(succeeded), value_2: String(failed) })
  ;(failed ? warning : success)(resultMessage.value)
  if (succeeded > 0) {
    selected.value = new Set()
    emit('changed')
  }
  executing.value = false
}

watch(() => props.modelValue, (open) => {
  if (!open) return
  searchText.value = ''
  selected.value = new Set()
  action.value = 'disable'
  resultMessage.value = ''
})
// Drop selections for providers that left the list.
watch(() => props.providers.map(provider => provider.id), (ids) => {
  selected.value = new Set(ids.filter(id => selected.value.has(id)))
})
</script>
