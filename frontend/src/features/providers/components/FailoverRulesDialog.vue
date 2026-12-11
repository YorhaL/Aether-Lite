<template>
  <Dialog
    :model-value="open"
    :title="t('ui.failoverRules')"
    :description="t('ui.configureFailoverRulesForThisProviderAllErrorsTriggerFailover')"
    :icon="GitBranch"
    size="lg"
    @update:model-value="close"
  >
    <div class="space-y-5 max-h-[60vh] overflow-y-auto px-0.5 py-0.5 -mx-0.5">
      <div
        v-for="kind in SECTIONS"
        :key="kind"
        class="space-y-3"
      >
        <div class="flex items-start justify-between gap-3">
          <div class="min-w-0">
            <h3 class="text-sm font-medium">
              {{ t(HEADERS[kind][0]) }}
            </h3>
            <p class="text-xs text-muted-foreground mt-0.5">
              {{ t(HEADERS[kind][1]) }}
            </p>
          </div>
          <div
            v-if="kind !== 'transport'"
            class="flex items-center gap-1 shrink-0"
          >
            <Button
              v-for="action in sectionActions(kind)"
              :key="action.label"
              type="button"
              variant="ghost"
              size="sm"
              class="h-7 text-xs px-2"
              :title="action.title"
              @click="action.run"
            >
              <component
                :is="action.icon"
                class="w-3 h-3 mr-1"
              />
              {{ action.label }}
            </Button>
          </div>
        </div>

        <div
          v-if="kind === 'transport'"
          class="flex items-center justify-between gap-4 rounded-lg border bg-muted/50 p-3"
        >
          <div class="min-w-0 space-y-0.5">
            <span class="text-sm font-medium">{{ t('ui.tryTheNextCandidate') }}</span>
            <p class="text-xs leading-relaxed text-muted-foreground">
              {{ t('ui.appliesToDnsTcpTlsProxyWarpConnectionsAndConnection') }}
            </p>
          </div>
          <Switch
            v-model="continueOnTransportErrors"
            :aria-label="t('ui.tryTheNextCandidateAfterATransportError')"
            class="shrink-0"
          />
        </div>
        <div
          v-else-if="state[kind].json"
          class="space-y-2"
        >
          <Textarea
            :model-value="state[kind].draft"
            class="font-mono text-xs leading-relaxed"
            :class="kind === 'success' ? 'min-h-[160px]' : 'min-h-[180px]'"
            spellcheck="false"
            :placeholder="kind === 'success' ? t('providers.migration.dad84233') : ERROR_PLACEHOLDER"
            @update:model-value="Object.assign(state[kind], { draft: $event, dirty: true, error: null })"
          />
          <div
            v-if="state[kind].error"
            class="rounded-md border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive"
          >
            {{ state[kind].error }}
          </div>
          <p class="text-xs text-muted-foreground">
            <template v-if="kind === 'success'">
              {{ t('ui.successfulResponseRulesOnlyUseAJsonArray') }}<code class="bg-muted px-1 rounded">pattern</code> {{ t('ui.isRequired') }}
            </template>
            <template v-else>
              {{ t('ui.errorTerminationRulesOnlyUseAJsonArray') }}<code class="bg-muted px-1 rounded">status_codes</code> {{ t('ui.isAnOptionalArrayWhenOmittedMatchAllErrorStatuses') }} <code class="bg-muted px-1 rounded">pattern</code>{{ t('ui.provideAtLeastOne') }}
            </template>
          </p>
        </div>

        <template v-else>
          <div
            v-if="state[kind].rules.length === 0"
            class="text-xs text-muted-foreground px-3 py-4 border border-dashed rounded-lg text-center"
          >
            {{ t('ui.noRules') }}
          </div>
          <div
            v-for="(rule, index) in state[kind].rules"
            :key="kind + index"
            class="flex items-center gap-1"
          >
            <Input
              v-if="kind === 'error'"
              v-model="state.error.codes[index]"
              :placeholder="t('ui.statusCodesOptionalMultipleAllowed')"
              size="sm"
              class="font-mono text-xs w-40 shrink-0"
            />
            <Input
              v-model="rule.pattern"
              :placeholder="t(kind === 'success' ? 'ui.eGRelayFormatError' : 'ui.regexPatternOptional')"
              size="sm"
              class="font-mono text-xs flex-1"
            />
            <Button
              variant="ghost"
              size="sm"
              class="shrink-0 h-8 w-8 p-0 text-muted-foreground hover:text-destructive"
              @click="state[kind].rules.splice(index, 1); state[kind].codes.splice(index, 1)"
            >
              <Trash2 class="w-3.5 h-3.5" />
            </Button>
          </div>
        </template>
      </div>
    </div>

    <template #footer>
      <Button
        variant="outline"
        :disabled="saving"
        @click="close"
      >
        {{ t('common.cancel') }}
      </Button>
      <Button
        :disabled="saving"
        @click="handleSave"
      >
        {{ saving ? t('ui.saving') : t('ui.save') }}
      </Button>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { reactive, ref, watch } from 'vue'
