<template>
  <TabCard
    :title="t('guide.nav.concepts.modelMapping')"
    :action-label="t('ui.addMapping')"
    :action-icon="Plus"
    :items="rows"
    :loading="loading"
    :unit="t('ui.mappings4d33911')"
    :empty-icon="Tag"
    :empty-text="t('ui.noModelMappings')"
    :empty-hint="t('ui.addAMappingToConfigureModelNameAliases')"
    @action="openDialog(null)"
  >
    <template #default="{ items }">
      <div class="divide-y divide-border/40">
        <div
          v-for="row in items"
          :key="row.key"
        >
          <div
            class="flex items-start justify-between px-4 py-3 hover:bg-muted/20 cursor-pointer"
            @click="expanded = toggleIn(expanded, row.key)"
          >
            <div class="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1.5">
              <ChevronRight
                class="w-4 h-4 text-muted-foreground shrink-0 transition-transform self-start mt-0.5"
                :class="{ 'rotate-90': expanded.includes(row.key) }"
              />
              <div class="flex min-w-0 flex-[1_1_12rem] flex-col">
                <span class="font-semibold text-sm truncate">{{ row.title }}</span>
                <span
                  v-if="row.subtitle"
                  class="text-xs text-muted-foreground truncate"
                >{{ row.subtitle }}</span>
              </div>
              <Badge
                :variant="row.group ? 'default' : 'secondary'"
                class="text-xs shrink-0"
              >
                {{ row.group ? t('ui.exact') : t('ui.regex') }}
              </Badge>
              <span class="text-xs text-muted-foreground shrink-0">| {{ row.names.length }} {{ t('ui.mappings4d33911') }}</span>
              <template v-if="row.group">
                <Badge
                  v-for="scope in groupScopes(row.group)"
                  :key="scope.label"
                  variant="outline"
                  class="min-w-0 max-w-full text-xs"
                  :title="scope.title"
                >
                  <span class="truncate">{{ scope.label }}</span>
                </Badge>
              </template>
              <span
                v-else-if="row.keys.length > 0"
                class="text-xs text-muted-foreground shrink-0"
              >· {{ row.keys.length }} Key</span>
            </div>
            <div
              v-if="row.group"
              class="flex items-center gap-1.5 ml-4 shrink-0"
              @click.stop
            >
              <Button
                v-for="action in groupActions(row.group)"
                :key="action.title"
                variant="ghost"
                size="icon"
                class="h-8 w-8"
                :class="action.class"
                :title="action.title"
                @click="action.run"
              >
                <component
                  :is="action.icon"
                  class="w-3.5 h-3.5"
                />
              </Button>
            </div>
          </div>

          <div
            v-show="expanded.includes(row.key)"
            class="bg-muted/30 border-t border-border/30"
          >
            <div class="px-4 py-3 space-y-3">
              <div
                v-for="key in row.keys"
                :key="key.key_id"
                :class="{ 'bg-background rounded-md border p-3': key.key_id }"
              >
                <div
                  v-if="key.key_id"
                  class="flex items-center gap-3 mb-2"
                >
                  <div class="flex flex-col shrink-0">
                    <span class="font-medium text-sm">{{ key.key_name || t('ui.unnamedKey') }}</span>
                    <span class="text-xs text-muted-foreground font-mono">{{ key.masked_key }}</span>
                  </div>
                  <template v-if="key.patterns">
                    <div class="w-px h-8 bg-border shrink-0" />
                    <div
                      class="flex-1 min-w-0 font-mono text-[11px] text-muted-foreground line-clamp-2"
                      :title="key.patterns"
                    >
                      {{ key.patterns }}
                    </div>
                  </template>
                </div>
                <div
                  v-for="name in key.names"
                  :key="name"
                  class="font-mono text-sm truncate py-1"
                >
                  {{ name }}
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </template>
  </TabCard>

  <ModelMappingDialog
    v-if="dialogOpen"
    v-model:open="dialogOpen"
    :provider-id="provider.id"
    :models="models ?? []"
    :endpoints="endpoints"
    :editing-group="editingGroup"
    :has-auto-fetch-key="(providerKeys ?? []).some(key => key.auto_fetch_models) || provider.active_keys > 0"
    @saved="$emit('refresh')"
  />

  <AlertDialog
    :model-value="!!deletingGroup"
    :title="t('ui.deleteMapping')"
    :description="deleteDescription"
    :confirm-text="t('ui.delete')"
    :cancel-text="t('common.cancel')"
    type="danger"
    @update:model-value="!$event && (deletingGroup = null)"
    @confirm="confirmDelete"
    @cancel="deletingGroup = null"
  />
</template>

