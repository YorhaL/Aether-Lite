<template>
  <section
    class="min-w-0 space-y-4"
    data-testid="routing-failover-policy"
  >
    <h3 class="text-sm font-medium">
      {{ t('ui.failoverRules') }}
    </h3>
    <div class="grid min-w-0 grid-cols-2 gap-3">
      <label
        v-for="limit in limits"
        :key="limit.field"
        class="min-w-0 space-y-1.5 text-xs"
      >
        <span>{{ limit.title }}</span>
        <Input
          :model-value="modelValue[limit.field]"
          :disabled="disabled"
          type="number"
          min="0"
          step="1"
          :aria-label="limit.label"
          @update:model-value="!disabled && emit('update:modelValue', { ...modelValue, [limit.field]: Number($event) })"
        />
      </label>
      <slot name="limits-extra" />
    </div>
    <div
      v-for="section in sections"
      :key="section.key"
      class="space-y-3"
    >
      <div class="flex flex-wrap items-start justify-between gap-3">
        <h4 class="min-w-0 text-sm font-medium">
          {{ section.title }}
        </h4>
        <div class="flex shrink-0 items-center gap-1">
          <Button
            v-for="action in sectionActions(section)"
            :key="action.text"
            type="button"
            variant="ghost"
            size="sm"
            class="h-7 px-2 text-xs"
            :disabled="disabled || action.disabled"
            :title="action.label"
            :aria-label="action.label"
            @click="action.run"
          >
            <component
              :is="action.icon"
              class="mr-1 h-3 w-3"
            />{{ action.text }}
          </Button>
        </div>
      </div>
      <div
        v-if="json[section.key]"
        class="space-y-2"
      >
        <Textarea
          :model-value="json[section.key]!.draft"
          class="min-h-[160px] font-mono text-xs leading-relaxed"
          :disabled="disabled"
          :aria-label="`${section.title} JSON`"
          spellcheck="false"
          :placeholder="section.placeholder"
          @update:model-value="!disabled && Object.assign(json[section.key]!, { draft: String($event), dirty: true, error: null })"
        />
        <div
          v-if="json[section.key]!.error"
          role="alert"
          class="rounded-md border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive"
        >
          {{ json[section.key]!.error }}
        </div>
        <p class="text-xs text-muted-foreground">
          {{ t('ui.managesOnly') }}{{ section.title }}{{ t('ui.jsonMustBeAnArrayAnd') }}<code class="rounded bg-muted px-1">pattern</code>{{ " " + (section.success ? t('ui.isRequired') : t('ui.orStatusCodesMustBeProvided')) }}
        </p>
      </div>
      <template v-else>
        <p
          v-if="modelValue.failover_rules[section.key].length === 0"
          class="rounded-md border border-dashed p-3 text-xs text-muted-foreground"
        >
          {{ t('ui.noRules') }}
        </p>
        <div
          v-for="(rule, index) in modelValue.failover_rules[section.key]"
          :key="index"
          class="grid min-w-0 grid-cols-[minmax(0,1fr)_2rem] items-start gap-2"
        >
          <Input
            v-if="!section.success"
            :model-value="statusDrafts[index] ?? rule.status_codes.join(', ')"
            :disabled="disabled"
            size="sm"
            class="col-span-2 w-full min-w-0 font-mono text-xs"
            :aria-label="t('ui.stopRuleValueStatusCodes', { value: index + 1 })"
            :placeholder="t('ui.400413Optional')"
            :title="t('ui.separateStatusCodesWithCommasOrSpacesLeaveBlankTo')"
            @update:model-value="updateStatuses(index, String($event))"
          />
          <Input
            :model-value="rule.pattern"
            :disabled="disabled"
            size="sm"
            class="min-w-0 flex-1 font-mono text-xs"
            :aria-label="t('ui.valueValueRegex', { value: section.title, value2: index + 1 })"
            :placeholder="section.success ? '(?i)capacity.*exhausted' : t('ui.regexPatternOptional3a9e31f')"
            @update:model-value="setRules(section.key, rules => rules.map((item, position) => position === index ? { ...item, pattern: String($event) } : item))"
          />
          <Button
            type="button"
            variant="ghost"
            size="sm"
            class="h-8 w-8 shrink-0 p-0"
            :disabled="disabled"
            :aria-label="t('ui.deleteValueValue', { value: section.title, value2: index + 1 })"
            @click="removeRule(section.key, index)"
          >
            <Trash2 class="h-3.5 w-3.5" />
          </Button>
        </div>
      </template>
    </div>
    <p
      v-if="validationError"
      role="alert"
      class="text-sm text-destructive"
    >
      {{ validationError }}
    </p>
  </section>
</template>

