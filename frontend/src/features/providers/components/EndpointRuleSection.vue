<template>
  <!-- 请求/响应规则（请求头、请求体和响应头规则） -->
  <Collapsible
    :open="draft.expanded"
    @update:open="(v: boolean) => update({ expanded: v })"
  >
    <div class="flex items-center gap-2">
      <CollapsibleTrigger
        v-if="total > 0"
        as-child
      >
        <button
          type="button"
          class="flex items-center gap-2 py-1.5 px-2 -mx-2 rounded-md hover:bg-muted/50 transition-colors"
        >
          <ChevronRight
            class="w-4 h-4 transition-transform text-muted-foreground"
            :class="{ 'rotate-90': draft.expanded }"
          />
          <span class="text-sm font-medium"> {{ t('lite.text2b7222ec') }} </span>
          <Badge
            variant="secondary"
            class="text-xs"
          >
            {{ total }} {{ t('lite.textbce2ef61') }}
          </Badge>
        </button>
      </CollapsibleTrigger>
      <span
        v-else
        class="text-sm text-muted-foreground py-1.5"
      > {{ t('lite.text2b7222ec') }} </span>
      <div class="flex-1" />
      <div class="flex items-center gap-1 shrink-0">
        <Button
          v-for="tool in toolbar"
          :key="tool.title"
          variant="ghost"
          :size="tool.label ? 'sm' : 'icon'"
          :class="tool.label ? 'h-7 text-xs px-2' : 'h-7 w-7'"
          :title="tool.title"
          :disabled="tool.disabled"
          @click="tool.run"
        >
          <component
            :is="tool.icon"
            :class="tool.label ? 'w-3 h-3 mr-1' : 'w-3.5 h-3.5'"
          />{{ tool.label }}
        </Button>
      </div>
    </div>

    <CollapsibleContent class="pt-3">
      <div
        v-if="jsonMode"
        class="space-y-2"
      >
        <Textarea
          :model-value="draft.json ?? ''"
          class="min-h-[220px] font-mono text-xs leading-relaxed"
          spellcheck="false"
          placeholder="{ &quot;header_rules&quot;: [], &quot;body_rules&quot;: [], &quot;response_header_rules&quot;: [] }"
          @update:model-value="(v) => update({ json: v, jsonDirty: true, jsonError: null })"
        />
        <div
          v-if="draft.jsonError"
          class="rounded-md border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive"
        >
          {{ draft.jsonError }}
        </div>
      </div>

      <div
        v-else
        class="space-y-2"
      >
        <div
          v-if="RULE_KINDS.some(k => counts[k] > 1)"
          class="flex items-center gap-1.5 text-xs text-muted-foreground px-2"
        >
          <GripVertical class="w-3.5 h-3.5" />
          <span> {{ t('lite.text39fe16a7') }} </span>
        </div>

        <template
          v-for="kind in RULE_KINDS"
          :key="kind"
        >
          <div
            v-if="kind === 'body' && draft.rules.body.length > 0"
            class="flex items-center gap-1 text-xs text-muted-foreground px-2"
          >
            <span><code class="bg-muted px-1 rounded">.</code> {{ t('lite.text02c56837') }} <code class="bg-muted px-1 rounded">[N]</code> {{ t('lite.text65d37a13') }} <code class="bg-muted px-1 rounded">[*]</code> {{ t('lite.text795db0ad') }} </span>
            <div class="flex-1" />
            <Popover>
              <PopoverTrigger as-child>
                <button
                  type="button"
                  class="shrink-0 h-6 w-6 inline-flex items-center justify-center rounded-md hover:bg-muted/60"
                  :title="t('lite.text6bae6191')"
                  :aria-label="t('lite.text6bae6191')"
                >
                  <HelpCircle class="w-3.5 h-3.5 text-muted-foreground/60" />
                </button>
              </PopoverTrigger>
              <PopoverContent
                side="bottom"
                align="end"
                :side-offset="6"
                class="w-80 p-3 !z-[90]"
              >
                <div class="text-xs space-y-2">
                  <div>
                    <div class="font-medium mb-0.5">
                      {{ t('lite.texte97ce3c4') }}
                    </div>
                    <div class="text-muted-foreground">
                      <code>metadata.user_id</code> {{ t('lite.texta1fb2adf') }} <br>
                      <code>messages[0].content</code> {{ t('lite.textf92b9b1e') }} <br>
                      <code>tools[*].name</code> {{ t('lite.text26df6d32') }} <br>
                      <code>tools[0-4].name</code> {{ t('lite.text9ecdd623') }} <br>
                      <code>config\.v1.key</code> {{ t('lite.text924fba0c') }}
                    </div>
                  </div>
                  <div>
                    <div class="font-medium mb-0.5">
                      {{ t('lite.textc8a9e570') }}
                    </div>
                    <div class="text-muted-foreground">
                      <code>123</code> {{ t('lite.text1edcfdbc') }} <code>"text"</code> {{ t('lite.text6eaa48e7') }} <code>true</code> {{ t('lite.texta091ff14') }} <br>
                      <code>{"k":"v"}</code> {{ t('lite.text5b0503fd') }} <code>[1,2]</code> {{ t('lite.text39f90e1e') }} <code>null</code><br>
                      <code v-pre>{{$original}}</code> {{ t('lite.texta61e90d5') }}
                    </div>
                  </div>
                  <div>
                    <div class="font-medium mb-0.5">
                      {{ t('lite.texte3ba8f5f') }}
                    </div>
                    <div class="text-muted-foreground">
                      <code>eq</code> <code>neq</code> {{ t('lite.text2065fe9c') }} <br>
                      <code>gt</code> <code>lt</code> <code>gte</code> <code>lte</code> {{ t('lite.textbd36fd15') }} <br>
                      <code>starts_with</code> <code>ends_with</code> <code>contains</code> {{ t('lite.text0a0a13a1') }} <br>
                      <code>matches</code> {{ t('lite.text3cc4ad18') }} <br>
                      <code>exists</code> <code>not_exists</code> {{ t('lite.text562ac46f') }} <br>
                      <code>in</code> {{ t('lite.texte92c4c94') }} <code>["a","b"]</code>）<br>
                      <code>type_is</code> {{ t('lite.text9a6c8766') }} <br> {{ t('lite.textb564f7a8') }} <code>$item.xxx</code> {{ t('lite.texte2328681') }} <br> {{ t('lite.text23c60f81') }} <code>请求体</code>/<code>请求头</code> {{ t('lite.textfb20e96c') }} <code>ALL</code>/<code>ANY</code> {{ t('lite.texte853272a') }}
                    </div>
                  </div>
                  <div class="text-muted-foreground">
                    {{ t('lite.textd9c8b83a') }}
                  </div>
                  <div class="text-muted-foreground">
                    {{ t('lite.textaec3c489') }} <code>请求头</code> {{ t('lite.text6c4d46d9') }}
                  </div>
                </div>
              </PopoverContent>
            </Popover>
          </div>

          <template
            v-for="(rule, index) in draft.rules[kind]"
            :key="`${kind}-${index}`"
          >
            <div
              class="flex items-center gap-1.5 px-2 py-1.5 rounded-md border-l-4 bg-muted/30"
              :class="[
                SECTIONS[kind].border,
                !rule.enabled && SECTIONS[kind].disabled,
                isDrag(kind, index, 'from') && SECTIONS[kind].dragging,
                isDrag(kind, index, 'over') && SECTIONS[kind].dragOver,
              ]"
              @dragover.prevent="dragOver(kind, index, index)"
              @dragleave="isDrag(kind, index, 'over') && dragOver(kind, index, null)"
              @drop.prevent="dropRule(kind, index)"
            >
              <button
                type="button"
                class="h-7 w-6 shrink-0 inline-flex items-center justify-center rounded-sm text-muted-foreground/60 hover:text-muted-foreground hover:bg-muted cursor-grab active:cursor-grabbing"
                :title="t('lite.text344bb448')"
                draggable="true"
                @dragstart="(e: DragEvent) => startDrag(kind, index, e)"
                @dragend="drag = null"
              >
                <GripVertical class="w-3.5 h-3.5" />
              </button>
              <span
                class="text-[10px] font-semibold shrink-0"
                :class="SECTIONS[kind].badge"
                :title="t(SECTIONS[kind].label)"
              >{{ SECTIONS[kind].letter }}</span>
              <Switch
                :model-value="rule.enabled"
                class="shrink-0 scale-75 origin-center"
                :title="`${rule.enabled ? '已启用，点击禁用' : '已禁用，点击启用'}这条${SECTIONS[kind].noun}规则`"
                @update:model-value="(v: boolean) => patchRule(rule, { enabled: v })"
              />
              <Select
                :model-value="rule.action"
                @update:model-value="(v: string) => setAction(kind, index, v as RuleAction)"
              >
                <SelectTrigger class="w-[88px] h-7 text-xs shrink-0">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent class="max-h-[var(--radix-select-content-available-height)] min-w-[var(--radix-select-trigger-width)]">
                  <SelectItem
                    v-for="action in ACTIONS[kind]"
                    :key="action"
                    :value="action"
                  >
                    {{ t(ACTION_LABELS[action]) }}
                  </SelectItem>
                </SelectContent>
              </Select>
              <Button
                variant="ghost"
                size="icon"
                class="h-7 w-7 shrink-0"
                :class="rule.condition ? 'text-primary' : ''"
                :title="t('lite.text87d624be')"
                @click="patchRule(rule, { condition: rule.condition ? null : conditionLeaf() })"
              >
                <Filter class="w-3 h-3" />
              </Button>

              <template
                v-for="cell in rowCells(kind, rule.action)"
                :key="cell.field"
              >
                <span
                  v-if="cell.before"
                  class="text-muted-foreground text-xs"
                >{{ cell.before }}</span>
                <Input
                  :model-value="rule[cell.field]"
                  :placeholder="cell.placeholder"
                  :title="cell.title"
                  size="sm"
                  class="h-7 text-xs"
                  :class="cell.class ?? 'flex-1 min-w-0'"
                  @update:model-value="(v) => setRuleField(rule, cell.field, v)"
                />
              </template>
              <CheckCircle
                v-if="kind === 'body' && (hasJsonValue(rule) || rule.action === 'regex_replace')"
                class="w-4 h-4 shrink-0"
                :class="CHECK_CLASS[String(ruleValueCheck(rule).ok)]"
                :title="ruleValueCheck(rule).tip"
              />

              <Button
                variant="ghost"
                size="icon"
                class="h-7 w-7 shrink-0"
                @click="removeRule(kind, index)"
              >
                <X class="w-3 h-3" />
              </Button>
            </div>
            <EndpointConditionEditor
              v-if="rule.condition"
              :model-value="rule.condition"
              :path-hint="conditionHint(kind, rule.path)"
              removable
              @update:model-value="(c) => patchRule(rule, { condition: c })"
              @remove="patchRule(rule, { condition: null })"
            />
          </template>
        </template>
      </div>
    </CollapsibleContent>
  </Collapsible>
