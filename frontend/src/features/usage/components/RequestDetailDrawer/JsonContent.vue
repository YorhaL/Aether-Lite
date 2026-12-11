<template>
  <div>
    <div
      v-if="isEmpty"
      class="text-sm text-muted-foreground"
    >
      {{ emptyMessage }}
    </div>
    <Card
      v-else
      class="bg-muted/30 overflow-hidden"
    >
      <VirtualBodyContent
        :key="viewRevision"
        ref="viewer"
        class="json-viewer"
        :class="{ 'theme-dark': isDark }"
        :load-chunk="loadChunk"
        @load-error="emit('load-error', $event)"
      >
        <template #default="{ chunk, index }">
          <div
            v-if="chunk.parseError && index === 0"
            class="flex items-start gap-2 p-3 bg-amber-50 dark:bg-amber-900/20 border-b border-amber-200 dark:border-amber-800"
          >
            <span class="text-amber-600 dark:text-amber-400 text-sm font-medium">{{ t('ui.warningFailedToParseResponse') }}</span>
            <span class="text-xs text-amber-700 dark:text-amber-300">{{ chunk.parseError }}</span>
          </div>
          <div
            v-if="chunk.text !== undefined"
            class="px-4"
            :class="{ 'pt-4': index === 0, 'pb-4': !chunk.hasNext }"
          >
            <pre class="text-xs font-mono whitespace-pre-wrap break-all">{{ chunk.text }}</pre>
          </div>
          <template v-else>
            <div
              v-for="line in chunk.lines"
              :key="line.id"
              class="json-line"
              :data-json-line="line.lineNumber"
            >
              <div class="line-number-area">
                <button
                  v-if="line.canFold"
                  class="fold-button"
                  type="button"
                  :aria-label="line.collapsed ? t('ui.expandNode') : t('ui.collapseNode')"
                  :aria-expanded="!line.collapsed"
                  @click="toggleFold(line, index)"
                >
                  <component
                    :is="line.collapsed ? ChevronRight : ChevronDown"
                    class="fold-icon"
                  />
                </button>
                <span class="line-number">{{ line.continuation ? '' : line.lineNumber }}</span>
              </div>
              <div class="line-content-area">
                <span
                  class="shrink-0"
                  :style="{ width: `${line.indent * 16}px` }"
                />
                <span
                  class="line-content"
                  :class="{ 'clickable-collapsed': line.canFold && line.collapsed }"
                  @click="line.canFold && line.collapsed && toggleFold(line, index)"
                ><span
                  v-for="(token, tokenIndex) in line.tokens"
                  :key="tokenIndex"
                  :class="`token-${token.type}`"
                >{{ token.text }}</span></span>
              </div>
            </div>
          </template>
        </template>
      </VirtualBodyContent>
    </Card>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ChevronDown, ChevronRight } from 'lucide-vue-next'
import Card from '@/components/ui/card.vue'
import { useI18n } from '@/i18n'
import VirtualBodyContent from './VirtualBodyContent.vue'
import { createJsonPager, JSON_SCROLL_CHUNK_SIZE, type BodyJsonPage, type JsonDisplayLine } from '../../utils/json-viewer'
import type { BodyDocument } from '../../utils/body-document'

const props = defineProps<{
  data: unknown
  /** Worker-backed body; when set, `data` is ignored. */
  bodyDocument?: BodyDocument | null
  viewMode?: 'formatted' | 'raw' | 'compare'
  expandDepth: number
  isDark: boolean
  emptyMessage: string
}>()

const emit = defineEmits<{ 'load-error': [error: unknown] }>()

const { t } = useI18n()
const viewer = ref<{ refresh: (index: number, resetTail?: boolean) => void } | null>(null)
const viewRevision = ref(0)
const foldOverrides = ref(new Map<string, boolean>())
let localPager: ReturnType<typeof createJsonPager> | undefined

const isEmpty = computed(() => {
  const data = props.data
  if (props.bodyDocument || (data != null && typeof data !== 'object')) return false
  return data == null || (Array.isArray(data) ? data.length === 0 : Object.keys(data).length === 0)
})

function loadChunk(page: number): BodyJsonPage | Promise<BodyJsonPage> {
  const options = { page, pageSize: JSON_SCROLL_CHUNK_SIZE, expandDepth: props.expandDepth, foldOverrides: new Map(foldOverrides.value) }
  if (props.bodyDocument) return props.bodyDocument.json(options)
  localPager ??= createJsonPager(props.data)
  return localPager(options)
}

function toggleFold(line: JsonDisplayLine, index: number) {
  foldOverrides.value = new Map(foldOverrides.value).set(line.id, !line.collapsed)
  viewer.value?.refresh(index, true)
}

watch([() => props.data, () => props.bodyDocument, () => props.expandDepth], () => {
  viewRevision.value += 1
  localPager = undefined
  foldOverrides.value = new Map()
})
</script>

<style scoped>
.json-viewer {
  --json-key: #0451a5;
  --json-string: #a31515;
  --json-number: #098658;
  --json-literal: #0000ff;
  --json-punctuation: #000000;
  max-height: 500px;
  overflow: auto;
  font-family: ui-monospace, SFMono-Regular, "SF Mono", Menlo, Consolas, monospace;
  font-size: 13px;
  line-height: 20px;
}

.json-viewer.theme-dark {
  --json-key: #9cdcfe;
  --json-string: #ce9178;
  --json-number: #b5cea8;
  --json-literal: #569cd6;
  --json-punctuation: #d4d4d4;
}

.json-line {
  display: flex;
  min-height: 20px;
}

.json-line:hover {
  background: hsl(var(--muted) / 0.4);
}

.line-number-area {
  flex-shrink: 0;
  width: 48px;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  padding-right: 8px;
  background: hsl(var(--muted) / 0.2);
  border-right: 1px solid hsl(var(--border));
  user-select: none;
}

.theme-dark .line-number-area {
  background: hsl(var(--muted) / 0.3);
}

.fold-button {
  width: 16px;
  height: 16px;
  display: flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  color: hsl(var(--muted-foreground) / 0.6);
  margin-right: 2px;
  border-radius: 2px;
}

.fold-button:hover {
  color: hsl(var(--foreground));
  background: hsl(var(--muted) / 0.8);
}

.fold-icon {
  width: 14px;
  height: 14px;
}

.line-number {
  color: hsl(var(--muted-foreground) / 0.5);
  min-width: 20px;
  text-align: right;
}

.line-content-area {
  flex: 1;
  display: flex;
  padding: 0 12px;
}

.line-content {
  white-space: pre-wrap;
  word-break: break-all;
}

.clickable-collapsed {
  cursor: pointer;
}

.clickable-collapsed:hover .token-ellipsis {
  background: hsl(var(--primary) / 0.2);
  border-radius: 2px;
}

.token-key, .token-ellipsis { color: var(--json-key); }
.token-string { color: var(--json-string); }
.token-number { color: var(--json-number); }
.token-boolean, .token-null { color: var(--json-literal); }
.token-bracket, .token-punctuation { color: var(--json-punctuation); }
.token-ellipsis { padding: 0 2px; }

.token-info {
  color: hsl(var(--muted-foreground));
  font-style: italic;
  margin-left: 8px;
  font-size: 12px;
}
</style>
