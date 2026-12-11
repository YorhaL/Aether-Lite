import { getI18nLocale, translate as t, type MessageKey } from '@/i18n'
import type { BodyRule, BodyRuleCondition, BodyRuleConditionOp, HeaderRule, ProviderEndpoint } from '@/api/endpoints'

// ---------- conditions ----------
export type ConditionSource = 'body' | 'original' | 'request_headers'
export type ConditionGroupMode = 'all' | 'any'
export interface ConditionLeaf { kind: 'leaf'; path: string; op: BodyRuleConditionOp; value: string; retainValue: boolean; source: ConditionSource }
export interface ConditionGroup { kind: 'group'; mode: ConditionGroupMode; children: ConditionNode[] }
export type ConditionNode = ConditionLeaf | ConditionGroup

const OP_LABELS: Array<[BodyRuleConditionOp, MessageKey]> = [
  ['eq', 'ui.equals'], ['neq', 'ui.doesNotEqual'], ['gt', 'ui.greaterThan'], ['lt', 'ui.lessThan'],
  ['gte', 'ui.greaterThanOrEqualTo'], ['lte', 'ui.lessThanOrEqualTo'], ['starts_with', 'ui.startsWith'],
  ['ends_with', 'ui.endsWith'], ['contains', 'ui.contains'], ['matches', 'ui.regexMatch'], ['exists', 'ui.exists'],
  ['not_exists', 'ui.doesNotExist'], ['in', 'ui.inList'], ['type_is', 'ui.typeIs'],
]
export const CONDITION_OP_OPTIONS = OP_LABELS.map(([value, key]) => ({ value, get label() { return t(key) } }))

const SECRET = '***'
const en = () => getI18nLocale() === 'en-US'
const retains = (value: unknown, marker: unknown) => marker === true && value === SECRET
const marker = (key: 'has_value' | 'has_pattern' | 'has_replacement', retained: boolean, value: unknown) =>
  retained && value === SECRET ? { [key]: true } : {}
const isObj = (v: unknown): v is Record<string, unknown> => v !== null && typeof v === 'object' && !Array.isArray(v)
const errorText = (e: unknown) => e instanceof Error ? e.message : String(e)
const parseLoose = (raw: string): unknown => { try { return JSON.parse(raw) } catch { return raw } }

export const conditionLeaf = (): ConditionLeaf => ({ kind: 'leaf', path: '', op: 'eq', value: '', retainValue: false, source: 'body' })
export const conditionGroup = (mode: ConditionGroupMode = 'all', children: ConditionNode[] = [conditionLeaf()]): ConditionGroup =>
  ({ kind: 'group', mode, children })
export const needsConditionValue = (op: BodyRuleConditionOp) => op !== 'exists' && op !== 'not_exists'

export function conditionToEditable(c?: BodyRuleCondition | null): ConditionNode | null {
  if (!c) return null
  if ('all' in c) return conditionGroup('all', c.all.map(x => conditionToEditable(x) ?? conditionLeaf()))
  if ('any' in c) return conditionGroup('any', c.any.map(x => conditionToEditable(x) ?? conditionLeaf()))
  const source = (c as { source?: unknown }).source
  return {
    kind: 'leaf', path: c.path || '', op: c.op || 'eq',
    value: c.value === undefined ? '' : typeof c.value === 'string' ? c.value : JSON.stringify(c.value),
    retainValue: retains(c.value, c.has_value),
    source: source === 'request_headers' || source === 'headers' ? 'request_headers' : source === 'original' ? 'original' : 'body',
  }
}

export function conditionToApi(node: ConditionNode | null): BodyRuleCondition | undefined {
  if (!node) return undefined
  if (node.kind === 'group') {
    const children = node.children.map(conditionToApi).filter((c): c is BodyRuleCondition => !!c)
    if (!children.length) return undefined
    return node.mode === 'all' ? { all: children } : { any: children }
  }
  const path = node.path.trim()
  if (!path) return undefined
  const base = { path, op: node.op, ...(node.source === 'body' ? {} : { source: node.source }) }
  if (!needsConditionValue(node.op)) return base
  const raw = node.value.trim()
  return { ...base, value: raw ? parseLoose(raw) : '', ...marker('has_value', node.retainValue, raw) }
}