</template>

<script setup lang="ts">
import { computed, ref, type Component } from 'vue'
import {
  Badge, Button, Collapsible, CollapsibleContent, CollapsibleTrigger, Input,
  Popover, PopoverContent, PopoverTrigger, Select, SelectContent, SelectItem,
  SelectTrigger, SelectValue, Switch, Textarea,
} from '@/components/ui'
import { AlignLeft, CheckCircle, ChevronRight, Code2, Eye, Filter, GripVertical, HelpCircle, Plus, Save, X } from 'lucide-vue-next'
import { useI18n, type MessageKey } from '@/i18n'
import { useToast } from '@/composables/useToast'
import type { ProviderEndpoint } from '@/api/endpoints'
import EndpointConditionEditor from './EndpointConditionEditor.vue'
import {
  ACTIONS, RULE_KINDS, applyJson, conditionLeaf, emptyRule, formatJson, hasJsonValue, isRuleEffective, refreshJson,
  ruleValueCheck, rulePanelChanged, setRuleField,
  type EditableRule, type EndpointDraft, type RuleAction, type RuleField, type RuleKind,
} from './endpoint-rules'

const props = defineProps<{ endpoint: ProviderEndpoint; saving: boolean }>()
const emit = defineEmits<{ reveal: []; save: [] }>()
/** Per-endpoint draft owned by EndpointFormDialog and edited in place here. */
const draft = defineModel<EndpointDraft>('draft', { required: true })
const { t } = useI18n()
const { error: showError } = useToast()

