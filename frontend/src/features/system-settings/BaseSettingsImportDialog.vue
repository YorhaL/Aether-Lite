<template>
  <Dialog
    :open="dialogOpen"
    :title="copy.title"
    :description="t('ui.chooseHowToHandleConflictsAndConfirmTheImport')"
    @update:open="$emit('update:dialogOpen', $event)"
  >
    <div class="space-y-4">
      <div
        v-if="hasPreview"
        class="text-sm"
      >
        <p class="font-medium mb-2">
          {{ copy.previewTitle }}
        </p>
        <div
          v-if="previewSections.length > 0"
          class="grid grid-cols-1 sm:grid-cols-2 gap-4 text-muted-foreground"
        >
          <div
            v-for="section in previewSections"
            :key="section.title"
          >
            <p class="font-medium text-foreground mb-1">
              {{ section.title }}
            </p>
            <ul class="space-y-1">
              <li
                v-for="(line, index) in section.items"
                :key="index"
              >
                {{ line }}
              </li>
            </ul>
          </div>
        </div>
        <ul
          v-else
          class="space-y-1 text-muted-foreground"
        >
          <li
            v-for="(item, index) in previewItems"
            :key="index"
          >
            {{ item }}
          </li>
        </ul>
      </div>

      <div>
        <Label class="block text-sm font-medium mb-2">{{ t('ui.conflictHandling') }}</Label>
        <Select
          :model-value="mergeMode"
          :open="mergeModeSelectOpen"
          @update:model-value="handleMergeModeUpdate"
          @update:open="$emit('update:mergeModeSelectOpen', $event)"
        >
          <SelectTrigger><SelectValue /></SelectTrigger>
          <SelectContent>
            <SelectItem value="skip">
              {{ copy.skipOption }}
            </SelectItem>
            <SelectItem value="overwrite">
              {{ copy.overwriteOption }}
            </SelectItem>
            <SelectItem value="error">
              {{ t('ui.abortIfAConflictIsFound') }}
            </SelectItem>
          </SelectContent>
        </Select>
        <p class="mt-1 text-xs text-muted-foreground">
          {{ mergeMode === 'skip' ? copy.skipHint : mergeMode === 'overwrite' ? copy.overwriteHint : copy.errorHint }}
        </p>
      </div>

      <p class="text-xs text-muted-foreground">
        {{ copy.note }}
      </p>

      <div
        v-if="progress"
        class="space-y-2 rounded-md border border-border p-3"
      >
        <div class="flex items-center justify-between gap-3 text-xs text-muted-foreground">
          <span>{{ progress.message }}</span>
          <span>{{ progress.percent }}%</span>
        </div>
        <div class="h-1.5 overflow-hidden rounded-full bg-muted">
          <div
            class="h-full bg-primary transition-all"
            :style="{ width: `${progress.percent}%` }"
          />
        </div>
      </div>
    </div>

    <template #footer>
      <Button
        variant="outline"
        @click="$emit('update:dialogOpen', false); $emit('update:mergeModeSelectOpen', false)"
      >
        {{ t('common.cancel') }}
      </Button>
      <Button
        :disabled="loading"
        @click="$emit('confirm')"
      >
        {{ loading ? t('ui.importingc70b341') : t('ui.confirmImport') }}
      </Button>
    </template>
  </Dialog>

  <Dialog
    :open="resultDialogOpen"
    :title="copy.resultTitle"
    @update:open="$emit('update:resultDialogOpen', $event)"
  >
    <div
      v-if="hasResult"
      class="space-y-4"
    >
      <div :class="variant === 'aggregate' ? 'grid grid-cols-1 sm:grid-cols-2 gap-4 text-sm' : 'grid grid-cols-2 gap-4 text-sm'">
        <div
          v-for="(stat, index) in resultStats"
          :key="index"
          :class="stat.colSpan2 ? 'col-span-2' : undefined"
        >
          <p class="font-medium">
            {{ stat.label }}
          </p>
          <p class="text-muted-foreground">
            {{ stat.text !== undefined
              ? stat.text
              : `${t('ui.created64aefde')} ${stat.created ?? 0}${stat.updated !== undefined ? `${t('ui.updated')} ${stat.updated}` : ''}${t('ui.skipped')} ${stat.skipped ?? 0}` }}
          </p>
        </div>
      </div>

      <div
        v-if="warnings.length > 0"
        class="p-3 bg-destructive/10 rounded-lg"
      >
        <p class="font-medium text-destructive mb-2">
          {{ t('ui.warnings') }}
        </p>
        <ul class="text-sm text-destructive space-y-1">
          <li
            v-for="(err, index) in warnings"
            :key="index"
          >
            {{ err }}
          </li>
        </ul>
      </div>
    </div>

    <template #footer>
      <Button @click="$emit('update:resultDialogOpen', false)">
        {{ t('ui.confirmfac2a67') }}
      </Button>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from '@/i18n'