const TYPE_IS_VALUES = ['string', 'number', 'boolean', 'array', 'object', 'null']

export function conditionError(node: ConditionNode | null): string | null {
  if (!node) return null
  if (node.kind === 'group') {
    if (!node.children.length) return t('ui.aConditionGroupRequiresAtLeastOneCondition')
    for (const [i, child] of node.children.entries()) {
      const err = conditionError(child)
      if (err) return t('providers.migration.childCondition774c00', { value: String(i + 1), value_2: err })
    }
    return null
  }
  if (!node.path.trim()) return t('ui.conditionPathIsRequired')
  if (!needsConditionValue(node.op) || node.retainValue) return null
  const raw = node.value.trim()
  const v = raw ? parseLoose(raw) : raw
  switch (node.op) {
    case 'gt': case 'lt': case 'gte': case 'lte':
      return typeof v === 'number' && !Number.isNaN(v) ? null : t('ui.enterANumberForNumericConditions')
    case 'starts_with': case 'ends_with':
      return typeof v === 'string' ? null : t('ui.theConditionValueMustBeAString')
    case 'matches': {
      if (typeof v !== 'string' || !v) return t('ui.aRegularExpressionIsRequired')
      const err = regexError(v)
      return err && t('providers.migration.invalidRegularExpressionb25ec5', { value: err })
    }
    case 'in': return Array.isArray(v) ? null : t('ui.theValueForAnInConditionMustBeAJson')
    case 'type_is':
      return typeof v === 'string' && TYPE_IS_VALUES.includes(v) ? null : t('ui.typeIsSupportsOnlyStringNumberBooleanArrayObjectOr')
    default: return null
  }
}

function regexError(pattern: string): string | null {
  try { new RegExp(pattern); return null } catch (e) { return errorText(e) }
}

// ---------- rules ----------
export type RuleKind = 'header' | 'response' | 'body'
export type RuleAction = 'set' | 'drop' | 'rename' | 'append' | 'insert' | 'regex_replace'
export type RuleField = 'path' | 'value' | 'from' | 'to' | 'index' | 'pattern' | 'replacement' | 'flags' | 'count'
/** One editable shape for header and body rules; header rules keep their key in `path`. */
export type EditableRule = Record<RuleField, string> & Record<'enabled' | 'retainValue' | 'retainPattern' | 'retainReplacement', boolean>
  & { action: RuleAction; condition: ConditionNode | null }
export type RulesPayload = { header_rules: HeaderRule[]; body_rules: BodyRule[]; response_header_rules: HeaderRule[] }

export const RULE_KINDS: RuleKind[] = ['header', 'response', 'body']
export const PAYLOAD_KEY = { header: 'header_rules', body: 'body_rules', response: 'response_header_rules' } as const
export const ACTIONS: Record<RuleKind, RuleAction[]> = {
  header: ['set', 'drop', 'rename'], response: ['set', 'drop', 'rename'], body: ['set', 'drop', 'rename', 'append', 'insert', 'regex_replace'],
}
/** Fields that must be non-empty for a rule to count (and be sent). */
const REQUIRED: Record<RuleAction, RuleField[]> = {
  set: ['path'], drop: ['path'], rename: ['from', 'to'], append: ['path'], insert: ['path', 'index'], regex_replace: ['path', 'pattern'],
}
export const hasJsonValue = (r: EditableRule) => r.action === 'set' || r.action === 'append' || r.action === 'insert'
export const isRuleEffective = (r: EditableRule) => REQUIRED[r.action].every(f => r[f].trim())
const INT = /^-?\d+$/
const UINT = /^\d+$/
const REGEX_FLAGS = ['i', 'm', 's']

