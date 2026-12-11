<template>
  <div>
    <div
      v-if="!bodyDocument"
      class="text-sm text-muted-foreground"
    >
      {{ emptyMessage }}
    </div>
    <VirtualBodyContent
      v-else
      :key="viewRevision"
      ref="viewer"
      :load-chunk="loadChunk"
      @load-error="emit('load-error', $event)"
    >
      <template #default="{ chunk, index }">
        <div class="flex flex-col gap-2 p-2">
          <div
            v-if="chunk.result.error"
            class="flex items-center gap-2 p-3 bg-destructive/10 border border-destructive/20 rounded-lg text-destructive text-sm"
          >
            <AlertCircle class="w-4 h-4 shrink-0" />
            <span>{{ chunk.result.error }}</span>
          </div>
          <div
            v-else-if="chunk.result.messages.length === 0"
            class="text-sm text-muted-foreground"
          >
            {{ emptyMessage }}
          </div>
          <div
            v-for="(message, messageIndex) in chunk.result.error ? [] : chunk.result.messages"
            :key="messageIndex"
            class="rounded-lg overflow-hidden"
            :class="roleStyle(message.role).box"
          >
            <div
              class="flex items-center gap-2 px-3 py-2 text-xs font-medium"
              :class="roleStyle(message.role).header"
            >
              <component
                :is="roleStyle(message.role).icon"
                class="w-4 h-4"
              />
              <span>{{ message.roleLabel }}</span>
              <Badge
                v-for="badge in message.badges"
                :key="badge.label"
                :variant="badge.variant"
              >
                {{ badge.label }}
              </Badge>
            </div>
            <div class="flex flex-col gap-2 px-3 pb-3 text-sm leading-relaxed">
              <template
                v-for="(block, blockIndex) in message.content"
                :key="blockIndex"
              >
                <pre
                  v-if="block.type === 'text'"
                  class="m-0 text-sm leading-relaxed whitespace-pre-wrap break-words"
                >{{ block.content }}</pre>
                <details
                  v-else-if="block.type === 'thinking'"
                  class="group cursor-pointer bg-muted/30 rounded-lg px-3 py-2"
                >
                  <summary class="flex items-center gap-2 list-none select-none [&::-webkit-details-marker]:hidden">
                    <ChevronRight class="w-4 h-4 text-muted-foreground transition-transform duration-200 group-open:rotate-90" />
                    <span class="text-xs text-muted-foreground">{{ block.title }}</span>
                  </summary>
                  <pre class="mt-2 p-3 bg-muted/50 rounded-lg font-mono text-xs max-h-[300px] overflow-auto whitespace-pre-wrap break-words">{{ block.content }}</pre>
                </details>
                <div
                  v-else-if="block.type === 'image'"
                  class="bg-muted/30 p-3 rounded-lg"
                >
                  <img
                    v-if="block.src"
                    :src="block.src"
                    :alt="block.alt || t('ui.image')"
                    class="max-w-full max-h-[400px] rounded-lg"
                  >
                  <div
                    v-else
                    class="flex items-center gap-2 text-muted-foreground text-xs"
                  >
                    <ImageIcon class="w-4 h-4" />
                    <span>{{ block.mimeType || block.alt || t('ui.image') }}</span>
                  </div>
                </div>
                <div
                  v-else
                  class="rounded-lg overflow-hidden"
                  :class="block.type === 'tool_result' && block.isError ? 'bg-destructive/10 border border-destructive/20' : 'bg-muted/30'"
                >
                  <div class="flex items-center gap-2 px-3 py-2 text-xs font-medium text-muted-foreground">
                    <template v-if="block.type === 'tool_use'">
                      <Wrench class="w-4 h-4" />
                      <span>{{ block.toolName }}</span>
                      <span
                        v-if="block.toolId"
                        class="font-mono text-xs opacity-60"
                      >{{ block.toolId }}</span>
                    </template>
                    <template v-else>
                      <FileText class="w-4 h-4" />
                      <span>{{ t('ui.toolResult') }}</span>
                      <Badge
                        v-if="block.isError"
                        variant="destructive"
                      >
                        {{ t('ui.error') }}
                      </Badge>
                    </template>
                  </div>
                  <pre class="m-0 p-3 bg-muted/50 font-mono text-xs max-h-[200px] overflow-y-auto whitespace-pre-wrap break-words">{{ block.type === 'tool_use' ? block.input : block.content }}</pre>
                </div>
              </template>
            </div>
          </div>
          <div
            v-if="chunk.result.isStream && !chunk.hasNext"
            class="flex items-center gap-1.5 px-3 py-2 text-xs text-muted-foreground bg-muted/30 rounded-lg w-fit"
          >
            <Zap class="w-4 h-4" />
            <span>{{ t('ui.streamingResponse') }}</span>
          </div>
        </div>
        <div
          v-if="chunk.truncated"
          class="px-3 py-2 text-xs text-muted-foreground"
        >
          {{ t('ui.longContentIsShownAsAPreviewCopyingStillIncludes') }} <button
            v-if="previewLimit(index) < MAX_PREVIEW"
            type="button"
            class="text-primary hover:underline"
            @click="showMore(index)"
          >
            {{ t('ui.showMore') }}
          </button>
        </div>
      </template>
    </VirtualBodyContent>
  </div>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue'
import { AlertCircle, Bot, ChevronRight, FileText, Image as ImageIcon, Settings, User, Wrench, Zap } from 'lucide-vue-next'
import Badge from '@/components/ui/badge.vue'
import { useI18n } from '@/i18n'
import VirtualBodyContent from './VirtualBodyContent.vue'
import type { BodyDocument } from '../../utils/body-document'
import type { BodyConversationPage } from '../../utils/body-document-protocol'

const props = defineProps<{
  bodyDocument: BodyDocument | null
  kind: 'request' | 'response'
  apiFormat?: string
  emptyMessage: string
}>()
const emit = defineEmits<{ 'load-error': [error: unknown] }>()

const PREVIEW_STEP = 64_000
const MAX_PREVIEW = 1_024_000
const ROLE_STYLES = {
  user: { box: 'bg-primary/[0.08] border border-primary/20', header: 'text-primary', icon: User },
  assistant: { box: 'bg-muted/50 border border-border', header: 'text-foreground', icon: Bot },
  system: { box: 'bg-muted/30 border border-dashed border-border', header: 'text-muted-foreground', icon: Settings },
  tool: { box: 'bg-muted/30 border border-border', header: 'text-muted-foreground', icon: Wrench },
}
const roleStyle = (role: string) => ROLE_STYLES[role as keyof typeof ROLE_STYLES] ?? { ...ROLE_STYLES.tool, header: 'text-foreground', icon: User }

const { t } = useI18n()
const viewer = ref<{ refresh: (index: number) => void } | null>(null)
const viewRevision = ref(0)
const previewLimits = ref<Record<number, number>>({})
const previewLimit = (index: number) => previewLimits.value[index] ?? PREVIEW_STEP

function loadChunk(page: number): Promise<BodyConversationPage> {
  if (!props.bodyDocument) return Promise.resolve({ result: { messages: [] }, hasNext: false, truncated: false })
  return props.bodyDocument.conversation({ kind: props.kind, apiFormat: props.apiFormat, page, previewLimit: previewLimit(page) })
}

function showMore(index: number) {
  previewLimits.value = { ...previewLimits.value, [index]: previewLimit(index) + PREVIEW_STEP }
  viewer.value?.refresh(index)
}

watch([() => props.bodyDocument, () => props.kind, () => props.apiFormat], () => {
  viewRevision.value += 1
  previewLimits.value = {}
})
</script>