const ACTION_LABELS: Record<RuleAction, MessageKey> = {
  set: 'lite.text24cde9aa', drop: 'lite.text3755f56f', rename: 'lite.text1cd80fd7',
  append: 'lite.textaec344de', insert: 'lite.text022bf328', regex_replace: 'lite.text6c26a9bb',
}
const ADD_ORDER: RuleKind[] = ['header', 'body', 'response']
const SECTIONS: Record<RuleKind, {
  label: MessageKey; addTitle: MessageKey; letter: string; noun: string
  badge: string; border: string; disabled: string; dragging: string; dragOver: string
}> = {
  header: { label: 'lite.text7cabf2e2', addTitle: 'lite.text5a98215e', letter: 'H', noun: '请求头', badge: 'text-primary', border: 'border-primary/60', disabled: 'opacity-60 border-primary/25 bg-muted/20', dragging: 'opacity-60 border-primary bg-primary/5', dragOver: 'ring-1 ring-primary/40 bg-primary/10' },
  response: { label: 'lite.textd68c8cad', addTitle: 'lite.textc9e1e974', letter: 'R', noun: '响应头', badge: 'text-sky-600 dark:text-sky-400', border: 'border-sky-500/60', disabled: 'opacity-60 border-sky-500/25 bg-muted/20', dragging: 'opacity-60 border-sky-500 bg-sky-500/5', dragOver: 'ring-1 ring-sky-500/40 bg-sky-500/10' },
  body: { label: 'lite.texta526db39', addTitle: 'lite.text5baf6ca9', letter: 'B', noun: '请求体', badge: 'text-muted-foreground', border: 'border-muted-foreground/40', disabled: 'opacity-60 border-muted-foreground/25 bg-muted/20', dragging: 'opacity-60 border-muted-foreground/70 bg-muted/50', dragOver: 'ring-1 ring-muted-foreground/40 bg-muted/40' },
}
const CHECK_CLASS: Record<string, string> = { true: 'text-green-600', false: 'text-destructive', null: 'text-muted-foreground/40' }