import { AlignLeft, Code2, GitBranch, Plus, Trash2 } from 'lucide-vue-next'
import { Dialog, Button, Input, Switch, Textarea } from '@/components/ui'
import { useI18n } from '@/i18n'
import { useToast } from '@/composables/useToast'
import { updateProvider, type ProviderWithEndpointsSummary } from '@/api/endpoints'
import { parseApiError } from '@/utils/errorParser'
import type { FailoverRuleItem, FailoverRulesConfig } from '@/api/endpoints/types'

type Kind = 'success' | 'error'

const props = defineProps<{ open: boolean, provider: ProviderWithEndpointsSummary | null }>()
const emit = defineEmits<{ 'update:open': [value: boolean], saved: [] }>()

const { t } = useI18n()
const { success, error: showError } = useToast()

const KINDS = ['success', 'error'] as const satisfies readonly Kind[]
const RULE_KEY = { success: 'success_failover_patterns', error: 'error_stop_patterns' } as const
const SECTIONS = ['transport', ...KINDS] as const
const HEADERS = {
  transport: ['ui.transportErrors', 'ui.theseErrorsHaveNoUpstreamHttpStatusCodeSoThe'],
  success: ['ui.successfulResponseFailoverRules', 'ui.treatHttp200ResponsesAsFailuresAndTriggerFailoverWhen'],
  error: ['ui.errorTerminationRules', 'ui.forNon200ResponsesMatchingRulesStopFailoverAndReturn'],
} as const
const TEXT = {
  success: {
    toForm: 'ui.editSuccessfulResponseRulesInTheForm',
    toJson: 'ui.editSuccessfulResponseRulesAsJson',
    format: 'ui.formatSuccessfulResponseRulesJson',
    invalid: 'ui.invalidSuccessfulResponseRulesJson',
    entry: 'providers.migration.successFailoverJsonEntry8dda49',
  },
  error: {
    toForm: 'ui.editErrorTerminationRulesInTheForm',
    toJson: 'ui.editErrorTerminationRulesAsJson',
    format: 'ui.formatErrorTerminationRulesJson',
    invalid: 'ui.invalidErrorTerminationRulesJson',
    entry: 'providers.migration.errorTerminationJsonEntry09f2d8',
  },
} as const
const ERROR_PLACEHOLDER = '[{ "pattern": "content_policy_violation" }, { "status_codes": [429, 500, 503], "pattern": "" }]'
const STOP_STATUS_KEYS = ['stop_status_codes', 'stop_on_status_codes', 'early_stop_status_codes', 'non_retryable_status_codes'] as const
const MANAGED_KEYS = ['stop_on_transport_errors', ...Object.values(RULE_KEY), ...STOP_STATUS_KEYS]
const VERIFY_FAILED = 'auth.register.verifyFailed'

interface Section {
  rules: FailoverRuleItem[]
  codes: string[] // status-code text inputs (shown for error rules only)
  json: boolean
  draft: string
  error: string | null
  dirty: boolean
}

const emptySection = (): Section => ({ rules: [], codes: [], json: false, draft: '', error: null, dirty: false })
const state = reactive<Record<Kind, Section>>({ success: emptySection(), error: emptySection() })
const saving = ref(false)
const continueOnTransportErrors = ref(true)

const isObject = (value: unknown): value is Record<string, unknown> =>
  value !== null && typeof value === 'object' && !Array.isArray(value)
const uniqueCodes = (codes: number[]) =>
  codes.filter((code, index) => Number.isInteger(code) && code >= 100 && code <= 599 && codes.indexOf(code) === index)
const optionalCodes = (codes: number[]) => (codes.length > 0 ? codes : undefined)
const hasValue = (value: unknown): boolean =>
  Array.isArray(value) ? value.length > 0
    : typeof value === 'string' ? value.trim().length > 0
      : isObject(value) ? Object.values(value).some(hasValue)
        : value !== null && value !== undefined

function setRules(kind: Kind, rules: FailoverRuleItem[]) {
  state[kind].rules = rules.map(rule => ({ ...rule, pattern: rule.pattern || '' }))
  state[kind].codes = state[kind].rules.map(rule => rule.status_codes?.join(',') || '')
}

