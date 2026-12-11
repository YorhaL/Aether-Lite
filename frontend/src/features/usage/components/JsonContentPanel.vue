<template>
  <div class="json-content-panel">
    <div class="json-panel-toolbar">
      <span class="json-panel-title">{{ title }}</span>
      <div class="json-panel-actions">
        <slot name="toolbar-actions-before" />
        <button
          :title="depth === 0 ? t('ui.expandAll') : t('ui.collapseAll')"
          class="json-panel-action"
          :disabled="expandDisabled"
          type="button"
          @click="setDepth(depth === 0 ? 999 : 0)"
        >
          <component
            :is="depth === 0 ? Maximize2 : Minimize2"
            class="w-3.5 h-3.5"
          />
        </button>
        <button
          :title="isCopied ? t('common.copied') : t('common.copy')"
          class="json-panel-action"
          :disabled="copyDisabled"
          type="button"
          @click="copy"
        >
          <Check
            v-if="isCopied"
            class="w-3.5 h-3.5 text-green-500"
          />
          <Copy
            v-else
            class="w-3.5 h-3.5"
          />
        </button>
      </div>
    </div>
    <div class="json-panel-content">
      <slot :expand-depth="depth">
        <JsonContent
          :data="data"
          :expand-depth="depth"
          :is-dark="isDark"
          :empty-message="emptyMessage ?? t('ui.noData')"
        />
      </slot>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed, ref } from 'vue'
import { Check, Copy, Maximize2, Minimize2 } from 'lucide-vue-next'
import { useClipboard } from '@/composables/useClipboard'
import { useI18n } from '@/i18n'
import JsonContent from './RequestDetailDrawer/JsonContent.vue'

const props = withDefaults(defineProps<{
  data: unknown
  isDark: boolean
  emptyMessage?: string
  title?: string
  maxHeight?: string
  /** Controlled expand depth; uncontrolled when omitted. */
  expandDepth?: number
  /** Controlled copied state; with `customCopy` the parent handles `copy`. */
  copied?: boolean
  customCopy?: boolean
  expandDisabled?: boolean
  copyDisabled?: boolean
}>(), {
  emptyMessage: undefined,
  title: 'JSON',
  maxHeight: '360px',
  expandDepth: undefined,
  copied: undefined,
})

const emit = defineEmits<{
  'update:expandDepth': [value: number]
  copy: []
}>()

const { t } = useI18n()
const { copyToClipboard } = useClipboard()
const localDepth = ref(0)
const localCopied = ref(false)
const depth = computed(() => props.expandDepth ?? localDepth.value)
const isCopied = computed(() => props.copied ?? localCopied.value)

function setDepth(value: number) {
  localDepth.value = value
  emit('update:expandDepth', value)
}

function copy() {
  if (props.customCopy) return emit('copy')
  if (props.data == null) return
  copyToClipboard(JSON.stringify(props.data, null, 2), false)
  localCopied.value = true
  window.setTimeout(() => { localCopied.value = false }, 2000)
}
</script>

<style scoped>
.json-content-panel {
  border: 1px solid var(--border);
  border-radius: 10px;
  overflow: hidden;
  background: hsl(var(--card));
  box-shadow: 0 1px 2px color-mix(in srgb, var(--foreground) 6%, transparent);
}

.json-panel-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 0.75rem;
  padding: 0.35rem 0.55rem 0.35rem 0.75rem;
  border-bottom: 1px solid var(--border);
  background: hsl(var(--muted) / 0.55);
}

.json-panel-title {
  font-size: 0.72rem;
  font-weight: 600;
  color: hsl(var(--muted-foreground));
  letter-spacing: 0.02em;
}

.json-panel-actions {
  display: inline-flex;
  align-items: center;
  gap: 0.15rem;
}

.json-panel-action {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 1.45rem;
  height: 1.45rem;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: hsl(var(--muted-foreground));
  cursor: pointer;
  transition: background-color 0.15s ease, color 0.15s ease;
}

.json-panel-action:hover:not(:disabled) {
  background: hsl(var(--muted));
  color: hsl(var(--foreground));
}

.json-panel-action:disabled {
  color: hsl(var(--muted-foreground) / 0.4);
  cursor: not-allowed;
}

.json-panel-content :deep(.json-viewer) {
  max-height: v-bind(maxHeight);
}

.json-panel-content :deep(.bg-muted\/30) {
  border: 0;
  border-radius: 0;
  background: transparent;
}
</style>