interface Cell { field: RuleField; placeholder: string; before?: string; class?: string; title?: string }

/** Input cells of a rule row, in display order. */
function rowCells(kind: RuleKind, action: RuleAction): Cell[] {
  const cell = (field: RuleField, placeholder: string, extra: Partial<Cell> = {}): Cell => ({ field, placeholder, ...extra })
  const [w2, w3] = ['flex-[2] min-w-0', 'flex-[3] min-w-0']
  if (action === 'rename') {
    const [from, to]: MessageKey[] = kind === 'body' ? ['lite.text3c234a4b', 'lite.text07116f5f'] : ['lite.text3837a0be', 'lite.text87e3be69']
    return [cell('from', t(from)), cell('to', t(to), { before: '→' })]
  }
  if (kind !== 'body') {
    const response = kind === 'response'
    if (action === 'drop') return [cell('path', t(response ? 'lite.text1e34282a' : 'lite.text20d28699'))]
    return [cell('path', t(response ? 'lite.text1d752f15' : 'lite.text1be7ae4f')), cell('value', t('lite.text321b9558'), { before: '=' })]
  }
  switch (action) {
    case 'set': return [cell('path', t('lite.textaa1cf96f')), cell('value', '123 / "text" / {{$original}}', { before: '=' })]
    case 'append': return [cell('path', t('lite.text5ede7c4c'), { class: w2 }), cell('value', t('lite.textbe47fc86'), { before: '+=', class: w3 })]
    case 'insert': return [
      cell('path', t('lite.text5ede7c4c'), { class: w2 }),
      cell('index', t('lite.text88c34452'), { class: 'w-14 shrink-0', title: t('lite.text6b17b501') }),
      cell('value', t('lite.textbe47fc86'), { class: w3 }),
    ]
    case 'regex_replace': return [
      cell('path', t('lite.texta53410a0'), { class: w2 }),
      cell('pattern', t('lite.textfd769f85'), { class: `${w2} font-mono` }),
      cell('replacement', t('lite.text301a4745'), { before: '→', class: w2 }),
      cell('flags', 'ims', { class: 'w-12 shrink-0 font-mono', title: t('lite.textaf3a0ed1') }),
      cell('count', t('lite.text778fc8f9'), { class: 'w-14 shrink-0', title: t('lite.text35bf634d') }),
    ]
    default: return [cell('path', t('lite.text0ae8da65'))]
  }
}