function validatePattern(pattern: string, required: boolean): string | null {
  if (!pattern.trim()) return required ? t('ui.regularExpressionCannotBeEmpty') : null
  try {
    new RegExp(pattern)
    return null
  } catch {
    return t('providers.migration.invalidRegularExpression1a732b', { value: pattern })
  }
}

/** Parses comma/space-separated status codes typed into the form. */
function parseCodeText(input: string): { codes: number[] } | { reason: string } {
  const codes: number[] = []
  for (const part of input.trim().split(/[,\s]+/).filter(Boolean)) {
    if (!/^\d+$/.test(part)) return { reason: t('providers.migration.isNotAValidNumber620356', { value: part }) }
    const code = parseInt(part, 10)
    if (code < 100 || code > 599) return { reason: t('providers.migration.isOutsideThe10059982a9ab', { value: String(code) }) }
    codes.push(code)
  }
  return { codes: [...new Set(codes)] }
}

/** Rules currently in the form, normalized and with empty rows dropped. */
function formRules(kind: Kind): FailoverRuleItem[] {
  return state[kind].rules
    .map((rule, index) => {
      const parsed = kind === 'error' ? parseCodeText(state.error.codes[index] || '') : null
      const codes = parsed && 'codes' in parsed ? parsed.codes : uniqueCodes(rule.status_codes || [])
      return { ...rule, pattern: rule.pattern.trim(), status_codes: optionalCodes(codes) }
    })
    .filter(rule => rule.pattern || (kind === 'error' && rule.status_codes))
}

function parseJsonCodes(value: unknown, label: string): { codes: number[] } | { error: string } {
  if (value === undefined || value === null) return { codes: [] }
  if (!Array.isArray(value)) return { error: t('providers.migration.statusCodesMustBeAn478dcc', { value: label }) }
  if (!value.every(Number.isInteger)) return { error: t('providers.migration.statusCodesMustContainOnly1c2627', { value: label }) }
  if (value.some(code => code < 100 || code > 599)) return { error: t('providers.migration.statusCodesMustBeBetween6739f5', { value: label }) }
  return { codes: uniqueCodes(value) }
}

function parseJsonRule(kind: Kind, rule: unknown, index: number): FailoverRuleItem | string {
  const label = t(TEXT[kind].entry, { value: String(index + 1) })
  if (!isObject(rule)) return t('providers.migration.mustBeAnObject3d1941', { value: label })
  const pattern = typeof rule.pattern === 'string' ? rule.pattern.trim() : ''
  if (kind === 'success' && !pattern) return t('providers.migration.patternIsRequired147d12', { value: label })
  if (rule.pattern != null && typeof rule.pattern !== 'string') {
    return t('providers.migration.patternMustBeAString457127', { value: label })
  }
  const status = parseJsonCodes(rule.status_codes, label)
  if ('error' in status) return status.error
  const patternError = validatePattern(pattern, false)
  if (patternError) return `${label}${patternError}`
  if (kind === 'error' && !pattern && status.codes.length === 0) {
    return t('providers.migration.specifyAtLeastOneOf90324b', { value: label })
  }
  return {
    pattern,
    description: typeof rule.description === 'string' ? rule.description : undefined,
    status_codes: optionalCodes(status.codes),
  }
}

/** Accepts a rule array, an object holding the rule key, or a full `failover_rules` wrapper. */
function parseDraft(kind: Kind): FailoverRuleItem[] | string {
  const raw = state[kind].draft.trim()
  if (!raw) return []
  let parsed: unknown
  try {
    parsed = JSON.parse(raw)
  } catch (error: unknown) {
    return error instanceof Error ? error.message : t('ui.invalidJsonFormat')
  }
  if (!Array.isArray(parsed) && !isObject(parsed)) return t('ui.rulesJsonMustBeAnArrayOrObject')
  const root = isObject(parsed) ? (isObject(parsed.failover_rules) ? parsed.failover_rules : parsed) : {}
  const list = Array.isArray(parsed) ? parsed : root[RULE_KEY[kind]] ?? []
  if (!Array.isArray(list)) return t('providers.migration.mustBeAnArrayOr606f8c', { value: RULE_KEY[kind] })
  const rules: FailoverRuleItem[] = []
  for (const [index, item] of list.entries()) {
    const rule = parseJsonRule(kind, item, index)
    if (typeof rule === 'string') return rule
    rules.push(rule)
  }
  if (kind === 'error') {
    for (const key of STOP_STATUS_KEYS) {
      const status = parseJsonCodes(root[key], `${key}：`)
      if ('error' in status) return status.error
      if (status.codes.length > 0) rules.push({ pattern: '', description: '', status_codes: status.codes })
    }
  }
  return rules
}