export function emptyRule(action: RuleAction = 'set', keep?: Pick<EditableRule, 'enabled' | 'condition'>): EditableRule {
  return {
    action, enabled: true, path: '', value: '', from: '', to: '', index: '', pattern: '', replacement: '', flags: '', count: '',
    retainValue: false, retainPattern: false, retainReplacement: false, condition: null, ...keep,
  }
}

const str = (v: unknown) => v === undefined || v === null ? '' : String(v)
const jsonText = (v: unknown) => { try { return JSON.stringify(v) ?? '' } catch { return String(v) } }

export function rulesToEditable(rules: unknown, kind: RuleKind): EditableRule[] {
  if (!Array.isArray(rules)) return []
  return rules.filter(r => ACTIONS[kind].includes(r?.action)).map((r: Record<string, unknown>) => ({
    ...emptyRule(r.action as RuleAction),
    enabled: r.enabled !== false,
    path: str(kind === 'body' ? r.path : r.key),
    value: r.action === 'drop' || r.action === 'rename' || r.value === undefined ? '' : kind === 'body' ? jsonText(r.value) : str(r.value),
    from: str(r.from), to: str(r.to), index: str(r.index), pattern: str(r.pattern),
    replacement: str(r.replacement), flags: str(r.flags), count: str(r.count),
    retainValue: retains(r.value, r.has_value),
    retainPattern: retains(r.pattern, r.has_pattern),
    retainReplacement: retains(r.replacement, r.has_replacement),
    condition: conditionToEditable(r.condition as BodyRuleCondition | undefined),
  }))
}

// {{$original}} may appear bare, quoted, or inside a string; swap in a sentinel so JSON.parse can validate it.
const ORIGINAL = '{{$original}}'
const SENTINEL = '__AETHER_ORIGINAL__'

function parseBodyValue(raw: string): unknown {
  let text = raw.replaceAll(ORIGINAL, SENTINEL)
  try { JSON.parse(text) } catch {
    let out = ''
    let inStr = false
    for (let i = 0; i < text.length; i++) {
      const ch = text[i]
      if (inStr && ch === '\\') { out += ch + (text[++i] ?? ''); continue }
      if (ch === '"') inStr = !inStr
      if (!inStr && text.startsWith(SENTINEL, i)) { out += `"${SENTINEL}"`; i += SENTINEL.length - 1; continue }
      out += ch
    }
    text = out
  }
  return restoreOriginal(JSON.parse(text))
}

function restoreOriginal(v: unknown): unknown {
  if (typeof v === 'string') return v.replaceAll(SENTINEL, ORIGINAL)
  if (Array.isArray(v)) return v.map(restoreOriginal)
  if (isObj(v)) return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, restoreOriginal(x)]))
  return v
}

function ruleToApi(r: EditableRule, kind: RuleKind): Record<string, unknown> | null {
  if (!isRuleEffective(r) || (r.action === 'insert' && !INT.test(r.index.trim()))) return null
  const out: Record<string, unknown> = { action: r.action }
  if (r.action === 'rename') Object.assign(out, { from: r.from.trim(), to: r.to.trim() })
  else out[kind === 'body' ? 'path' : 'key'] = r.path.trim()
  if (r.action === 'insert') out.index = parseInt(r.index.trim(), 10)
  if (hasJsonValue(r)) {
    let value: unknown = r.value
    if (kind === 'body') { try { value = parseBodyValue(r.value.trim()) } catch { value = r.value } }
    Object.assign(out, { value, ...marker('has_value', r.retainValue, value) })
  }
  if (r.action === 'regex_replace') {
    Object.assign(out, {
      pattern: r.pattern, replacement: r.replacement,
      ...marker('has_pattern', r.retainPattern, r.pattern),
      ...marker('has_replacement', r.retainReplacement, r.replacement),
      ...(r.flags.trim() ? { flags: r.flags.trim() } : {}),
      ...(UINT.test(r.count.trim()) ? { count: parseInt(r.count.trim(), 10) } : {}),
    })
  }
  const condition = conditionToApi(r.condition)
  return { ...out, ...(r.enabled ? {} : { enabled: false }), ...(condition ? { condition } : {}) }
}

