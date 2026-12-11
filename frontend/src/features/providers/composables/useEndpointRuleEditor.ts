import { ref, type Ref } from 'vue'
import type { MessageKey } from '@/i18n'
import type { BodyRule, HeaderRule, ProviderEndpoint } from '@/api/endpoints'
import {
  type BodyRuleAction,
  type BodyRuleEditableField,
  type EditableBodyRule,
  type EditableRule,
  RESPONSE_HEADER_RULES_CAMEL_CONFIG_KEY,
  RESPONSE_HEADER_RULES_CONFIG_KEY,
  editableBodyRulesFromRules,
  editableHeaderRulesChanged,
  editableHeaderRulesFromRules,
  emptyBodyRule,
  emptyHeaderRule,
  getBodySetValueValidation,
  getRegexPatternValidation,
  initBodyRuleSetValueForEditor,
  isBodyRuleEffective,
  isStrictIntegerString,
  isStrictNonNegativeIntegerString,
  prepareValueForJsonParse,
  restoreOriginalPlaceholder,
  rulesToBodyRules,
  rulesToHeaderRules,
} from '../components/endpoint-rule-editing'
import {
  type EditableConditionNode,
  conditionEquals,
  conditionToEditable,
  createEmptyConditionLeaf,
  validateEditableCondition,
} from '../components/endpoint-rule-condition'
import { retainsEndpointSecret } from '../components/endpoint-secret-markers'

export type HeaderRuleKind = 'header' | 'response'
export type EndpointRuleKind = HeaderRuleKind | 'body'
export type HeaderRuleEditableField = 'key' | 'value' | 'from' | 'to'

export interface EndpointEditState {
  url: string
  path: string
  rules: EditableRule[]
  responseRules: EditableRule[]
  bodyRules: EditableBodyRule[]
}

export interface EndpointRulesJsonPayload {
  header_rules: HeaderRule[]
  body_rules: BodyRule[]
  response_header_rules: HeaderRule[]
}

interface RuleDragState {
  kind: EndpointRuleKind
  endpointId: string
  draggedIndex: number | null
  dragOverIndex: number | null
}

// Endpoint 规则会经过通用 header/body rule 引擎执行。认证头、协议控制头和
// 响应长度这类字段在后端同样是 protected keys；前端也保持同一语义。
const RESERVED_HEADERS = new Set([
  'authorization',
  'x-api-key',
  'x-goog-api-key',
  'content-type',
  'content-length',
  'host',
  'proxy-authorization',
])
const RESERVED_RESPONSE_HEADERS = new Set(['content-length'])
const RESERVED_BODY_FIELDS = new Set(['stream'])
const BODY_RULE_JSON_ACTIONS = new Set(['set', 'drop', 'rename', 'append', 'insert', 'regex_replace'])
const CONDITION_JSON_OPS = new Set([
  'eq', 'neq', 'gt', 'lt', 'gte', 'lte', 'starts_with', 'ends_with',
  'contains', 'matches', 'exists', 'not_exists', 'in', 'type_is',
])
const CONDITION_JSON_SOURCES = new Set(['body', 'current', 'original', 'request_headers', 'headers'])
const VALID_REGEX_FLAGS = new Set(['i', 'm', 's'])

function isJsonObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
}

export function getEndpointResponseHeaderRules(endpoint: ProviderEndpoint): HeaderRule[] {
  const raw = (endpoint as ProviderEndpoint & { response_header_rules?: unknown }).response_header_rules
    ?? endpoint.config?.[RESPONSE_HEADER_RULES_CONFIG_KEY]
    ?? endpoint.config?.[RESPONSE_HEADER_RULES_CAMEL_CONFIG_KEY]
  return Array.isArray(raw) ? (raw as HeaderRule[]) : []
}

function isHeaderRuleEffective(rule: EditableRule): boolean {
  if (rule.action === 'set' || rule.action === 'drop') return !!rule.key.trim()
  if (rule.action === 'rename') return !!(rule.from.trim() && rule.to.trim())
  return false
}

function parseBodyRulePathParts(path: string): string[] | null {
  const raw = path.trim()
  if (!raw) return null
  const parts: string[] = []
  let current = ''
  for (let i = 0; i < raw.length; i++) {
    const ch = raw[i]
    // 支持 \. 转义字面量点号；其他反斜杠组合按字面量保留
    if (ch === '\\' && i + 1 < raw.length && raw[i + 1] === '.') {
      current += '.'
      i++
      continue
    }
    if (ch === '.') {
      if (!current) return null // 禁止空段：.a / a. / a..b
      parts.push(current)
      current = ''
      continue
    }
    current += ch
  }
  if (!current) return null
  parts.push(current)
  return parts
}

function bodyRuleTopLevelField(rawPath: string): string | null {
  const raw = rawPath.trim()
  if (!raw) return null
  const dotPart = raw.includes('[') ? raw.slice(0, raw.indexOf('[')) : raw
  const parts = dotPart ? parseBodyRulePathParts(dotPart) : [raw.split('[')[0] || raw]
  return parts?.[0]?.trim().toLowerCase() || null
}

function stringifyEndpointRulesJsonPayload(payload: EndpointRulesJsonPayload): string {
  return JSON.stringify(payload, null, 2)
}

