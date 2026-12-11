<template>
  <div :class="compact ? 'flex-1 min-w-0 space-y-0.5' : 'space-y-0.5 max-w-[190px] 2xl:max-w-[240px]'">
    <div class="flex items-center gap-1.5 min-w-0">
      <span
        class="truncate font-medium text-foreground"
        :class="{ 'text-sm': !compact }"
        :title="provider.name"
      >{{ provider.name }}</span>
      <a
        v-if="website"
        :href="website"
        target="_blank"
        rel="noopener noreferrer"
        class="text-muted-foreground hover:text-primary transition-colors shrink-0"
        :title="website"
        @click.stop
      >
        <ExternalLink class="w-3.5 h-3.5" />
      </a>
      <slot />
    </div>
    <div
      v-if="editing"
      data-desc-editor
      class="flex items-center gap-1"
      :class="compact ? 'max-w-[180px]' : 'max-w-[220px]'"
      @click.stop
    >
      <input
        ref="input"
        v-model="draft"
        class="flex-1 min-w-0 text-xs px-1.5 py-0.5 rounded border border-border bg-background text-foreground focus:outline-none focus:ring-1 focus:ring-primary/50"
        :placeholder="t('ui.enterNotes')"
        @keydown.enter.prevent="emit('save', draft)"
        @keydown.esc="emit('cancel')"
      >
      <button
        v-for="action in [
          { title: t('ui.save'), icon: Check, class: 'text-primary', run: () => emit('save', draft) },
          { title: t('common.cancel'), icon: X, class: 'text-muted-foreground', run: () => emit('cancel') },
        ]"
        :key="action.title"
        class="shrink-0 p-0.5 rounded hover:bg-muted"
        :class="action.class"
        :title="action.title"
        @click="action.run"
      >
        <component
          :is="action.icon"
          class="w-3.5 h-3.5"
        />
      </button>
    </div>
    <span
      v-else
      class="text-xs text-muted-foreground cursor-pointer hover:text-foreground/70 transition-colors"
      :class="provider.description && ['truncate block group/desc', compact ? 'max-w-[120px]' : 'max-w-[200px]']"
      :title="provider.description || undefined"
      @click.stop="emit('startEdit')"
    >
      <template v-if="provider.description">
        {{ provider.description }} <Pencil class="w-3 h-3 inline-block opacity-0 group-hover/desc:opacity-50 transition-opacity" />
      </template>
      <template v-else>{{ t('ui.addNotes') }}</template>
    </span>
  </div>
</template>

<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { Check, ExternalLink, Pencil, X } from 'lucide-vue-next'
import type { ProviderWithEndpointsSummary } from '@/api/endpoints'
import { useI18n } from '@/i18n'
import { safeExternalWebUrl } from '@/utils/navigationSecurity'

const props = defineProps<{ provider: ProviderWithEndpointsSummary; editing: boolean; compact?: boolean }>()
const emit = defineEmits<{ startEdit: []; save: [value: string]; cancel: [] }>()
const { t } = useI18n()
const draft = ref('')
const input = ref<HTMLInputElement | null>(null)
const website = computed(() => safeExternalWebUrl(props.provider.website))

watch(() => props.editing, async (editing) => {
  if (!editing) return
  draft.value = props.provider.description || ''
  await nextTick()
  input.value?.focus()
}, { immediate: true })
</script>