export function rulesToApi<T = HeaderRule | BodyRule>(rules: EditableRule[], kind: RuleKind): T[] | null {
  const out = rules.map(r => ruleToApi(r, kind)).filter(Boolean) as T[]
  return out.length ? out : null
}

const snapshot = (rules: EditableRule[]) => JSON.stringify(rules.filter(isRuleEffective))

export function setRuleField(rule: EditableRule, field: RuleField, value: string) {
  rule[field] = value
  if (field === 'value') rule.retainValue = false
  if (field === 'pattern') rule.retainPattern = false
  if (field === 'replacement') rule.retainReplacement = false
}

// ---------- validation ----------
// Backend protects the same keys; auth / protocol headers and stream cannot be rewritten.
const RESERVED: Record<RuleKind, string[]> = {
  header: ['authorization', 'x-api-key', 'x-goog-api-key', 'content-type', 'content-length', 'host', 'proxy-authorization'], response: ['content-length'], body: ['stream'],
}
const RESERVED_MSG: Record<RuleKind, MessageKey> = { header: 'lite.textc76cb1ad', response: 'lite.texte3bd8083', body: 'lite.texta7968120' }

/** Split a dotted body path (`\.` escapes a literal dot); null when a segment is empty. */
function pathParts(raw: string): string[] | null {
  const parts = raw.replace(/\\\./g, '\0').split('.').map(p => p.replaceAll('\0', '.'))
  return parts.every(Boolean) ? parts : null
}

function reservedError(raw: string, kind: RuleKind): string | null {
  const name = kind === 'body'
    ? pathParts(raw.trim().split('[')[0] || raw.trim())?.[0]?.trim().toLowerCase()
    : raw.trim().toLowerCase()
  return name && RESERVED[kind].includes(name) ? `"${kind === 'body' ? name : raw}" ${t(RESERVED_MSG[kind])}` : null
}

function nameError(rules: EditableRule[], i: number, field: 'path' | 'from' | 'to', kind: RuleKind): string | null {
  const raw = rules[i][field].trim()
  if (!raw) return null
  const head = field === 'path' ? raw.split('[')[0] : raw
  if (kind === 'body' && head && !pathParts(head)) return t(field === 'path' ? 'lite.textd0de4bf0' : 'lite.text60046e27')
  const reserved = reservedError(raw, kind)
  if (reserved) return reserved
  const name = raw.toLowerCase()
  const matchDrop = field !== 'to' || kind === 'response'
  const duplicate = rules.some((r, j) => j !== i && r.enabled
    && !(kind === 'body' && (r.condition || rules[i].condition))
    && (((r.action === 'set' || (matchDrop && r.action === 'drop')) && r.path.trim().toLowerCase() === name)
      || (r.action === 'rename' && (field === 'from' ? r.from : r.to).trim().toLowerCase() === name)))
  if (!duplicate) return null
  if (kind === 'response') return field === 'from' ? '该响应头已被其他规则处理' : '响应头名称重复'
  if (kind === 'header') return t(field === 'from' ? 'lite.textc8efdf91' : 'lite.text685fa762')
  return t(field === 'from' ? 'lite.text695f0571' : 'lite.text9adb5f91')
}

