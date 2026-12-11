<template>
  <span
    class="inline-flex min-w-6 justify-center"
    @click.stop
    @mousedown.stop
    @pointerdown.stop
    @keydown.stop
  >
    <input
      v-if="editing"
      ref="inputRef"
      v-model="draft"
      type="number"
      min="0"
      :max="MAX"
      step="1"
      :disabled="disabled"
      :aria-label="label"
      class="h-7 w-14 rounded border border-input bg-background px-1 text-center text-xs tabular-nums focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      @blur="finish(false)"
      @keydown.enter.prevent="finish(true)"
      @keydown.esc.prevent="cancel(true)"
    >
    <button
      v-else
      ref="buttonRef"
      type="button"
      :disabled="disabled"
      :aria-label="label"
      :title="t('ui.clickToChangePriority')"
      class="min-h-7 min-w-6 rounded px-1 text-xs font-medium tabular-nums text-muted-foreground transition-colors hover:bg-muted hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-default disabled:opacity-50"
      @click="start"
    >
      {{ priority }}
    </button>
  </span>
</template>

<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { useI18n } from '@/i18n'

const props = defineProps<{ providerName: string; priority: number; disabled?: boolean; editContext?: string }>()
const emit = defineEmits<{ 'update:priority': [value: number] }>()
const MAX = 2147483647
const { t } = useI18n()
const label = computed(() => t('ui.priorityOfValueWithinTheGroup', { name: props.providerName }))
const editing = ref(false)
const draft = ref<string | number>('')
const inputRef = ref<HTMLInputElement | null>(null)
const buttonRef = ref<HTMLButtonElement | null>(null)

async function start() {
  if (props.disabled) return
  draft.value = String(props.priority)
  editing.value = true
  await nextTick()
  inputRef.value?.focus()
  inputRef.value?.select()
}

async function cancel(restoreFocus = false) {
  editing.value = false
  if (!restoreFocus) return
  await nextTick()
  buttonRef.value?.focus({ preventScroll: true })
}

function finish(restoreFocus: boolean) {
  if (!editing.value) return
  const value = String(draft.value).trim() === '' ? NaN : Number(draft.value)
  void cancel(restoreFocus)
  if (!props.disabled && Number.isInteger(value) && value >= 0 && value <= MAX && value !== props.priority) {
    emit('update:priority', value)
  }
}

// A new priority, lock state or editing context discards any unfinished draft.
watch(() => [props.priority, props.disabled, props.editContext], () => { void cancel() }, { flush: 'sync' })
</script>
