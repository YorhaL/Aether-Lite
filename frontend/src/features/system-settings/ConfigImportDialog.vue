<template>
  <BaseSettingsImportDialog
    variant="config"
    :dialog-open="importDialogOpen"
    :result-dialog-open="importResultDialogOpen"
    :has-preview="Boolean(importPreview)"
    :has-result="Boolean(importResult)"
    :merge-mode="mergeMode"
    :merge-mode-select-open="mergeModeSelectOpen"
    :loading="importLoading"
    :progress="importProgress"
    :preview-items="previewItems"
    :result-stats="resultStats"
    :warnings="importResult?.stats.errors ?? []"
    @confirm="$emit('confirm')"
    @update:dialog-open="$emit('update:importDialogOpen', $event)"
    @update:result-dialog-open="$emit('update:importResultDialogOpen', $event)"
    @update:merge-mode="$emit('update:mergeMode', $event)"
    @update:merge-mode-select-open="$emit('update:mergeModeSelectOpen', $event)"
  />
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from '@/i18n'
import type { ConfigExportData, ConfigImportResponse } from '@/api/admin'
import type { ImportProgressState } from './composables/useConfigExportImport'
import BaseSettingsImportDialog, { type ImportResultStatItem } from './BaseSettingsImportDialog.vue'

const props = defineProps<{
  importDialogOpen: boolean
  importResultDialogOpen: boolean
  importPreview: ConfigExportData | null
  importResult: ConfigImportResponse | null
  mergeMode: 'skip' | 'overwrite' | 'error'
  mergeModeSelectOpen: boolean
  importLoading: boolean
  importProgress: ImportProgressState | null
}>()

defineEmits<{
  confirm: []
  'update:importDialogOpen': [value: boolean]
  'update:importResultDialogOpen': [value: boolean]
  'update:mergeMode': [value: 'skip' | 'overwrite' | 'error']
  'update:mergeModeSelectOpen': [value: boolean]
}>()

const { t } = useI18n()

const previewItems = computed(() => {
  const preview = props.importPreview
  if (!preview) return []
  const unit = t('ui.items3a11681')
  const providers = preview.providers ?? []
  const items = [
    `${t('ui.globalModels')} ${preview.global_models?.length || 0} ${unit}`,
    `${t('ui.providers')} ${providers.length} ${unit}`,
    `${t('ui.endpoints')} ${providers.reduce((sum, p) => sum + (p.endpoints?.length || 0), 0)} ${unit}`,
    `API Keys: ${providers.reduce((sum, p) => sum + (p.api_keys?.length || 0), 0)} ${unit}`,
  ]
  if (preview.oauth_providers?.length) items.push(`OAuth Providers: ${preview.oauth_providers.length} ${unit}`)
  return items
})

const resultStats = computed<ImportResultStatItem[]>(() => {
  const stats = props.importResult?.stats
  if (!stats) return []
  const items: ImportResultStatItem[] = [
    { label: t('ui.globalModel'), ...stats.global_models },
    { label: t('nav.providers'), ...stats.providers },
    { label: t('ui.endpoint52fff16'), ...stats.endpoints },
    { label: 'API Keys', created: stats.keys.created, skipped: stats.keys.skipped },
    { label: t('ui.modelConfiguration'), ...stats.models, colSpan2: true },
  ]
  if (stats.oauth) items.push({ label: 'OAuth Providers', ...stats.oauth })
  return items
})
</script>