function refreshDraft(kind: Kind) {
  Object.assign(state[kind], { draft: JSON.stringify(formRules(kind), null, 2), error: null, dirty: false })
}

/** Re-parses the JSON draft and pretty-prints it in place; returns the rules or null (error shown inline). */
function formatDraft(kind: Kind): FailoverRuleItem[] | null {
  const rules = parseDraft(kind)
  if (typeof rules === 'string') {
    state[kind].error = rules
    return null
  }
  const draft = JSON.stringify(rules, null, 2)
  Object.assign(state[kind], { error: null, dirty: state[kind].dirty || draft !== state[kind].draft, draft })
  return rules
}

function applyDraft(kind: Kind): boolean {
  const rules = formatDraft(kind)
  if (!rules) {
    showError(state[kind].error || t(TEXT[kind].invalid), t(VERIFY_FAILED))
    return false
  }
  setRules(kind, rules)
  state[kind].dirty = false
  return true
}

function toggleJson(kind: Kind) {
  if (!state[kind].json) refreshDraft(kind)
  else if (state[kind].dirty && !applyDraft(kind)) return
  state[kind].json = !state[kind].json
}

function sectionActions(kind: Kind) {
  const section = state[kind]
  return [
    { icon: Code2, label: section.json ? t('ui.form') : 'JSON', title: t(section.json ? TEXT[kind].toForm : TEXT[kind].toJson), run: () => toggleJson(kind) },
    section.json
      ? { icon: AlignLeft, label: t('ui.formatf69273d'), title: t(TEXT[kind].format), run: () => formatDraft(kind) }
      : { icon: Plus, label: t('ui.add'), title: undefined, run: () => { section.rules.push({ pattern: '', description: '' }); section.codes.push('') } },
  ]
}

const close = () => emit('update:open', false)

watch(() => [props.open, props.provider], () => {
  if (!props.open || !props.provider) return
  const rules = props.provider.failover_rules
  continueOnTransportErrors.value = rules?.stop_on_transport_errors !== true
  const stopCodes = uniqueCodes(STOP_STATUS_KEYS.flatMap(key => rules?.[key] || []))
  setRules('success', rules?.success_failover_patterns || [])
  setRules('error', [
    ...(rules?.error_stop_patterns || []),
    ...(stopCodes.length > 0 ? [{ pattern: '', description: '', status_codes: stopCodes }] : []),
  ])
  for (const kind of KINDS) {
    state[kind].json = false
    refreshDraft(kind)
  }
}, { immediate: true })

/** First form-level problem: success rules need a valid pattern, error rules valid codes and/or pattern. */
function validationError(): string | undefined {
  const successIssues = state.success.rules.map(rule => validatePattern(rule.pattern, true))
  const errorIssues = state.error.rules.map((rule, index) => {
    const parsed = parseCodeText(state.error.codes[index] || '')
    if ('reason' in parsed) return t('providers.migration.invalidStatusCodesEnterIntegersb7627a', { value: parsed.reason })
    return validatePattern(rule.pattern, false) || (parsed.codes.length === 0 && !rule.pattern.trim()
      ? t('providers.migration.errorTerminationRuleSpecifyAb91cef', { value: String(index + 1) })
      : null)
  })
  return [...successIssues, ...errorIssues].find(Boolean) ?? undefined
}

async function handleSave() {
  if (!props.provider) return
  if (KINDS.some(kind => state[kind].json && !applyDraft(kind))) return
  const error = validationError()
  if (error) {
    showError(error, t(VERIFY_FAILED))
    return
  }

  const next: Record<string, unknown> = isObject(props.provider.failover_rules) ? { ...props.provider.failover_rules } : {}
  for (const key of MANAGED_KEYS) delete next[key]
  for (const kind of KINDS) {
    const rules = formRules(kind)
    if (rules.length > 0) next[RULE_KEY[kind]] = rules
  }
  if (!continueOnTransportErrors.value) next.stop_on_transport_errors = true

  saving.value = true
  try {
    await updateProvider(props.provider.id, {
      failover_rules: Object.values(next).some(hasValue) ? next as FailoverRulesConfig : null,
    })
    success(t('ui.failoverRulesSaved'))
    emit('saved')
    close()
  } catch (err: unknown) {
    showError(parseApiError(err, t('ui.failedToSaveFailoverRules')), t('ui.failedToSave'))
  } finally {
    saving.value = false
  }
}
</script>