<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { AlignLeft, Code2, Plus, Trash2 } from 'lucide-vue-next'
import { Button, Input, Textarea } from '@/components/ui'
import { useI18n } from '@/i18n'
import {
  MAX_ROUTING_FAILOVER_RULES,
  patternTooLong,
  validateRoutingFailoverPolicy,
  type FailoverRuleSection,
  type RoutingFailoverPolicy,
  type RoutingFailoverRule,
} from '../utils/routingPolicy'

const props = defineProps<{ modelValue: RoutingFailoverPolicy; disabled?: boolean }>()
const emit = defineEmits<{
  'update:modelValue': [value: RoutingFailoverPolicy]
  'pending-change': [value: boolean]
}>()

const { t } = useI18n()

interface Section { key: FailoverRuleSection; success: boolean; title: string; placeholder: string }
const sections: Section[] = [
  { key: 'success_failover_patterns', success: true, get title() { return t('ui.successfulResponseFailoverRules') }, placeholder: '[{ "pattern": "(?i)capacity.*exhausted" }]' },
  { key: 'error_stop_patterns', success: false, get title() { return t('ui.errorTerminationRules') }, placeholder: '[{ "status_codes": [400, 413], "pattern": "invalid.*parameter" }]' },
]
const limits = [
  { field: 'max_transfer_count' as const, get title() { return t('ui.globalMaximumFailovers') }, get label() { return t('ui.globalMaximumFailovers') } },
  { field: 'max_transfer_timeout_seconds' as const, get title() { return t('ui.globalMaximumFailoverTimeSeconds') }, get label() { return t('ui.globalMaximumFailoverTime') } },
]

/** Open JSON editors per section; absent means the section shows the form. */
const json = reactive<Partial<Record<FailoverRuleSection, { draft: string; dirty: boolean; error: string | null }>>>({})
/** Raw status-code text per error rule row while it is being typed. */
const statusDrafts = ref<Record<number, string>>({})

const validationError = computed(() => {
  const rules = errorRulesFromForm()
  return typeof rules === 'string' ? rules : validateRoutingFailoverPolicy(props.modelValue)
})
watch(() => Boolean(json.success_failover_patterns?.dirty || json.error_stop_patterns?.dirty) || Object.keys(statusDrafts.value).length > 0,
  value => emit('pending-change', value), { immediate: true })

function sectionActions(section: Section) {
  const editor = json[section.key]
  const toggleLabel = editor ? t('ui.switchBackToTheValueForm', { value: section.title }) : t('ui.switchToValueJson', { value: section.title })
  return [
    { icon: Code2, text: editor ? t('ui.form') : 'JSON', label: toggleLabel, disabled: false, run: () => toggleJson(section.key) },
    editor
      ? { icon: AlignLeft, text: t('ui.formatf69273d'), label: t('ui.formatValueJson', { value: section.title }), disabled: false, run: () => formatJson(section.key) }
      : { icon: Plus, text: t('ui.add'), label: t('ui.addValue', { value: section.title }), disabled: props.modelValue.failover_rules[section.key].length >= MAX_ROUTING_FAILOVER_RULES, run: () => setRules(section.key, rules => [...rules, { pattern: '', status_codes: [] }]) },
  ]
}

function setRules(section: FailoverRuleSection, update: (rules: RoutingFailoverRule[]) => RoutingFailoverRule[]): void {
  if (props.disabled) return
  const rules = props.modelValue.failover_rules
  emit('update:modelValue', { ...props.modelValue, failover_rules: { ...rules, [section]: update(rules[section]) } })
}

function parseJsonRules(section: FailoverRuleSection, draft: string): RoutingFailoverRule[] | string {
  let parsed: unknown
  try {
    parsed = JSON.parse(draft.trim() || '[]')
  } catch (error) {
    return error instanceof Error ? error.message : t('ui.invalidJsonFormat')
  }
  // Accept the bare array, `{ [section]: [...] }`, or a whole policy `{ failover_rules: { [section]: [...] } }`.
  const isObject = (value: unknown): value is Record<string, unknown> => value !== null && typeof value === 'object' && !Array.isArray(value)
  const entries = isObject(parsed) ? (isObject(parsed.failover_rules) ? parsed.failover_rules : parsed)[section] : parsed
  if (!Array.isArray(entries)) return t('routing.validation.jsonArray', { section })
  if (entries.length > MAX_ROUTING_FAILOVER_RULES) return t('routing.validation.tooManyRules', { name: section, count: MAX_ROUTING_FAILOVER_RULES })
  const success = section === 'success_failover_patterns'
  const rules: RoutingFailoverRule[] = []
  for (const [position, entry] of entries.entries()) {
    const params = { section, name: section, index: position + 1 }
    if (!isObject(entry)) return t('routing.validation.ruleObject', params)
    if (entry.pattern !== undefined && typeof entry.pattern !== 'string') return t('routing.validation.patternString', params)
    const pattern = typeof entry.pattern === 'string' ? entry.pattern.trim() : ''
    if (patternTooLong(pattern)) return t('routing.validation.patternTooLong', params)
    const codes = entry.status_codes ?? []
    if (!Array.isArray(codes)) return t('routing.validation.statusArray', params)
    if (!codes.every(Number.isInteger)) return t('routing.validation.statusIntegers', params)
    if (codes.some(status => success ? status !== 200 : status < 400 || status > 599)) return t('routing.validation.invalidStatus', params)
    const status_codes = [...new Set(codes as number[])]
    if (!pattern && (success || !status_codes.length)) {
      return t(success ? 'routing.validation.patternRequired' : 'routing.validation.statusOrPatternRequired', params)
    }
    rules.push({ pattern, status_codes })
  }
  return rules
}

