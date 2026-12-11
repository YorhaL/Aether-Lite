<script setup lang="ts">
import { computed } from 'vue'
import { useI18n } from '@/i18n'
import { Button } from '@/components/ui'
import {
  Copy,
  DollarSign,
  Download,
  Pencil,
  Power,
  SquarePen,
  Terminal,
  Trash2,
} from 'lucide-vue-next'

const props = withDefaults(
  defineProps<{
    isActive: boolean
    disabled?: boolean
    disabledTitle?: string
    showCcSwitch?: boolean
    ccSwitchTestId?: string
    showInstall?: boolean
    showCopy?: boolean
    showWallet?: boolean
    showEdit?: boolean
    editIcon?: 'square-pen' | 'pencil'
    showToggle?: boolean
    showDelete?: boolean
    layout?: 'icon' | 'grid'
    compact?: boolean
    mutedTone?: boolean
  }>(),
  {
    disabled: false,
    disabledTitle: undefined,
    showCcSwitch: false,
    ccSwitchTestId: undefined,
    showInstall: false,
    showCopy: false,
    showWallet: false,
    showEdit: true,
    editIcon: 'square-pen',
    showToggle: true,
    showDelete: true,
    layout: 'icon',
    compact: false,
    mutedTone: false,
  }
)

const emit = defineEmits<{
  ccSwitch: []
  install: []
  copy: []
  wallet: []
  edit: []
  toggle: []
  delete: []
}>()

const { t } = useI18n()

const btnSizeClass = computed(() => (props.compact ? 'h-7 w-7' : 'h-8 w-8'))
const iconSizeClass = computed(() => (props.compact ? 'h-3.5 w-3.5' : 'h-4 w-4'))
const toneClass = computed(() => (props.mutedTone ? 'text-muted-foreground hover:text-foreground' : ''))
const deleteToneClass = computed(() => (props.mutedTone ? 'text-muted-foreground hover:text-destructive' : ''))

function actionTitle(normal: string): string {
  return props.disabled && props.disabledTitle ? props.disabledTitle : normal
}
</script>

<template>
  <div
    v-if="layout === 'grid'"
    class="grid grid-cols-2 gap-2 pt-0.5"
  >
    <Button
      v-if="showInstall"
      variant="outline"
      size="sm"
      class="h-8 text-xs"
      @click="emit('install')"
    >
      <Terminal class="mr-1.5 h-3.5 w-3.5" /> {{ t('ui.install') }}
    </Button>
    <Button
      v-if="showEdit"
      variant="outline"
      size="sm"
      class="h-8 text-xs"
      :disabled="disabled"
      @click="emit('edit')"
    >
      <component
        :is="editIcon === 'pencil' ? Pencil : SquarePen"
        class="mr-1.5 h-3.5 w-3.5"
      /> {{ t('ui.edit0518365') }}
    </Button>
    <Button
      v-if="showWallet"
      variant="outline"
      size="sm"
      class="h-8 text-xs"
      @click="emit('wallet')"
    >
      <DollarSign class="mr-1.5 h-3.5 w-3.5" /> {{ t('ui.wallet4cd1c82') }}
    </Button>
    <Button
      v-if="showToggle"
      variant="outline"
      size="sm"
      class="h-8 text-xs"
      :disabled="disabled"
      @click="emit('toggle')"
    >
      <Power class="mr-1.5 h-3.5 w-3.5" />
      {{ isActive ? t('ui.disable') : t('ui.enablef4f0ead') }}
    </Button>
    <Button
      v-if="showDelete"
      variant="outline"
      size="sm"
      class="col-span-2 h-8 border-rose-200 text-xs text-rose-600 hover:bg-rose-50 dark:border-rose-900/60 dark:hover:bg-rose-950/40"
      :disabled="disabled"
      @click="emit('delete')"
    >
      <Trash2 class="mr-1.5 h-3.5 w-3.5" /> {{ t('ui.delete') }}
    </Button>
  </div>

  <div
    v-else
    class="flex items-center"
    :class="compact ? 'gap-0.5 flex-shrink-0' : 'justify-center gap-1'"
  >
    <Button
      v-if="showCcSwitch"
      :data-testid="ccSwitchTestId"
      variant="ghost"
      size="icon"
      :class="[btnSizeClass, toneClass]"
      :title="t('ui.importIntoCcSwitch')"
      @click="emit('ccSwitch')"
    >
      <Download :class="iconSizeClass" />
    </Button>
    <Button
      v-if="showInstall"
      variant="ghost"
      size="icon"
      :class="[btnSizeClass, toneClass]"
      :title="t('ui.oneClickInstallAndConfigureCli')"
      @click="emit('install')"
    >
      <Terminal :class="iconSizeClass" />
    </Button>
    <Button
      v-if="showEdit"
      variant="ghost"
      size="icon"
      :class="[btnSizeClass, toneClass]"
      :title="actionTitle(t('ui.edit0518365'))"
      :disabled="disabled"
      @click="emit('edit')"
    >
      <component
        :is="editIcon === 'pencil' ? Pencil : SquarePen"
        :class="iconSizeClass"
      />
    </Button>
    <Button
      v-if="showCopy"
      variant="ghost"
      size="icon"
      :class="[btnSizeClass, toneClass]"
      :title="t('common.copy')"
      @click="emit('copy')"
    >
      <Copy :class="iconSizeClass" />
    </Button>
    <Button
      v-if="showWallet"
      variant="ghost"
      size="icon"
      :class="[btnSizeClass, toneClass]"
      :title="t('ui.walletOperation')"
      @click="emit('wallet')"
    >
      <DollarSign :class="iconSizeClass" />
    </Button>
    <Button
      v-if="showToggle"
      variant="ghost"
      size="icon"
      :class="[btnSizeClass, toneClass]"
      :title="actionTitle(isActive ? t('ui.disable') : t('ui.enablef4f0ead'))"
      :disabled="disabled"
      @click="emit('toggle')"
    >
      <Power :class="iconSizeClass" />
    </Button>
    <Button
      v-if="showDelete"
      variant="ghost"
      size="icon"
      :class="[btnSizeClass, deleteToneClass]"
      :title="actionTitle(t('ui.delete'))"
      :disabled="disabled"
      @click="emit('delete')"
    >
      <Trash2 :class="iconSizeClass" />
    </Button>
  </div>
</template>