function conditionHint(kind: RuleKind, path: string): string {
  if (kind === 'header') return t('lite.text3b2bfc8e')
  if (kind === 'response') return t('lite.text2a91533c')
  return path.includes('[*]') || /\[\d+-\d+\]/.test(path) ? t('providers.migration.itemFieldb22c65') : t('ui.fieldPath')
}

const counts = computed(() => Object.fromEntries(RULE_KINDS.map(k => [k, draft.value.rules[k].filter(isRuleEffective).length])) as Record<RuleKind, number>)
const total = computed(() => RULE_KINDS.reduce((sum, k) => sum + counts.value[k], 0))
const jsonMode = computed(() => draft.value.json !== null)
const toolbar = computed(() => [
  total.value > 0 && { icon: Eye, label: t('ui.revealValues'), title: t('ui.viewTheOriginalValuesOfSavedRules'), run: () => emit('reveal') },
  rulePanelChanged(draft.value, props.endpoint) && { icon: Save, label: '', title: t('lite.textf5d41261'), disabled: props.saving, run: () => emit('save') },
  { icon: Code2, label: jsonMode.value ? '表单' : 'JSON', title: jsonMode.value ? '切回表单视图' : '切到 JSON 视图', run: toggleJson },
  ...(jsonMode.value
    ? [{ icon: AlignLeft, label: t('lite.text7cc2d4ca'), title: t('lite.textd71193da'), run: () => formatJson(draft.value) }]
    : ADD_ORDER.map(kind => ({ icon: Plus, label: t(SECTIONS[kind].label), title: t(SECTIONS[kind].addTitle), run: () => addRule(kind) }))),
].filter(tool => !!tool) as Array<{ icon: Component; label: string; title: string; disabled?: boolean; run: () => void }>)

const update = (patch: Partial<EndpointDraft>) => Object.assign(draft.value, patch)
const patchRule = (rule: EditableRule, patch: Partial<EditableRule>) => Object.assign(rule, patch)

function addRule(kind: RuleKind) {
  draft.value.rules[kind].push(emptyRule())
  update({ expanded: true })
}
function removeRule(kind: RuleKind, index: number) {
  draft.value.rules[kind].splice(index, 1)
  drag.value = null
}
function setAction(kind: RuleKind, index: number, action: RuleAction) {
  const { enabled, condition } = draft.value.rules[kind][index]
  draft.value.rules[kind][index] = emptyRule(action, { enabled, condition })
}

function toggleJson() {
  if (!jsonMode.value) {
    refreshJson(draft.value)
    update({ expanded: true })
    return
  }
  if (draft.value.jsonDirty) {
    const error = applyJson(draft.value)
    if (error) return showError(error)
  }
  update({ json: null })
}

const drag = ref<{ kind: RuleKind; from: number; over: number | null } | null>(null)
const isDrag = (kind: RuleKind, index: number, at: 'from' | 'over') => drag.value?.kind === kind && drag.value[at] === index

function dragOver(kind: RuleKind, index: number, over: number | null) {
  if (drag.value?.kind === kind && drag.value.from !== index) drag.value.over = over
}

function startDrag(kind: RuleKind, index: number, event: DragEvent) {
  drag.value = { kind, from: index, over: null }
  event.dataTransfer?.setData('text/plain', `${kind}:${index}`)
  if (event.dataTransfer) event.dataTransfer.effectAllowed = 'move'
}

function dropRule(kind: RuleKind, target: number) {
  const from = drag.value?.kind === kind ? drag.value.from : null
  drag.value = null
  if (from === null || from === target) return
  const rules = draft.value.rules[kind]
  rules.splice(target, 0, ...rules.splice(from, 1))
}
</script>