function bodyRuleError(r: EditableRule): string | null {
  if (r.action === 'insert') {
    if (!r.index.trim()) return t('lite.textce11e2ac')
    if (!INT.test(r.index.trim())) return t('lite.text338beae1')
  }
  if (hasJsonValue(r)) {
    if (!r.value.trim()) return t('lite.text1f88f683')
    try { parseBodyValue(r.value.trim()) } catch (e) { return `${en() ? 'JSON format error: ' : 'JSON 格式错误：'}${errorText(e)}` }
  }
  if (r.action === 'regex_replace') {
    if (!r.retainPattern) {
      if (!r.pattern.trim()) return t('lite.textf42f4f12')
      const err = regexError(r.pattern.trim())
      if (err) return `${en() ? 'Invalid regular expression: ' : '正则表达式无效：'}${err}`
    }
    const flag = [...r.flags.trim()].find(f => !REGEX_FLAGS.includes(f))
    if (flag) return `${t('lite.textf8de52b6')}: ${flag}`
    if (r.count.trim() && !UINT.test(r.count.trim())) return t('lite.text24589dfb')
  }
  return null
}

const RULE_NOUN: Record<RuleKind, [string, string]> = { header: ['Header rule', '请求头规则'], response: ['Response header rule', '响应头规则'], body: ['Body rule', '请求体规则'] }

export function rulesError(rules: EditableRule[], kind: RuleKind): string | null {
  for (const [i, r] of rules.entries()) {
    if (!r.enabled) continue
    const fields: Array<'path' | 'from' | 'to'> = r.action === 'rename' ? ['from', 'to'] : ['path']
    const err = fields.map(f => nameError(rules, i, f, kind)).find(Boolean)
      || (kind === 'body' ? bodyRuleError(r) : null)
      || conditionError(r.condition)
    if (err) return en() ? `${RULE_NOUN[kind][0]} ${i + 1}: ${err}` : `第 ${i + 1} 条${RULE_NOUN[kind][1]}：${err}`
  }
  return null
}

/** Inline status of a body value / regex: ok=true valid, false invalid, null empty. */
export function ruleValueCheck(r: EditableRule): { ok: boolean | null; tip: string } {
  if (r.action === 'regex_replace') {
    if (r.retainPattern) return { ok: true, tip: t('lite.text8b421e8f') }
    const pattern = r.pattern.trim()
    if (!pattern) return { ok: null, tip: t('lite.textcd51f505') }
    const err = regexError(pattern)
    if (err) return { ok: false, tip: err }
    return [...r.flags.trim()].every(f => REGEX_FLAGS.includes(f))
      ? { ok: true, tip: t('lite.text8b421e8f') }
      : { ok: false, tip: t('lite.text29552584') }
  }
  const raw = r.value.trim()
  if (!raw) return { ok: null, tip: t('lite.textd3bca7b4') }
  try {
    const v = parseBodyValue(raw)
    const type = Array.isArray(v) ? t('lite.text6bc9a995') : v === null ? 'null'
      : t(({ object: 'lite.text539cb3b0', string: 'lite.text4dc9621a', number: 'lite.text7a4dc825', boolean: 'lite.texta091ff14' } as Record<string, MessageKey>)[typeof v])
    return { ok: true, tip: `${t('lite.text7e64b98f')} (${type})` }
  } catch (e) {
    return { ok: false, tip: errorText(e) }
  }
}

// ---------- JSON mode ----------
const CONDITION_OPS = OP_LABELS.map(([op]) => op as string)
const CONDITION_SOURCES = ['body', 'current', 'original', 'request_headers', 'headers']
const NOT_STRING: MessageKey = 'lite.text49ab0337'

function jsonConditionShapeError(c: Record<string, unknown>, label: string): string | null {
  for (const g of ['all', 'any']) {
    if (!Object.prototype.hasOwnProperty.call(c, g)) continue
    const list = c[g]
    if (!Array.isArray(list)) return `${label}.${g} ${t('lite.textae5def43')}`
    for (const [i, item] of list.entries()) {
      if (!isObj(item)) return `${label}.${g}[${i}] ${t('lite.text390e8da1')}`
      const err = jsonConditionShapeError(item, `${label}.${g}[${i}]`)
      if (err) return err
    }
    return null
  }
  if (typeof c.path !== 'string') return `${label}.path ${t(NOT_STRING)}`
  if (!CONDITION_OPS.includes(c.op as string)) return `${label}.op ${t('lite.texteb645ab4')}`
  if (c.source !== undefined && !CONDITION_SOURCES.includes(c.source as string)) return `${label}.source ${t('lite.texteb645ab4')}`
  return null
}

