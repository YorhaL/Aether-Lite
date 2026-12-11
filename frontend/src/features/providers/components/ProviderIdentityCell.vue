<template>
  <div :class="containerClass">
    <div class="flex items-center gap-1.5 min-w-0">
      <span
        :class="nameClass"
        :title="provider.name"
      >{{ provider.name }}</span>
      <a
        v-if="safeProviderWebsite"
        :href="safeProviderWebsite"
        target="_blank"
        rel="noopener noreferrer"
        class="text-muted-foreground hover:text-primary transition-colors shrink-0"
        :title="safeProviderWebsite"
        @click.stop
      >
        <ExternalLink class="w-3.5 h-3.5" />
      </a>
      <slot name="after-name" />
    </div>
    <div
      v-if="editing"
      data-desc-editor
      class="flex items-center gap-1"
      :class="editorMaxWidthClass"
      @click.stop
    >
      <input
        v-model="localDescriptionValue"
        v-auto-focus
        class="flex-1 min-w-0 text-xs px-1.5 py-0.5 rounded border border-border bg-background text-foreground focus:outline-none focus:ring-1 focus:ring-primary/50"
        :placeholder="t('ui.enterNotes')"
        @keydown="handleKeydown"
      >
      <button
        class="shrink-0 p-0.5 rounded hover:bg-muted text-primary"
        :title="t('ui.save')"
        @click="handleSave"
      >
        <Check class="w-3.5 h-3.5" />
      </button>
      <button
        class="shrink-0 p-0.5 rounded hover:bg-muted text-muted-foreground"
        :title="t('common.cancel')"
        @click="handleCancel"
      >
        <X class="w-3.5 h-3.5" />
      </button>
    </div>
    <span
      v-else-if="provider.description"
      class="text-xs text-muted-foreground truncate block group/desc cursor-pointer hover:text-foreground/70 transition-colors"
      :class="descMaxWidthClass"
      :title="provider.description"
      @click="handleStartEdit"
    >{{ provider.description }} <Pencil class="w-3 h-3 inline-block opacity-0 group-hover/desc:opacity-50 transition-opacity" /></span>
    <span
      v-else
      class="text-xs text-muted-foreground cursor-pointer hover:text-foreground/70 transition-colors"
      @click="handleStartEdit"
    >{{ t('ui.addNotes') }}</span>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Check, ExternalLink, Pencil, X } from 'lucide-vue-next'
import type { ProviderWithEndpointsSummary } from '@/api/endpoints'
import { useI18n } from '@/i18n'
import { safeExternalWebUrl } from '@/utils/navigationSecurity'

const props = withDefaults(defineProps<{
  provider: ProviderWithEndpointsSummary
  editing: boolean
  compact?: boolean
}>(), {
  compact: false,
})

const emit = defineEmits<{
  startEdit: [event: Event]
  save: [event: Event, value: string]
  cancel: [event?: Event]
}>()

const { t } = useI18n()
const vAutoFocus = { mounted: (el: HTMLElement) => el.focus() }
const localDescriptionValue = ref('')

const safeProviderWebsite = computed(() => safeExternalWebUrl(props.provider.website))
const containerClass = computed(() => (props.compact ? 'flex-1 min-w-0 space-y-0.5' : 'space-y-0.5 max-w-[190px] 2xl:max-w-[240px]'))
const nameClass = computed(() => (props.compact ? 'font-medium text-foreground truncate' : 'truncate text-sm font-medium text-foreground'))
const editorMaxWidthClass = computed(() => (props.compact ? 'max-w-[180px]' : 'max-w-[220px]'))
const descMaxWidthClass = computed(() => (props.compact ? 'max-w-[120px]' : 'max-w-[200px]'))

watch(() => props.editing, (isEditing) => {
  if (isEditing) localDescriptionValue.value = props.provider.description || ''
})

function handleStartEdit(event: Event) {
  event.stopPropagation()
  emit('startEdit', event)
}

function handleSave(event: Event) {
  event.stopPropagation()
  emit('save', event, localDescriptionValue.value)
}

function handleCancel(event?: Event) {
  event?.stopPropagation()
  emit('cancel', event)
}

function handleKeydown(event: KeyboardEvent) {
  if (event.key === 'Enter') {
    event.preventDefault()
    handleSave(event)
  } else if (event.key === 'Escape') {
    handleCancel(event)
  }
}
</script>
