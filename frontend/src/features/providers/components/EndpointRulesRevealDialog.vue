<template>
  <Dialog
    :model-value="modelValue"
    :title="t('ui.viewOriginalRules')"
    size="2xl"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <div class="space-y-3">
      <p class="text-sm text-muted-foreground">
        {{ t('ui.showsSavedRulesOnlyWhichMayContainSecretsUnsavedEdits') }}
      </p>
      <div
        v-if="status === 'loading'"
        role="status"
        class="flex items-center gap-2 py-6 text-sm text-muted-foreground"
      >
        <Loader2 class="h-4 w-4 animate-spin" />
        {{ t('common.loading') }}
      </div>
      <p
        v-else-if="status === 'failed'"
        role="alert"
        class="text-sm text-destructive"
      >
        {{ t('ui.unableToLoadRulesCloseThisDialogAndTryAgain') }}
      </p>
      <Textarea
        v-else-if="rulesJson"
        :model-value="rulesJson"
        :aria-label="t('ui.originalRulesJson')"
        readonly
        spellcheck="false"
        class="min-h-[320px] font-mono text-xs leading-relaxed"
      />
    </div>
    <template #footer>
      <Button
        variant="outline"
        @click="emit('update:modelValue', false)"
      >
        {{ t('ui.close') }}
      </Button>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue'
import { Loader2 } from 'lucide-vue-next'
import { Button, Dialog, Textarea } from '@/components/ui'
import { revealEndpointRules } from '@/api/endpoints'
import { useI18n } from '@/i18n'

const props = defineProps<{ modelValue: boolean; endpointId: string | null }>()
const emit = defineEmits<{ 'update:modelValue': [value: boolean] }>()
const { t } = useI18n()

// Plaintext rules are never cached: cleared on close or endpoint switch and fetched again on open.
const rulesJson = ref('')
const status = ref<'idle' | 'loading' | 'failed'>('idle')

watch(() => [props.modelValue, props.endpointId] as const, async ([open, endpointId], _previous, onCleanup) => {
  rulesJson.value = ''
  status.value = open && endpointId ? 'loading' : 'idle'
  if (!open || !endpointId) return
  const controller = new AbortController()
  onCleanup(() => {
    controller.abort()
    rulesJson.value = ''
  })
  try {
    const rules = await revealEndpointRules(endpointId, controller.signal)
    if (controller.signal.aborted) return
    rulesJson.value = JSON.stringify(rules, null, 2)
    status.value = 'idle'
  } catch {
    if (!controller.signal.aborted) status.value = 'failed'
  }
}, { immediate: true })
</script>
