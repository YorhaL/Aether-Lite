<script setup lang="ts">
import { useI18n } from '@/i18n'
import { Dialog, Button, Input, Label } from '@/components/ui'
import { CheckCircle, AlertTriangle } from 'lucide-vue-next'
import { useClipboard } from '@/composables/useClipboard'

const props = withDefaults(
  defineProps<{
    modelValue: boolean
    title: string
    description: string
    label: string
    secretValue: string
    confirmText: string
    warningText?: string
    persistent?: boolean
  }>(),
  {
    warningText: undefined,
    persistent: false,
  }
)

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  confirm: []
}>()

const { t } = useI18n()
const { copyToClipboard } = useClipboard()

function handleConfirm() {
  emit('confirm')
  emit('update:modelValue', false)
}
</script>

<template>
  <Dialog
    :model-value="modelValue"
    size="lg"
    :persistent="persistent"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <template #header>
      <div class="border-b border-border px-6 py-4">
        <div class="flex items-center gap-3">
          <div class="flex h-9 w-9 items-center justify-center rounded-lg bg-emerald-100 dark:bg-emerald-900/30 flex-shrink-0">
            <CheckCircle class="h-5 w-5 text-emerald-600 dark:text-emerald-400" />
          </div>
          <div class="flex-1 min-w-0">
            <h3 class="text-lg font-semibold text-foreground leading-tight">
              {{ title }}
            </h3>
            <p class="text-xs text-muted-foreground">
              {{ description }}
            </p>
          </div>
        </div>
      </div>
    </template>

    <div class="space-y-4">
      <div class="space-y-2">
        <Label class="text-sm font-medium">{{ label }}</Label>
        <div class="flex items-center gap-2">
          <Input
            type="text"
            :model-value="secretValue"
            readonly
            class="flex-1 font-mono text-sm bg-muted/50 h-11"
            @click="($event.target as HTMLInputElement)?.select()"
          />
          <Button
            class="h-11"
            @click="copyToClipboard(props.secretValue)"
          >
            {{ t('common.copy') }}
          </Button>
        </div>
      </div>

      <div
        v-if="warningText"
        class="p-3 rounded-lg bg-amber-50 dark:bg-amber-950/30 border border-amber-200 dark:border-amber-800"
      >
        <div class="flex gap-2">
          <AlertTriangle class="h-4 w-4 text-amber-600 dark:text-amber-400 flex-shrink-0 mt-0.5" />
          <p class="text-sm text-amber-800 dark:text-amber-200">
            {{ warningText }}
          </p>
        </div>
      </div>
    </div>

    <template #footer>
      <slot name="footer-extra" />
      <Button
        class="h-10 px-5"
        @click="handleConfirm"
      >
        {{ confirmText }}
      </Button>
    </template>
  </Dialog>
</template>
