<template>
  <BaseSettingsImportDialog
    variant="aggregate"
    :dialog-open="aggregateImportDialogOpen"
    :result-dialog-open="aggregateImportResultDialogOpen"
    :has-preview="Boolean(aggregateImportPreview)"
    :has-result="Boolean(aggregateImportResult)"
    :merge-mode="aggregateMergeMode"
    :merge-mode-select-open="aggregateMergeModeSelectOpen"
    :loading="importAggregateLoading"
    :progress="importAggregateProgress"
    :preview-sections="previewSections"
    :result-stats="resultStats"
    :warnings="warningMessages"
    @confirm="$emit('confirm')"
    @update:dialog-open="$emit('update:aggregateImportDialogOpen', $event)"
    @update:result-dialog-open="$emit('update:aggregateImportResultDialogOpen', $event)"
    @update:merge-mode="$emit('update:aggregateMergeMode', $event)"
    @update:merge-mode-select-open="$emit('update:aggregateMergeModeSelectOpen', $event)"
  />
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from '@/i18n'
import type { AggregateExportData, AggregateImportResponse } from '@/api/admin'
import type { ImportProgressState } from './composables/useConfigExportImport'
import BaseSettingsImportDialog, {
  type ImportPreviewSection,
  type ImportResultStatItem,
} from './BaseSettingsImportDialog.vue'

const props = defineProps<{
  aggregateImportDialogOpen: boolean
  aggregateImportResultDialogOpen: boolean
  aggregateImportPreview: AggregateExportData | null
  aggregateImportResult: AggregateImportResponse | null
  aggregateMergeMode: 'skip' | 'overwrite' | 'error'
  aggregateMergeModeSelectOpen: boolean
  importAggregateLoading: boolean
  importAggregateProgress: ImportProgressState | null
}>()

defineEmits<{
  confirm: []
  'update:aggregateImportDialogOpen': [value: boolean]
  'update:aggregateImportResultDialogOpen': [value: boolean]
  'update:aggregateMergeMode': [value: 'skip' | 'overwrite' | 'error']
  'update:aggregateMergeModeSelectOpen': [value: boolean]
}>()

const { t } = useI18n()

const warningMessages = computed(() => {
  if (!props.aggregateImportResult) return []
  return [
    ...props.aggregateImportResult.config.stats.errors.map(message => t('settings.import.configurationError', { message })),
    ...props.aggregateImportResult.users.stats.errors.map(message => t('settings.import.userError', { message })),
  ]
})

const previewSections = computed<ImportPreviewSection[]>(() => {
  const preview = props.aggregateImportPreview
  if (!preview) return []
  const unit = t('ui.items3a11681')
  const providers = preview.config_data.providers ?? []
  const users = preview.user_data.users ?? []
  const agg = preview.user_data.usage_aggregates
  const aggTotal = (agg?.stats_daily?.length ?? 0) + (agg?.stats_user_daily?.length ?? 0) + (agg?.stats_daily_api_key?.length ?? 0)
  const userItems: string[] = []
  if (preview.user_data.user_groups?.length) userItems.push(`${t('ui.userGroups')} ${preview.user_data.user_groups.length} ${unit}`)
  userItems.push(
    `${t('ui.users')} ${users.length} ${unit}`,
    `API Keys: ${users.reduce((sum, u) => sum + (u.api_keys?.length || 0), 0)} ${unit}`,
  )
  if (preview.user_data.standalone_keys?.length) userItems.push(`${t('ui.standaloneBalanceKeys')} ${preview.user_data.standalone_keys.length} ${unit}`)
  if (aggTotal > 0) userItems.push(`${t('ui.aggregatedStatistics')} ${aggTotal} ${t('ui.rows')}`)

  return [
    {
      title: t('ui.configurationData'),
      items: [
        `${t('ui.globalModels')} ${preview.config_data.global_models?.length || 0} ${unit}`,
        `${t('ui.providers')} ${providers.length} ${unit}`,
        `API Keys: ${providers.reduce((sum, p) => sum + (p.api_keys?.length || 0), 0)} ${unit}`,
      ],
    },
    { title: t('ui.userData'), items: userItems },
  ]
})

const resultStats = computed<ImportResultStatItem[]>(() => {
  const res = props.aggregateImportResult
  if (!res) return []
  const agg = res.users.stats.usage_aggregates
  let aggText = ''
  if (agg) {
    const counters = [agg.stats_daily, agg.stats_user_daily, agg.stats_daily_api_key]
    const created = counters.reduce((sum, item) => sum + item.created, 0)
    const updated = counters.reduce((sum, item) => sum + item.updated, 0)
    const skipped = counters.reduce((sum, item) => sum + item.skipped, 0)
    if (created + updated + skipped > 0) {
      aggText = ` ${t('ui.aggregatedStatisticsf4c3024')} ${t('settings.import.counts', { created, updated, skipped })}`
    }
  }
  const c = res.config.stats
  const u = res.users.stats
  return [
    {
      label: t('ui.configurationData'),
      text: `${t('ui.globalModelsCreated')} ${c.global_models.created}${t('ui.providersCreated')} ${c.providers.created}${t('ui.apiKeysCreated')} ${c.keys.created}`,
    },
    {
      label: t('ui.userData'),
      text: `${t('ui.usersCreated')} ${u.users.created}${t('ui.apiKeysCreated')} ${u.api_keys.created}${t('ui.skippedd5f7caa')} ${u.users.skipped} ${t('ui.users459fab8')}${aggText}`,
    },
  ]
})
</script>