import { Button, Dialog, Label, Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui'
import type { ImportProgressState } from './composables/useConfigExportImport'

export interface ImportResultStatItem {
  label: string
  text?: string
  created?: number
  updated?: number
  skipped?: number
  colSpan2?: boolean
}

export interface ImportPreviewSection {
  title: string
  items: string[]
}

const props = withDefaults(defineProps<{
  variant: 'config' | 'users' | 'aggregate'
  dialogOpen: boolean
  resultDialogOpen: boolean
  hasPreview: boolean
  hasResult: boolean
  mergeMode: 'skip' | 'overwrite' | 'error'
  mergeModeSelectOpen: boolean
  loading: boolean
  progress: ImportProgressState | null
  previewItems?: string[]
  previewSections?: ImportPreviewSection[]
  resultStats?: ImportResultStatItem[]
  warnings?: string[]
}>(), {
  previewItems: () => [],
  previewSections: () => [],
  resultStats: () => [],
  warnings: () => [],
})

const emit = defineEmits<{
  confirm: []
  'update:dialogOpen': [value: boolean]
  'update:resultDialogOpen': [value: boolean]
  'update:mergeMode': [value: 'skip' | 'overwrite' | 'error']
  'update:mergeModeSelectOpen': [value: boolean]
}>()

const { t } = useI18n()

const copy = computed(() => {
  if (props.variant === 'config') {
    return {
      title: t('ui.importConfiguration'),
      resultTitle: t('ui.importCompleted613fef'),
      previewTitle: t('ui.configurationPreview'),
      skipOption: t('ui.skipAndKeepExistingConfiguration'),
      overwriteOption: t('ui.overwriteWithImportedConfiguration'),
      skipHint: t('ui.keepExistingConfigurationAndImportOnlyNewEntries'),
      overwriteHint: t('ui.replaceExistingConfigurationWithImportedConfiguration'),
      errorHint: t('ui.conflictsAreCheckedBeforeAnyDataIsWrittenTheImport'),
      note: t('ui.duplicateApiKeysAreSkippedAutomaticallyNoDuplicateRecordsAre'),
    }
  }
  if (props.variant === 'users') {
    return {
      title: t('ui.importUserData'),
      resultTitle: t('ui.userDataImported'),
      previewTitle: t('ui.dataPreview'),
      skipOption: t('ui.skipAndKeepExistingUsers'),
      overwriteOption: t('ui.overwriteWithImportedData'),
      skipHint: t('ui.keepExistingUsersAndImportOnlyNewUsers'),
      overwriteHint: t('ui.replaceExistingUserDataWithImportedData'),
      errorHint: t('ui.conflictsAreCheckedBeforeAnyDataIsWrittenTheImport'),
      note: t('ui.backupsDoNotExportOrRestorePasswordsOrApiKey'),
    }
  }
  return {
    title: t('ui.importFullBackup'),
    resultTitle: t('ui.fullBackupImported'),
    previewTitle: t('ui.fullBackupPreview'),
    skipOption: t('ui.skipAndKeepExistingData'),
    overwriteOption: t('ui.overwriteWithImportedData'),
    skipHint: t('ui.keepExistingDataAndImportOnlyNewEntries'),
    overwriteHint: t('ui.replaceExistingDataWithImportedData'),
    errorHint: t('ui.stopTheImportIfAConflictIsFound'),
    note: t('ui.configurationIsImportedBeforeUserDataPasswordsAndUserOr'),
  }
})

function handleMergeModeUpdate(value: unknown) {
  if (value === 'skip' || value === 'overwrite' || value === 'error') emit('update:mergeMode', value)
}
</script>