export function useEndpointRuleEditor(options: {
  localEndpoints: Ref<ProviderEndpoint[]>
  t: (key: MessageKey) => string
  locale: Ref<string>
  success: (message: string) => void
  showError: (message: string, title?: string) => void
}) {
  const { localEndpoints, t, locale, success, showError } = options

  const endpointEditStates = ref<Record<string, EndpointEditState>>({})
  const endpointRulesExpanded = ref<Record<string, boolean>>({})
  const endpointRulesJsonMode = ref<Record<string, boolean>>({})
  const endpointRulesJsonDraft = ref<Record<string, string>>({})
  const endpointRulesJsonError = ref<Record<string, string | null>>({})
  const endpointRulesJsonDirty = ref<Record<string, boolean>>({})
  const openSelectKey = ref<string | null>(null)
  const dragState = ref<RuleDragState | null>(null)
  const bodyRuleHelpOpenEndpointId = ref<string | null>(null)

  function setBodyRuleHelpOpen(endpointId: string, open: boolean) {
    bodyRuleHelpOpenEndpointId.value = open ? endpointId : null
  }

  function setRulesExpanded(endpointId: string, open: boolean) {
    endpointRulesExpanded.value[endpointId] = open
  }

  function ruleSelectKey(kind: EndpointRuleKind, endpointId: string, index: number): string {
    return `${kind}:${endpointId}:${index}`
  }

  function isSelectOpen(key: string): boolean {
    return openSelectKey.value === key
  }

  function setSelectOpen(key: string, open: boolean) {
    if (open) {
      openSelectKey.value = key
    } else if (openSelectKey.value === key) {
      openSelectKey.value = null
    }
  }

  function clearSelectOpenForEndpoint(endpointId: string, kind?: EndpointRuleKind) {
    if (!openSelectKey.value) return
    const prefix = kind ? `${kind}:${endpointId}:` : `:${endpointId}:`
    if (kind ? openSelectKey.value.startsWith(prefix) : openSelectKey.value.includes(prefix)) {
      openSelectKey.value = null
    }
  }

  function initEndpointEditState(endpoint: ProviderEndpoint): EndpointEditState {
    return {
      url: endpoint.base_url,
      path: endpoint.custom_path || '',
      rules: editableHeaderRulesFromRules(endpoint.header_rules),
      responseRules: editableHeaderRulesFromRules(getEndpointResponseHeaderRules(endpoint)),
      bodyRules: editableBodyRulesFromRules(endpoint.body_rules),
    }
  }

  function getEndpointEditState(endpointId: string): EndpointEditState | undefined {
    return endpointEditStates.value[endpointId]
  }

  function ensureEndpointEditState(endpointId: string): EndpointEditState | null {
    if (!endpointEditStates.value[endpointId]) {
      const endpoint = localEndpoints.value.find(e => e.id === endpointId)
      if (endpoint) endpointEditStates.value[endpointId] = initEndpointEditState(endpoint)
    }
    return endpointEditStates.value[endpointId] ?? null
  }

  function getHeaderRuleList(endpointId: string, kind: HeaderRuleKind): EditableRule[] {
    const state = ensureEndpointEditState(endpointId)
    if (!state) return []
    return kind === 'header' ? state.rules : state.responseRules
  }

  function getEndpointEditRules(endpointId: string): EditableRule[] {
    return getHeaderRuleList(endpointId, 'header')
  }

  function getEndpointEditResponseRules(endpointId: string): EditableRule[] {
    return getHeaderRuleList(endpointId, 'response')
  }

  function getEndpointEditBodyRules(endpointId: string): EditableBodyRule[] {
    return ensureEndpointEditState(endpointId)?.bodyRules ?? []
  }

  function getRuleList(kind: EndpointRuleKind, endpointId: string): Array<EditableRule | EditableBodyRule> {
    return kind === 'body' ? getEndpointEditBodyRules(endpointId) : getHeaderRuleList(endpointId, kind)
  }

  function updateEndpointField(endpointId: string, field: 'url' | 'path', value: string) {
    const state = ensureEndpointEditState(endpointId)
    if (state) state[field] = value
  }

  function addEndpointRule(kind: EndpointRuleKind, endpointId: string) {
    if (kind === 'body') {
      getEndpointEditBodyRules(endpointId).push(emptyBodyRule('set'))
    } else {
      getHeaderRuleList(endpointId, kind).push(emptyHeaderRule())
    }
    endpointRulesExpanded.value[endpointId] = true
  }

  function removeEndpointRule(kind: EndpointRuleKind, endpointId: string, index: number) {
    getRuleList(kind, endpointId).splice(index, 1)
    clearRuleDragState(endpointId, kind)
    clearSelectOpenForEndpoint(endpointId, kind)
  }

  function updateRuleEnabled(kind: EndpointRuleKind, endpointId: string, index: number, enabled: boolean) {
    const rule = getRuleList(kind, endpointId)[index]
    if (rule) rule.enabled = enabled
  }

  function updateHeaderRuleAction(kind: HeaderRuleKind, endpointId: string, index: number, action: 'set' | 'drop' | 'rename') {
    const rules = getHeaderRuleList(endpointId, kind)
    if (rules[index]) {
      const { condition, enabled } = rules[index]
      rules[index] = { ...emptyHeaderRule(), action, enabled, condition }
    }
  }

  function updateHeaderRuleField(kind: HeaderRuleKind, endpointId: string, index: number, field: HeaderRuleEditableField, value: string) {
    const rule = getHeaderRuleList(endpointId, kind)[index]
    if (rule) {
      rule[field] = value
      if (field === 'value') rule.retainValue = false
    }
  }

  function updateBodyRuleAction(endpointId: string, index: number, action: BodyRuleAction) {
    const rules = getEndpointEditBodyRules(endpointId)
    if (rules[index]) {
      const { condition, enabled } = rules[index]
      rules[index] = { ...emptyBodyRule(action), enabled, condition }
    }
  }

  function updateBodyRuleField(endpointId: string, index: number, field: BodyRuleEditableField, value: string) {
    const rule = getEndpointEditBodyRules(endpointId)[index]
    if (rule) {
      rule[field] = value
      if (field === 'value') rule.retainValue = false
      if (field === 'pattern') rule.retainPattern = false
      if (field === 'replacement') rule.retainReplacement = false
    }
  }

  function toggleRuleCondition(kind: EndpointRuleKind, endpointId: string, index: number) {
    const rule = getRuleList(kind, endpointId)[index]
    if (rule) rule.condition = rule.condition ? null : createEmptyConditionLeaf()
  }

  function updateRuleCondition(kind: EndpointRuleKind, endpointId: string, index: number, condition: EditableConditionNode) {
    const rule = getRuleList(kind, endpointId)[index]
    if (rule) rule.condition = condition
  }

  function clearRuleCondition(kind: EndpointRuleKind, endpointId: string, index: number) {
    const rule = getRuleList(kind, endpointId)[index]
    if (rule) rule.condition = null
  }

  // Drag & drop (unified across header, response, and body rules)
  function isRuleDragging(kind: EndpointRuleKind, endpointId: string, index: number): boolean {
    const current = dragState.value
    return current?.kind === kind && current.endpointId === endpointId && current.draggedIndex === index
  }

  function isRuleDragOver(kind: EndpointRuleKind, endpointId: string, index: number): boolean {
    const current = dragState.value
    return current?.kind === kind && current.endpointId === endpointId && current.dragOverIndex === index
  }

  function clearRuleDragState(endpointId: string, kind?: EndpointRuleKind) {
    const current = dragState.value
    if (current && current.endpointId === endpointId && (!kind || current.kind === kind)) {
      dragState.value = null
    }
  }

  function handleRuleDragStart(kind: EndpointRuleKind, endpointId: string, index: number, event: DragEvent) {
    if (!getRuleList(kind, endpointId)[index]) return
    dragState.value = { kind, endpointId, draggedIndex: index, dragOverIndex: null }
    if (event.dataTransfer) {
      event.dataTransfer.effectAllowed = 'move'
      event.dataTransfer.setData('text/plain', `${kind}:${endpointId}:${index}`)
    }
  }

  function handleRuleDragOver(kind: EndpointRuleKind, endpointId: string, index: number) {
    const current = dragState.value
    if (!current || current.kind !== kind || current.endpointId !== endpointId) return
    if (current.draggedIndex === null || current.draggedIndex === index) return
    current.dragOverIndex = index
  }

  function handleRuleDragLeave(kind: EndpointRuleKind, endpointId: string, index: number) {
    const current = dragState.value
    if (current?.kind === kind && current.endpointId === endpointId && current.dragOverIndex === index) {
      current.dragOverIndex = null
    }
  }

  function handleRuleDrop(kind: EndpointRuleKind, endpointId: string, targetIndex: number) {
    const current = dragState.value
    const dragIndex = current?.kind === kind && current.endpointId === endpointId ? current.draggedIndex : null
    clearRuleDragState(endpointId, kind)
    if (dragIndex === null || dragIndex === targetIndex) return
    const rules = getRuleList(kind, endpointId)
    if (dragIndex < 0 || dragIndex >= rules.length || targetIndex < 0 || targetIndex >= rules.length) return
    const [draggedRule] = rules.splice(dragIndex, 1)
    rules.splice(targetIndex, 0, draggedRule)
    clearSelectOpenForEndpoint(endpointId, kind)
  }

  function handleRuleDragEnd(kind: EndpointRuleKind, endpointId: string) {
    clearRuleDragState(endpointId, kind)
  }

  // Rule counts & change detection
  function getRuleCount(endpoint: ProviderEndpoint, kind: EndpointRuleKind): number {
    const state = endpointEditStates.value[endpoint.id]
    if (kind === 'header') return state ? state.rules.filter(isHeaderRuleEffective).length : (endpoint.header_rules?.length || 0)
    if (kind === 'response') return state ? state.responseRules.filter(isHeaderRuleEffective).length : getEndpointResponseHeaderRules(endpoint).length
    return state ? state.bodyRules.filter(isBodyRuleEffective).length : (endpoint.body_rules?.length || 0)
  }

  function getTotalRulesCount(endpoint: ProviderEndpoint): number {
    return getRuleCount(endpoint, 'header') + getRuleCount(endpoint, 'body') + getRuleCount(endpoint, 'response')
  }

  function hasUrlChanges(endpoint: ProviderEndpoint): boolean {
    const state = endpointEditStates.value[endpoint.id]
    return !!state && (state.url !== endpoint.base_url || state.path !== (endpoint.custom_path || ''))
  }

  function hasRulesChanges(endpoint: ProviderEndpoint): boolean {
    const state = endpointEditStates.value[endpoint.id]
    return !!state && editableHeaderRulesChanged(state.rules, endpoint.header_rules || [])
  }

  function hasResponseHeaderRulesChanges(endpoint: ProviderEndpoint): boolean {
    const state = endpointEditStates.value[endpoint.id]
    return !!state && editableHeaderRulesChanged(state.responseRules, getEndpointResponseHeaderRules(endpoint))
  }

  function hasBodyRulesChanges(endpoint: ProviderEndpoint): boolean {
    const state = endpointEditStates.value[endpoint.id]
    if (!state) return false
    const originalRules = endpoint.body_rules || []
    const editedRules = state.bodyRules.filter(isBodyRuleEffective)
    if (editedRules.length !== originalRules.length) return true
    for (let i = 0; i < editedRules.length; i++) {
      const edited = editedRules[i]
      const original = originalRules[i]
      if (!original || edited.action !== original.action || edited.enabled !== (original.enabled !== false)) return true
      if ((edited.action === 'set' || edited.action === 'append' || edited.action === 'insert') && original.action === edited.action) {
        const baseline = initBodyRuleSetValueForEditor(original.value)
        if (edited.path !== original.path || edited.value !== baseline.value) return true
        if (edited.retainValue !== retainsEndpointSecret(original.value, original.has_value)) return true
        if (edited.action === 'insert' && original.action === 'insert' && edited.index !== String(original.index ?? '')) return true
      } else if (edited.action === 'drop' && original.action === 'drop') {
        if (edited.path !== original.path) return true
      } else if (edited.action === 'rename' && original.action === 'rename') {
        if (edited.from !== original.from || edited.to !== original.to) return true
      } else if (edited.action === 'regex_replace' && original.action === 'regex_replace') {
        if (
          edited.path !== original.path
          || edited.pattern !== (original.pattern ?? '')
          || edited.replacement !== (original.replacement ?? '')
          || edited.retainPattern !== retainsEndpointSecret(original.pattern, original.has_pattern)
          || edited.retainReplacement !== retainsEndpointSecret(original.replacement, original.has_replacement)
          || edited.flags !== (original.flags ?? '')
          || edited.count !== (original.count === undefined || original.count === null ? '' : String(original.count))
        ) return true
      }
      if (!conditionEquals(edited.condition, conditionToEditable(original.condition))) return true
    }
    return false
  }

  function hasRulePanelChanges(endpoint: ProviderEndpoint): boolean {
    return hasRulesChanges(endpoint)
      || hasBodyRulesChanges(endpoint)
      || hasResponseHeaderRulesChanges(endpoint)
      || (isEndpointRulesJsonMode(endpoint.id) && endpointRulesJsonDirty.value[endpoint.id] === true)
  }

  // Validation helpers
  function reservedHeaderRuleError(raw: string, kind: HeaderRuleKind): string | null {
    const name = raw.trim().toLowerCase()
    if (!name) return null
    if (kind === 'header') return RESERVED_HEADERS.has(name) ? `"${raw}" ${t('lite.textc76cb1ad')}` : null
    return RESERVED_RESPONSE_HEADERS.has(name) ? `"${raw}" ${t('lite.texte3bd8083')}` : null
  }

  function reservedBodyRuleFieldError(rawPath: string): string | null {
    const topField = bodyRuleTopLevelField(rawPath)
    return topField && RESERVED_BODY_FIELDS.has(topField) ? `"${topField}" ${t('lite.texta7968120')}` : null
  }

  function validateHeaderName(
    rules: EditableRule[],
    kind: HeaderRuleKind,
    name: string,
    index: number,
    field: 'key' | 'from' | 'to',
  ): string | null {
    const trimmed = name.trim().toLowerCase()
    if (!trimmed) return null
    const reservedErr = reservedHeaderRuleError(name, kind)
    if (reservedErr) return reservedErr
    if (rules[index] && !rules[index].enabled) return null

    const matchDrop = !(kind === 'header' && field === 'to')
    const duplicate = rules.findIndex((r, i) => i !== index && r.enabled && (
      ((r.action === 'set' || (matchDrop && r.action === 'drop')) && r.key.trim().toLowerCase() === trimmed) ||
      (r.action === 'rename' && (field === 'from' ? r.from : r.to).trim().toLowerCase() === trimmed)
    ))
    if (duplicate >= 0) {
      if (kind === 'response') return field === 'from' ? '该响应头已被其他规则处理' : '响应头名称重复'
      return field === 'from' ? t('lite.textc8efdf91') : t('lite.text685fa762')
    }
    return null
  }

  function getHeaderValidationErrorForKind(endpointId: string, kind: HeaderRuleKind): string | null {
    const rules = getHeaderRuleList(endpointId, kind)
    for (let i = 0; i < rules.length; i++) {
      const rule = rules[i]
      if (!rule.enabled) continue
      const prefix = kind === 'header'
        ? (locale.value === 'en-US' ? `Header rule ${i + 1}: ` : `第 ${i + 1} 条请求头规则：`)
        : (locale.value === 'en-US' ? `Response header rule ${i + 1}: ` : `第 ${i + 1} 条响应头规则：`)
      if (rule.action === 'set' || rule.action === 'drop') {
        const err = validateHeaderName(rules, kind, rule.key, i, 'key')
        if (err) return `${prefix}${err}`
      } else if (rule.action === 'rename') {
        const err = validateHeaderName(rules, kind, rule.from, i, 'from')
          || validateHeaderName(rules, kind, rule.to, i, 'to')
        if (err) return `${prefix}${err}`
      }
      const conditionErr = validateEditableCondition(rule.condition)
      if (conditionErr) return `${prefix}${conditionErr}`
    }
    return null
  }

  function validateBodyRulePath(
    rules: EditableBodyRule[],
    rawPath: string,
    index: number,
    field: 'path' | 'from' | 'to',
  ): string | null {
    const raw = rawPath.trim()
    if (!raw) return null
    const parts = field === 'path'
      ? (() => {
          const dotPart = raw.includes('[') ? raw.slice(0, raw.indexOf('[')) : raw
          return dotPart ? parseBodyRulePathParts(dotPart) : [raw.split('[')[0] || raw]
        })()
      : parseBodyRulePathParts(raw)
    if (!parts) return field === 'path' ? t('lite.textd0de4bf0') : t('lite.text60046e27')

    const reservedErr = reservedBodyRuleFieldError(raw)
    if (reservedErr) return reservedErr

    const currentRule = rules[index]
    if (currentRule && !currentRule.enabled) return null
    const normalized = raw.toLowerCase()
    const matchDrop = field !== 'to'
    // 任意一方启用了条件，则不视为冲突（条件可能互斥，真正冲突在运行时处理）
    const duplicate = rules.findIndex((r, i) => i !== index && r.enabled && !currentRule?.condition && !r.condition && (
      ((r.action === 'set' || (matchDrop && r.action === 'drop')) && r.path.trim().toLowerCase() === normalized) ||
      (r.action === 'rename' && (field === 'from' ? r.from : r.to).trim().toLowerCase() === normalized)
    ))
    if (duplicate >= 0) return field === 'from' ? t('lite.text695f0571') : t('lite.text9adb5f91')
    return null
  }

  function validateBodySetValue(rule: EditableBodyRule): string | null {
    if (rule.action !== 'set' && rule.action !== 'append' && rule.action !== 'insert') return null
    const raw = rule.value.trim()
    if (!raw) return t('lite.text1f88f683')
    try {
      JSON.parse(prepareValueForJsonParse(raw))
    } catch (err: unknown) {
      const msg = err instanceof Error ? err.message : String(err)
      return locale.value === 'en-US' ? `JSON format error: ${msg}` : `JSON 格式错误：${msg}`
    }
    return null
  }

  function getBodyValidationErrorForEndpoint(endpointId: string): string | null {
    const rules = getEndpointEditBodyRules(endpointId)
    for (let i = 0; i < rules.length; i++) {
      const rule = rules[i]
      if (!rule.enabled) continue
      const prefix = locale.value === 'en-US' ? `Body rule ${i + 1}: ` : `第 ${i + 1} 条请求体规则：`
      if (rule.action === 'rename') {
        const err = validateBodyRulePath(rules, rule.from, i, 'from')
          || validateBodyRulePath(rules, rule.to, i, 'to')
        if (err) return `${prefix}${err}`
      } else {
        const pathErr = validateBodyRulePath(rules, rule.path, i, 'path')
        if (pathErr) return `${prefix}${pathErr}`
        if (rule.action === 'insert') {
          const indexStr = rule.index.trim()
          if (!indexStr) return `${prefix}${t('lite.textce11e2ac')}`
          if (!isStrictIntegerString(indexStr)) return `${prefix}${t('lite.text338beae1')}`
        }
        if (rule.action === 'set' || rule.action === 'append' || rule.action === 'insert') {
          const valueErr = validateBodySetValue(rule)
          if (valueErr) return `${prefix}${valueErr}`
        } else if (rule.action === 'regex_replace') {
          if (!rule.retainPattern) {
            if (!rule.pattern.trim()) return `${prefix}${t('lite.textf42f4f12')}`
            try {
              new RegExp(rule.pattern.trim())
            } catch (err: unknown) {
              const message = err instanceof Error ? err.message : String(err)
              return locale.value === 'en-US'
                ? `${prefix}Invalid regular expression: ${message}`
                : `${prefix}正则表达式无效：${message}`
            }
          }
          for (const f of rule.flags.trim()) {
            if (!VALID_REGEX_FLAGS.has(f)) return `${prefix}${t('lite.textf8de52b6')}: ${f}`
          }
          const count = rule.count.trim()
          if (count && !isStrictNonNegativeIntegerString(count)) return `${prefix}${t('lite.text24589dfb')}`
        }
      }
      const conditionErr = validateEditableCondition(rule.condition)
      if (conditionErr) return `${prefix}${conditionErr}`
    }
    return null
  }

  function getRegexPatternValidationTip(rule: EditableBodyRule): string {
    const validation = getRegexPatternValidation(rule)
    if (validation === null) return t('lite.textcd51f505')
    if (validation === true) return t('lite.text8b421e8f')
    try {
      new RegExp(rule.pattern.trim())
      return t('lite.text29552584')
    } catch (err: unknown) {
      return err instanceof Error ? err.message : String(err)
    }
  }

  function getBodySetValueValidationTip(rule: EditableBodyRule): string {
    const validation = getBodySetValueValidation(rule)
    if (validation === null) return t('lite.textd3bca7b4')
    if (validation === true) {
      const parsed = restoreOriginalPlaceholder(JSON.parse(prepareValueForJsonParse(rule.value.trim())))
      const type = Array.isArray(parsed) ? t('lite.text6bc9a995')
        : typeof parsed === 'object' && parsed !== null ? t('lite.text539cb3b0')
          : typeof parsed === 'string' ? t('lite.text4dc9621a')
            : typeof parsed === 'number' ? t('lite.text7a4dc825')
              : typeof parsed === 'boolean' ? t('lite.texta091ff14') : 'null'
      return `${t('lite.text7e64b98f')} (${type})`
    }
    try {
      JSON.parse(prepareValueForJsonParse(rule.value.trim()))
      return ''
    } catch (err: unknown) {
      return err instanceof Error ? err.message : String(err)
    }
  }

  // JSON mode validation & draft sync
  function formatJsonRuleError(label: string, index: number, message: string): string {
    return locale.value === 'en-US'
      ? `${label} entry ${index + 1}: ${message}`
      : `${label}第 ${index + 1} 条：${message}`
  }

  function readJsonRulesArray(root: Record<string, unknown>, key: keyof EndpointRulesJsonPayload): { value: unknown[]; error: string | null } {
    const raw = root[key]
    if (raw === undefined || raw === null) return { value: [], error: null }
    if (!Array.isArray(raw)) return { value: [], error: `${key} ${t('lite.textdc00515c')}` }
    return { value: raw, error: null }
  }

  function validateJsonConditionShape(condition: Record<string, unknown>, label: string): string | null {
    for (const groupKey of ['all', 'any'] as const) {
      if (Object.prototype.hasOwnProperty.call(condition, groupKey)) {
        const list = condition[groupKey]
        if (!Array.isArray(list)) return `${label}.${groupKey} ${t('lite.textae5def43')}`
        for (let i = 0; i < list.length; i++) {
          if (!isJsonObject(list[i])) return `${label}.${groupKey}[${i}] ${t('lite.text390e8da1')}`
          const err = validateJsonConditionShape(list[i] as Record<string, unknown>, `${label}.${groupKey}[${i}]`)
          if (err) return err
        }
        return null
      }
    }
    if (typeof condition.path !== 'string') return `${label}.path ${t('lite.text49ab0337')}`
    if (typeof condition.op !== 'string' || !CONDITION_JSON_OPS.has(condition.op)) return `${label}.op ${t('lite.texteb645ab4')}`
    if (condition.source !== undefined && (typeof condition.source !== 'string' || !CONDITION_JSON_SOURCES.has(condition.source))) {
      return `${label}.source ${t('lite.texteb645ab4')}`
    }
    return null
  }

  function validateJsonCondition(rule: Record<string, unknown>, label: string, index: number): string | null {
    const raw = rule.condition
    if (raw === undefined || raw === null) return null
    if (!isJsonObject(raw)) return formatJsonRuleError(label, index, 'condition 必须是对象')
    const shapeError = validateJsonConditionShape(raw, formatJsonRuleError(label, index, 'condition'))
    if (shapeError) return shapeError
    const err = validateEditableCondition(conditionToEditable(raw as unknown as BodyRule['condition']))
    return err ? formatJsonRuleError(label, index, err) : null
  }

  function requireJsonString(rule: Record<string, unknown>, key: string, label: string, index: number): string | null {
    return typeof rule[key] === 'string' ? null : formatJsonRuleError(label, index, `${key} ${t('lite.text49ab0337')}`)
  }

  function validateHeaderRuleJson(rule: unknown, label: string, index: number, kind: HeaderRuleKind): string | null {
    if (!isJsonObject(rule)) return formatJsonRuleError(label, index, '必须是对象')
    if (rule.enabled !== undefined && typeof rule.enabled !== 'boolean') return formatJsonRuleError(label, index, 'enabled 必须是布尔值')
    const { action } = rule
    if (action !== 'set' && action !== 'drop' && action !== 'rename') return formatJsonRuleError(label, index, 'action 必须是 set/drop/rename')
    if (action === 'set' || action === 'drop') {
      return requireJsonString(rule, 'key', label, index)
        || reservedHeaderRuleError(rule.key as string, kind)
        || (action === 'set' ? requireJsonString(rule, 'value', label, index) : null)
        || validateJsonCondition(rule, label, index)
    }
    return requireJsonString(rule, 'from', label, index)
      || requireJsonString(rule, 'to', label, index)
      || reservedHeaderRuleError(rule.from as string, kind)
      || reservedHeaderRuleError(rule.to as string, kind)
      || validateJsonCondition(rule, label, index)
  }

  function validateBodyRuleJson(rule: unknown, label: string, index: number): string | null {
    if (!isJsonObject(rule)) return formatJsonRuleError(label, index, '必须是对象')
    if (rule.enabled !== undefined && typeof rule.enabled !== 'boolean') return formatJsonRuleError(label, index, 'enabled 必须是布尔值')
    const action = typeof rule.action === 'string' ? rule.action : ''
    if (!BODY_RULE_JSON_ACTIONS.has(action)) return formatJsonRuleError(label, index, 'action 无效')
    if (action === 'rename') {
      return requireJsonString(rule, 'from', label, index)
        || requireJsonString(rule, 'to', label, index)
        || reservedBodyRuleFieldError(rule.from as string)
        || reservedBodyRuleFieldError(rule.to as string)
        || validateJsonCondition(rule, label, index)
    }
    const pathErr = requireJsonString(rule, 'path', label, index) || reservedBodyRuleFieldError(rule.path as string)
    if (pathErr) return pathErr
    if (action === 'insert' && !Number.isInteger(rule.index)) return formatJsonRuleError(label, index, 'index 必须是整数')
    if ((action === 'set' || action === 'append' || action === 'insert') && !Object.prototype.hasOwnProperty.call(rule, 'value')) {
      return formatJsonRuleError(label, index, 'value 不能为空')
    }
    if (action === 'regex_replace') {
      const patternErr = requireJsonString(rule, 'pattern', label, index)
      if (patternErr) return patternErr
      if (typeof rule.replacement !== 'string') return formatJsonRuleError(label, index, 'replacement 必须是字符串')
      if (rule.flags !== undefined && typeof rule.flags !== 'string') return formatJsonRuleError(label, index, 'flags 必须是字符串')
      if (rule.count !== undefined && !Number.isInteger(rule.count)) return formatJsonRuleError(label, index, 'count 必须是整数')
    }
    return validateJsonCondition(rule, label, index)
  }

  function parseEndpointRulesJsonDraft(draft: string): { value: EndpointRulesJsonPayload | null; error: string | null } {
    const raw = draft.trim()
    if (!raw) return { value: { header_rules: [], body_rules: [], response_header_rules: [] }, error: null }
    let parsed: unknown
    try {
      parsed = JSON.parse(raw)
    } catch (error: unknown) {
      return { value: null, error: error instanceof Error ? error.message : t('lite.text6d4c12f2') }
    }
    if (!isJsonObject(parsed)) return { value: null, error: t('lite.textaabffc6f') }

    const header = readJsonRulesArray(parsed, 'header_rules')
    if (header.error) return { value: null, error: header.error }
    const body = readJsonRulesArray(parsed, 'body_rules')
    if (body.error) return { value: null, error: body.error }
    const response = readJsonRulesArray(parsed, 'response_header_rules')
    if (response.error) return { value: null, error: response.error }

    for (let i = 0; i < header.value.length; i++) {
      const error = validateHeaderRuleJson(header.value[i], 'header_rules ', i, 'header')
      if (error) return { value: null, error }
    }
    for (let i = 0; i < body.value.length; i++) {
      const error = validateBodyRuleJson(body.value[i], 'body_rules ', i)
      if (error) return { value: null, error }
    }
    for (let i = 0; i < response.value.length; i++) {
      const error = validateHeaderRuleJson(response.value[i], 'response_header_rules ', i, 'response')
      if (error) return { value: null, error }
    }
    return {
      value: {
        header_rules: header.value as HeaderRule[],
        body_rules: body.value as BodyRule[],
        response_header_rules: response.value as HeaderRule[],
      },
      error: null,
    }
  }

  function isEndpointRulesJsonMode(endpointId: string): boolean {
    return endpointRulesJsonMode.value[endpointId] === true
  }

  function buildEndpointRulesJsonPayload(endpointId: string): EndpointRulesJsonPayload {
    const state = ensureEndpointEditState(endpointId)
    return {
      header_rules: state ? (rulesToHeaderRules(state.rules) ?? []) : [],
      body_rules: state ? (rulesToBodyRules(state.bodyRules) ?? []) : [],
      response_header_rules: state ? (rulesToHeaderRules(state.responseRules) ?? []) : [],
    }
  }

  function refreshEndpointRulesJsonDraft(endpointId: string) {
    endpointRulesJsonDraft.value[endpointId] = stringifyEndpointRulesJsonPayload(buildEndpointRulesJsonPayload(endpointId))
    endpointRulesJsonError.value[endpointId] = null
    endpointRulesJsonDirty.value[endpointId] = false
  }

  function enterEndpointRulesJsonMode(endpoint: ProviderEndpoint) {
    ensureEndpointEditState(endpoint.id)
    refreshEndpointRulesJsonDraft(endpoint.id)
    endpointRulesJsonMode.value[endpoint.id] = true
    endpointRulesExpanded.value[endpoint.id] = true
  }

  function applyEndpointRulesJsonDraft(
    endpointId: string,
    applyOptions: { notify?: boolean; notifyError?: boolean } = {},
  ): boolean {
    const notifyError = applyOptions.notifyError !== false
    const parsed = parseEndpointRulesJsonDraft(endpointRulesJsonDraft.value[endpointId] ?? '')
    if (!parsed.value) {
      endpointRulesJsonError.value[endpointId] = parsed.error
      if (notifyError) showError(parsed.error || '规则 JSON 无效')
      return false
    }
    const state = ensureEndpointEditState(endpointId)
    if (!state) {
      endpointRulesJsonError.value[endpointId] = t('lite.text3bf34d71')
      if (notifyError) showError(t('lite.text3bf34d71'))
      return false
    }

    state.rules = editableHeaderRulesFromRules(parsed.value.header_rules)
    state.bodyRules = editableBodyRulesFromRules(parsed.value.body_rules)
    state.responseRules = editableHeaderRulesFromRules(parsed.value.response_header_rules)
    clearSelectOpenForEndpoint(endpointId)
    clearRuleDragState(endpointId)

    const validationError = getHeaderValidationErrorForKind(endpointId, 'header')
      || getHeaderValidationErrorForKind(endpointId, 'response')
      || getBodyValidationErrorForEndpoint(endpointId)
    if (validationError) {
      endpointRulesJsonError.value[endpointId] = validationError
      if (notifyError) showError(validationError)
      return false
    }

    endpointRulesJsonDraft.value[endpointId] = stringifyEndpointRulesJsonPayload(parsed.value)
    endpointRulesJsonError.value[endpointId] = null
    endpointRulesJsonDirty.value[endpointId] = false
    if (applyOptions.notify !== false) success(t('lite.text44a15019'))
    return true
  }

  function toggleEndpointRulesJsonMode(endpoint: ProviderEndpoint) {
    if (isEndpointRulesJsonMode(endpoint.id)) {
      if (endpointRulesJsonDirty.value[endpoint.id] && !applyEndpointRulesJsonDraft(endpoint.id, { notify: false })) return
      endpointRulesJsonMode.value[endpoint.id] = false
      return
    }
    enterEndpointRulesJsonMode(endpoint)
  }

  function getEndpointRulesJsonDraft(endpoint: ProviderEndpoint): string {
    if (endpointRulesJsonDraft.value[endpoint.id] === undefined) {
      endpointRulesJsonDraft.value[endpoint.id] = stringifyEndpointRulesJsonPayload(buildEndpointRulesJsonPayload(endpoint.id))
    }
    return endpointRulesJsonDraft.value[endpoint.id]
  }

  function updateEndpointRulesJsonDraft(endpointId: string, value: string) {
    endpointRulesJsonDraft.value[endpointId] = value
    endpointRulesJsonDirty.value[endpointId] = true
    endpointRulesJsonError.value[endpointId] = null
  }

  function formatEndpointRulesJson(endpointId: string) {
    const currentDraft = endpointRulesJsonDraft.value[endpointId] ?? ''
    const parsed = parseEndpointRulesJsonDraft(currentDraft)
    if (!parsed.value) {
      endpointRulesJsonError.value[endpointId] = parsed.error
      return
    }
    const formattedDraft = stringifyEndpointRulesJsonPayload(parsed.value)
    endpointRulesJsonDraft.value[endpointId] = formattedDraft
    endpointRulesJsonError.value[endpointId] = null
    if (formattedDraft !== currentDraft) endpointRulesJsonDirty.value[endpointId] = true
  }

  function resetEndpointChanges(endpoint: ProviderEndpoint) {
    endpointEditStates.value[endpoint.id] = initEndpointEditState(endpoint)
    if (isEndpointRulesJsonMode(endpoint.id)) {
      refreshEndpointRulesJsonDraft(endpoint.id)
    } else {
      endpointRulesJsonError.value[endpoint.id] = null
      endpointRulesJsonDirty.value[endpoint.id] = false
    }
  }

  function resetAllRuleUiState() {
    bodyRuleHelpOpenEndpointId.value = null
    openSelectKey.value = null
    dragState.value = null
    endpointRulesJsonMode.value = {}
    endpointRulesJsonDraft.value = {}
    endpointRulesJsonError.value = {}
    endpointRulesJsonDirty.value = {}
  }

  return {
    endpointEditStates,
    endpointRulesExpanded,
    endpointRulesJsonMode,
    endpointRulesJsonDraft,
    endpointRulesJsonError,
    endpointRulesJsonDirty,
    bodyRuleHelpOpenEndpointId,
    setBodyRuleHelpOpen,
    setRulesExpanded,
    ruleSelectKey,
    isSelectOpen,
    setSelectOpen,
    initEndpointEditState,
    getEndpointEditState,
    ensureEndpointEditState,
    getEndpointEditRules,
    getEndpointEditResponseRules,
    getEndpointEditBodyRules,
    updateEndpointField,
    addEndpointRule,
    removeEndpointRule,
    updateRuleEnabled,
    updateHeaderRuleAction,
    updateHeaderRuleField,
    updateBodyRuleAction,
    updateBodyRuleField,
    toggleRuleCondition,
    updateRuleCondition,
    clearRuleCondition,
    isRuleDragging,
    isRuleDragOver,
    handleRuleDragStart,
    handleRuleDragOver,
    handleRuleDragLeave,
    handleRuleDrop,
    handleRuleDragEnd,
    getRuleCount,
    getTotalRulesCount,
    hasUrlChanges,
    hasRulesChanges,
    hasResponseHeaderRulesChanges,
    hasBodyRulesChanges,
    hasRulePanelChanges,
    getHeaderValidationErrorForKind,
    getBodyValidationErrorForEndpoint,
    getRegexPatternValidationTip,
    getBodySetValueValidationTip,
    isEndpointRulesJsonMode,
    refreshEndpointRulesJsonDraft,
    enterEndpointRulesJsonMode,
    applyEndpointRulesJsonDraft,
    toggleEndpointRulesJsonMode,
    getEndpointRulesJsonDraft,
    updateEndpointRulesJsonDraft,
    formatEndpointRulesJson,
    resetEndpointChanges,
    resetAllRuleUiState,
  }
}

export type EndpointRuleEditor = ReturnType<typeof useEndpointRuleEditor>