<script setup lang="ts">
import { computed, ref } from 'vue'
import { ChevronRight, Edit, Plus, Tag, Trash2 } from 'lucide-vue-next'
import { Badge, Button } from '@/components/ui'
import AlertDialog from '@/components/common/AlertDialog.vue'
import { useToast } from '@/composables/useToast'
import { useI18n } from '@/i18n'
import { parseApiError } from '@/utils/errorParser'
import type { Model, ProviderEndpoint, ProviderMappingPreviewResponse, ProviderWithEndpointsSummary } from '@/api/endpoints'
import type { EndpointAPIKey } from '@/api/endpoints/keys'
import { updateModel } from '@/api/endpoints/models'
import ModelMappingDialog from '../ModelMappingDialog.vue'
import TabCard from './TabCard.vue'
import {
  type AliasGroup, endpointLabels, formatEndpointScope, formatRequestScope, groupAliases, toggleIn, withoutAliasGroup,
} from '../../utils/modelMappingScope'

const props = defineProps<{
  provider: ProviderWithEndpointsSummary
  endpoints?: ProviderEndpoint[]
  providerKeys?: EndpointAPIKey[]
  models?: Model[]
  mappingPreview?: ProviderMappingPreviewResponse | null
  loading?: boolean
}>()
const emit = defineEmits<{ refresh: [] }>()

const { t } = useI18n()
const { success: showSuccess, error: showError } = useToast()

const dialogOpen = ref(false)
const editingGroup = ref<AliasGroup | null>(null)
const deletingGroup = ref<AliasGroup | null>(null)
const expanded = ref<string[]>([])

interface RegexKey { key_id: string; key_name: string; masked_key: string; names: string[]; patterns: string }
interface Row { key: string; title: string; subtitle?: string; names: string[]; group?: AliasGroup; keys: RegexKey[] }

const groupScopes = (group: AliasGroup) => {
  const endpoints = props.endpoints ?? []
  const endpointScope = formatEndpointScope(group.endpointIds, endpoints)
  const requestScope = formatRequestScope(group.operations)
  return [
    { label: endpointScope, title: group.endpointIds.length ? endpointLabels(group.endpointIds, endpoints).join('、') : endpointScope },
    { label: requestScope, title: requestScope },
  ]
}

const rows = computed<Row[]>(() => {
  const exact: Row[] = groupAliases(props.models ?? []).map(group => ({
    key: `exact-${group.model.id}-${group.key}`,
    title: group.model.global_model_display_name || group.model.provider_model_name,
    subtitle: group.model.provider_model_name,
    names: group.aliases.map(alias => alias.name),
    group,
    keys: [{ key_id: '', key_name: '', masked_key: '', names: group.aliases.map(alias => alias.name), patterns: '' }],
  }))
  // Regex mappings come from the preview, grouped by GlobalModel with per-key matches; tolerate malformed previews.
  const regex = new Map<string, Row>()
  const previewKeys = props.mappingPreview?.keys
  for (const key of Array.isArray(previewKeys) ? previewKeys : []) {
    for (const gm of Array.isArray(key.matching_global_models) ? key.matching_global_models : []) {
      const matches = Array.isArray(gm.matched_models) ? gm.matched_models : []
      const row = regex.get(gm.global_model_id) ?? {
        key: `regex-${gm.global_model_id}`,
        title: gm.display_name || gm.global_model_name || gm.global_model_id,
        subtitle: gm.global_model_name,
        names: [],
        keys: [],
      }
      regex.set(gm.global_model_id, row)
      const names = matches.map(match => match.allowed_model)
      row.keys.push({ ...key, names, patterns: [...new Set(matches.map(match => match.mapping_pattern).filter(Boolean))].join(', ') })
      row.names = [...new Set([...row.names, ...names])]
    }
  }
  const byTitle = (a: Row, b: Row) => a.title.localeCompare(b.title)
  return [...exact.sort(byTitle), ...[...regex.values()].sort(byTitle)]
})

const deleteDescription = computed(() => {
  const group = deletingGroup.value
  if (!group) return ''
  const [endpointScope, requestScope] = groupScopes(group)
  return t('providers.migration.deleteMappingsForModelUnder7e3e4a', {
    value: group.model.global_model_display_name || group.model.provider_model_name,
    value_2: endpointScope.label,
    value_3: requestScope.label,
    value_4: String(group.aliases.length),
    value_5: group.aliases.map(alias => alias.name).join(', '),
  })
})

const groupActions = (group: AliasGroup) => [
  { title: t('ui.editMapping'), icon: Edit, class: '', run: () => openDialog(group) },
  { title: t('ui.deleteMapping'), icon: Trash2, class: 'hover:text-destructive', run: () => { deletingGroup.value = group } },
]

function openDialog(group: AliasGroup | null) {
  editingGroup.value = group
  dialogOpen.value = true
}

async function confirmDelete() {
  const group = deletingGroup.value
  if (!group) return
  try {
    const remaining = withoutAliasGroup(group.model.provider_model_mappings ?? [], group)
    await updateModel(props.provider.id, group.model.id, { provider_model_mappings: remaining.length ? remaining : null })
    showSuccess(t('ui.mappingDeleted'))
    deletingGroup.value = null
    emit('refresh')
  } catch (err: unknown) {
    showError(parseApiError(err, t('ui.deletionFailed')), t('ui.error'))
  }
}

defineExpose({ dialogOpen: computed(() => dialogOpen.value || !!deletingGroup.value) })
</script>
