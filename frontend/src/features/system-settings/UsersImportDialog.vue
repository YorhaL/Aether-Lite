<template>
  <BaseSettingsImportDialog
    variant="users"
    :dialog-open="importUsersDialogOpen"
    :result-dialog-open="importUsersResultDialogOpen"
    :has-preview="Boolean(importUsersPreview)"
    :has-result="Boolean(importUsersResult)"
    :merge-mode="usersMergeMode"
    :merge-mode-select-open="usersMergeModeSelectOpen"
    :loading="importUsersLoading"
    :progress="importUsersProgress"
    :preview-items="previewItems"
    :result-stats="resultStats"
    :warnings="importUsersResult?.stats.errors ?? []"
    @confirm="$emit('confirm')"
    @update:dialog-open="$emit('update:importUsersDialogOpen', $event)"
    @update:result-dialog-open="$emit('update:importUsersResultDialogOpen', $event)"
    @update:merge-mode="$emit('update:usersMergeMode', $event)"
    @update:merge-mode-select-open="$emit('update:usersMergeModeSelectOpen', $event)"
  />
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from '@/i18n'
import type { UsersExportData, UsersImportResponse } from '@/api/admin'
import type { ImportProgressState } from './composables/useConfigExportImport'
import BaseSettingsImportDialog, { type ImportResultStatItem } from './BaseSettingsImportDialog.vue'

const props = defineProps<{
  importUsersDialogOpen: boolean
  importUsersResultDialogOpen: boolean
  importUsersPreview: UsersExportData | null
  importUsersResult: UsersImportResponse | null
  usersMergeMode: 'skip' | 'overwrite' | 'error'
  usersMergeModeSelectOpen: boolean
  importUsersLoading: boolean
  importUsersProgress: ImportProgressState | null
}>()

defineEmits<{
  confirm: []
  'update:importUsersDialogOpen': [value: boolean]
  'update:importUsersResultDialogOpen': [value: boolean]
  'update:usersMergeMode': [value: 'skip' | 'overwrite' | 'error']
  'update:usersMergeModeSelectOpen': [value: boolean]
}>()

const { t } = useI18n()

const previewItems = computed(() => {
  const preview = props.importUsersPreview
  if (!preview) return []
  const unit = t('ui.items3a11681')
  const users = preview.users ?? []
  const items: string[] = []
  if (preview.user_groups?.length) items.push(`${t('ui.userGroups')} ${preview.user_groups.length} ${unit}`)
  items.push(
    `${t('ui.users')} ${users.length} ${unit}`,
    `API Keys: ${users.reduce((sum, u) => sum + (u.api_keys?.length || 0), 0)} ${unit}`,
  )
  if (preview.standalone_keys?.length) items.push(`${t('ui.standaloneBalanceKeys')} ${preview.standalone_keys.length} ${unit}`)
  return items
})

const resultStats = computed<ImportResultStatItem[]>(() => {
  const stats = props.importUsersResult?.stats
  if (!stats) return []
  const items: ImportResultStatItem[] = []
  if (stats.user_groups) items.push({ label: t('ui.userGroups963ead0'), ...stats.user_groups })
  items.push(
    { label: t('auth.role.user'), ...stats.users },
    { label: 'API Keys', created: stats.api_keys.created, skipped: stats.api_keys.skipped },
  )
  if (stats.standalone_keys) {
    items.push({ label: t('ui.standaloneBalanceKeysa08a36d'), created: stats.standalone_keys.created, skipped: stats.standalone_keys.skipped, colSpan2: true })
  }
  return items
})
</script>