function jsonRuleError(rule: unknown, kind: RuleKind, i: number): string | null {
  const label = `${PAYLOAD_KEY[kind]} `
  const at = (m: string) => en() ? `${label} entry ${i + 1}: ${m}` : `${label}第 ${i + 1} 条：${m}`
  if (!isObj(rule)) return at('必须是对象')
  if (rule.enabled !== undefined && typeof rule.enabled !== 'boolean') return at('enabled 必须是布尔值')
  const action = rule.action as RuleAction
  const body = kind === 'body'
  if (!ACTIONS[kind].includes(action)) return at(body ? 'action 无效' : 'action 必须是 set/drop/rename')
  const names = action === 'rename' ? ['from', 'to'] : [body ? 'path' : 'key']
  const missing = names.find(k => typeof rule[k] !== 'string')
  if (missing) return at(`${missing} ${t(NOT_STRING)}`)
  const reserved = names.map(k => reservedError(rule[k] as string, kind)).find(Boolean)
  if (reserved) return reserved
  if (!body && action === 'set' && typeof rule.value !== 'string') return at(`value ${t(NOT_STRING)}`)
  if (action === 'insert' && !Number.isInteger(rule.index)) return at('index 必须是整数')
  if (body && ['set', 'append', 'insert'].includes(action) && !Object.prototype.hasOwnProperty.call(rule, 'value')) return at('value 不能为空')
  if (action === 'regex_replace') {
    if (typeof rule.pattern !== 'string') return at(`pattern ${t(NOT_STRING)}`)
    if (typeof rule.replacement !== 'string') return at('replacement 必须是字符串')
    if (rule.flags !== undefined && typeof rule.flags !== 'string') return at('flags 必须是字符串')
    if (rule.count !== undefined && !Number.isInteger(rule.count)) return at('count 必须是整数')
  }
  const c = rule.condition
  if (c === undefined || c === null) return null
  if (!isObj(c)) return at('condition 必须是对象')
  const shapeError = jsonConditionShapeError(c, at('condition'))
  if (shapeError) return shapeError
  const err = conditionError(conditionToEditable(c as unknown as BodyRuleCondition))
  return err && at(err)
}

export function parseRulesJson(draft: string): { value: RulesPayload } | { error: string } {
  const raw = draft.trim()
  if (!raw) return { value: { header_rules: [], body_rules: [], response_header_rules: [] } }
  let parsed: unknown
  try { parsed = JSON.parse(raw) } catch (e) { return { error: e instanceof Error ? e.message : t('lite.text6d4c12f2') } }
  if (!isObj(parsed)) return { error: t('lite.textaabffc6f') }
  const order = ['header', 'body', 'response'] as const
  const bad = order.find(k => !Array.isArray(parsed[PAYLOAD_KEY[k]] ?? []))
  if (bad) return { error: `${PAYLOAD_KEY[bad]} ${t('lite.textdc00515c')}` }
  const value = Object.fromEntries(order.map(k => [PAYLOAD_KEY[k], parsed[PAYLOAD_KEY[k]] ?? []])) as RulesPayload
  for (const k of order) {
    const error = value[PAYLOAD_KEY[k]].map((rule, i) => jsonRuleError(rule, k, i)).find(Boolean)
    if (error) return { error }
  }
  return { value }
}

// ---------- per-endpoint draft ----------
/** `json` holds the JSON text while in JSON mode, otherwise null. */
export interface EndpointDraft {
  url: string; path: string; rules: Record<RuleKind, EditableRule[]>; expanded: boolean
  json: string | null; jsonError: string | null; jsonDirty: boolean
}