function openJson(section: FailoverRuleSection, rules: RoutingFailoverRule[]): void {
  json[section] = { draft: JSON.stringify(rules, null, 2), dirty: false, error: null }
}

function toggleJson(section: FailoverRuleSection): void {
  const editor = json[section]
  if (editor) {
    if (!editor.dirty) return void delete json[section]
    const parsed = parseJsonRules(section, editor.draft)
    if (typeof parsed === 'string') return void (editor.error = parsed)
    setRules(section, () => parsed)
    delete json[section]
    return
  }
  const rules = section === 'error_stop_patterns' ? errorRulesFromForm() : props.modelValue.failover_rules[section]
  if (typeof rules === 'string') return
  openJson(section, rules)
  if (section === 'error_stop_patterns') statusDrafts.value = {}
}

function formatJson(section: FailoverRuleSection): void {
  const editor = json[section]
  if (!editor) return
  const parsed = parseJsonRules(section, editor.draft)
  if (typeof parsed === 'string') return void (editor.error = parsed)
  const formatted = JSON.stringify(parsed, null, 2)
  Object.assign(editor, { draft: formatted, error: null, dirty: editor.dirty || formatted !== editor.draft })
}

function parseStatusInput(value: string, index: number): number[] | string {
  const parts = value.trim().split(/[,，\s]+/).filter(Boolean)
  return parts.some(part => !/^\d{3}$/.test(part) || Number(part) < 400 || Number(part) > 599)
    ? t('routing.validation.formStatusCodes', { index: index + 1 })
    : [...new Set(parts.map(Number))]
}

function updateStatuses(index: number, value: string): void {
  if (props.disabled) return
  statusDrafts.value[index] = value
  const codes = parseStatusInput(value, index)
  if (typeof codes !== 'string') setRules('error_stop_patterns', rules => rules.map((rule, position) => position === index ? { ...rule, status_codes: codes } : rule))
}

function errorRulesFromForm(): RoutingFailoverRule[] | string {
  const rules = props.modelValue.failover_rules.error_stop_patterns.map(rule => ({ ...rule, status_codes: [...rule.status_codes] }))
  for (const [index, value] of Object.entries(statusDrafts.value).map(([key, draft]) => [Number(key), draft] as const)) {
    if (!rules[index]) continue
    const codes = parseStatusInput(value, index)
    if (typeof codes === 'string') return codes
    rules[index].status_codes = codes
  }
  return rules
}

function removeRule(section: FailoverRuleSection, index: number): void {
  if (props.disabled) return
  if (section === 'error_stop_patterns') {
    statusDrafts.value = Object.fromEntries(Object.entries(statusDrafts.value)
      .filter(([position]) => Number(position) !== index)
      .map(([position, draft]) => [Number(position) > index ? Number(position) - 1 : Number(position), draft]))
  }
  setRules(section, rules => rules.filter((_, position) => position !== index))
}

/** Applies pending JSON and status drafts atomically; returns false (applying nothing) if any is invalid. */
function commitJsonDrafts(): boolean {
  if (props.disabled) return false
  const errorRules = errorRulesFromForm()
  if (typeof errorRules === 'string') return false
  const next = { ...props.modelValue.failover_rules, error_stop_patterns: errorRules }
  for (const { key } of sections) {
    const editor = json[key]
    if (!editor?.dirty) continue
    const parsed = parseJsonRules(key, editor.draft)
    if (typeof parsed === 'string') {
      editor.error = parsed
      return false
    }
    next[key] = parsed
  }
  if (validateRoutingFailoverPolicy({ ...props.modelValue, failover_rules: next })) return false
  emit('update:modelValue', { ...props.modelValue, failover_rules: next })
  for (const { key } of sections) if (json[key]) openJson(key, next[key])
  statusDrafts.value = {}
  return true
}

defineExpose({ commitJsonDrafts })
</script>