export function apiRules(endpoint: ProviderEndpoint, kind: RuleKind): unknown[] {
  const raw = kind === 'header' ? endpoint.header_rules
    : kind === 'body' ? endpoint.body_rules
      : (endpoint as { response_header_rules?: unknown }).response_header_rules
        ?? endpoint.config?.response_header_rules ?? endpoint.config?.responseHeaderRules
  return Array.isArray(raw) ? raw : []
}

const editableRules = (get: (kind: RuleKind) => unknown) =>
  Object.fromEntries(RULE_KINDS.map(k => [k, rulesToEditable(get(k), k)])) as Record<RuleKind, EditableRule[]>

export function createDraft(endpoint: ProviderEndpoint): EndpointDraft {
  return {
    url: endpoint.base_url, path: endpoint.custom_path || '', rules: editableRules(k => apiRules(endpoint, k)),
    expanded: RULE_KINDS.some(k => apiRules(endpoint, k).length > 0), json: null, jsonError: null, jsonDirty: false,
  }
}

const setJson = (d: EndpointDraft, payload: RulesPayload) =>
  Object.assign(d, { json: JSON.stringify(payload, null, 2), jsonError: null, jsonDirty: false })

export const refreshJson = (d: EndpointDraft) =>
  setJson(d, Object.fromEntries(RULE_KINDS.map(k => [PAYLOAD_KEY[k], rulesToApi(d.rules[k], k) ?? []])) as RulesPayload)

export function resetDraft(d: EndpointDraft, endpoint: ProviderEndpoint) {
  Object.assign(d, { url: endpoint.base_url, path: endpoint.custom_path || '', rules: editableRules(k => apiRules(endpoint, k)), jsonError: null, jsonDirty: false })
  if (d.json !== null) refreshJson(d)
}

export const rulesChanged = (d: EndpointDraft, endpoint: ProviderEndpoint, kind: RuleKind) =>
  snapshot(d.rules[kind]) !== snapshot(rulesToEditable(apiRules(endpoint, kind), kind))

export const urlChanged = (d: EndpointDraft, endpoint: ProviderEndpoint) =>
  d.url !== endpoint.base_url || d.path !== (endpoint.custom_path || '')

export const rulePanelChanged = (d: EndpointDraft, endpoint: ProviderEndpoint) =>
  RULE_KINDS.some(k => rulesChanged(d, endpoint, k)) || (d.json !== null && d.jsonDirty)

export const draftError = (d: EndpointDraft) => RULE_KINDS.map(k => rulesError(d.rules[k], k)).find(Boolean) ?? null

/** Apply the JSON draft into form rules; returns an error message or null. */
export function applyJson(d: EndpointDraft): string | null {
  const parsed = parseRulesJson(d.json ?? '')
  if ('error' in parsed) return (d.jsonError = parsed.error)
  d.rules = editableRules(k => parsed.value[PAYLOAD_KEY[k]])
  const error = draftError(d)
  if (error) return (d.jsonError = error)
  setJson(d, parsed.value)
  return null
}

export function formatJson(d: EndpointDraft) {
  const parsed = parseRulesJson(d.json ?? '')
  if ('error' in parsed) { d.jsonError = parsed.error; return }
  const { json, jsonDirty } = d
  setJson(d, parsed.value)
  d.jsonDirty = jsonDirty || d.json !== json
}

/** Response header rules live inside endpoint.config. */
export function configWithResponseRules(endpoint: ProviderEndpoint, rules: HeaderRule[] | null): Record<string, unknown> | null {
  const { response_header_rules: _a, responseHeaderRules: _b, ...rest } = endpoint.config || {}
  const merged = rules?.length ? { ...rest, response_header_rules: rules } : rest
  return Object.keys(merged).length ? merged : null
}
