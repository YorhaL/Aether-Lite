import { translate as t } from '@/i18n'

import {
  DEFAULT_ROUTING_POLICY_MODEL as ALL,
  createEmptyModelPolicy,
  getModelPolicy,
  normalizeRoutingGroupConfig,
  type RoutingDefaultPolicy,
  type RoutingGroupConfig,
  type RoutingModelPolicy,
  type RoutingPriorityMode,
  type RoutingRule,
  type RoutingSchedulingMode,
} from './routingPolicy'

const MODEL_RULE_PREFIX = 'ui_model_scheduling:'
const POLICY_RULE_PREFIX = 'ui_scheduling_policy:'

export interface SchedulingPolicy {
  id: string
  scope: 'all' | 'selected'
  models: string[]
  priorityMode: RoutingPriorityMode
  schedulingMode: RoutingSchedulingMode
  policy: RoutingModelPolicy
  rule?: RoutingRule
}

interface SetSchedulingAction {
  type: 'set_scheduling'
  priority_mode?: RoutingPriorityMode
  scheduling_mode?: RoutingSchedulingMode
  sticky_key_attempts?: number
}
interface ModelCondition { field: string; op: 'eq' | 'prefix'; value: string }

const isSetScheduling = (action: unknown): action is SetSchedulingAction =>
  Boolean(action) && typeof action === 'object' && (action as { type?: unknown }).type === 'set_scheduling'
const isGeneratedRule = (rule: RoutingRule) => rule.id.startsWith(MODEL_RULE_PREFIX) || rule.id.startsWith(POLICY_RULE_PREFIX)
const modelRuleId = (model: string) => `${MODEL_RULE_PREFIX}${encodeURIComponent(model.trim())}`
const modelCondition = (model: string): ModelCondition => model.endsWith('*')
  ? { field: 'model', op: 'prefix', value: model.slice(0, -1) }
  : { field: 'model', op: 'eq', value: model }

/** Model patterns a generated scheduling rule applies to (`prefix*` for prefix matches). */
function ruleModels(rule: RoutingRule): string[] {
  if (rule.id.startsWith(MODEL_RULE_PREFIX)) {
    try { return [decodeURIComponent(rule.id.slice(MODEL_RULE_PREFIX.length))] } catch { return [] }
  }
  const any = rule.id.startsWith(POLICY_RULE_PREFIX) ? (rule.conditions as { any?: ModelCondition[] } | null)?.any : null
  return Array.isArray(any)
    ? any.flatMap(condition => condition?.field !== 'model' || typeof condition.value !== 'string' ? []
      : condition.op === 'eq' ? [condition.value] : condition.op === 'prefix' ? [`${condition.value}*`] : [])
    : []
}

export function getModelScheduling(config: RoutingGroupConfig, model: string): RoutingDefaultPolicy {
  const normalized = normalizeRoutingGroupConfig(config)
  const rules = normalized.rules
    .filter(rule => rule.enabled && rule.phase === 'client_request' && ruleModels(rule).some(pattern => (
      pattern.endsWith('*') ? model.startsWith(pattern.slice(0, -1)) : pattern === model)))
    .sort((left, right) => left.priority - right.priority || left.id.localeCompare(right.id))
  let action: SetSchedulingAction | undefined
  for (const rule of rules) {
    for (const candidate of rule.actions) if (isSetScheduling(candidate)) action = { ...action, ...candidate }
    if (rule.stop_processing) break
  }
  const base = normalized.default_policy
  return {
    ...base,
    priority_mode: action?.priority_mode ?? base.priority_mode,
    scheduling_mode: action?.scheduling_mode ?? base.scheduling_mode,
    sticky_key_attempts: action?.sticky_key_attempts ?? base.sticky_key_attempts,
  }
}

/** Retain legacy ranking data while making provider order the only scheduling dimension. */
export function normalizeProviderSchedulingConfig(config: Partial<RoutingGroupConfig> | null | undefined): RoutingGroupConfig {
  const next = normalizeRoutingGroupConfig(config)
  next.default_policy.priority_mode = 'provider'
  next.rules = next.rules.map(rule => ({
    ...rule,
    actions: rule.actions.map(action => isSetScheduling(action) && action.priority_mode != null && action.priority_mode !== 'provider'
      ? { ...action, priority_mode: 'provider' }
      : action),
  }))
  return next
}

export function createSchedulingPolicy(config: RoutingGroupConfig, scope: SchedulingPolicy['scope'] = 'selected'): SchedulingPolicy {
  const id = globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random().toString(36).slice(2)}`
  return {
    id: `${POLICY_RULE_PREFIX}${id}`,
    scope,
    models: [],
    priorityMode: 'provider',
    schedulingMode: config.default_policy.scheduling_mode,
    policy: createEmptyModelPolicy(ALL),
  }
}

const sortedJson = (value: unknown) => JSON.stringify(value, (_key, item) => !item || typeof item !== 'object' || Array.isArray(item)
  ? item
  : Object.fromEntries(Object.entries(item).sort(([left], [right]) => left.localeCompare(right))))

/**
 * Groups generated rules back into editable entries. Models of a shared rule stay together unless
 * their rankings diverged; legacy per-model rules merge when ranking and scheduling are identical.
 */
export function readSchedulingPolicies(config: RoutingGroupConfig): SchedulingPolicy[] {
  const normalized = normalizeProviderSchedulingConfig(config)
  const entries: SchedulingPolicy[] = []
  const groups = new Map<string, SchedulingPolicy>()
  const assigned = new Set<string>()
  const add = (model: string, rule: RoutingRule | undefined, key: (policy: RoutingModelPolicy, scheduling: RoutingDefaultPolicy) => unknown[], id?: string) => {
    const policy = { ...getModelPolicy(normalized, model), model: ALL }
    const scheduling = getModelScheduling(normalized, model)
    const signature = JSON.stringify(key(policy, scheduling))
    let entry = groups.get(signature)
    if (!entry) {
      entry = { ...createSchedulingPolicy(normalized), ...(id && { id }), priorityMode: scheduling.priority_mode, schedulingMode: scheduling.scheduling_mode, policy, rule }
      groups.set(signature, entry)
      entries.push(entry)
    }
    entry.models.push(model)
    assigned.add(model)
  }

  for (const rule of normalized.rules.filter(rule => rule.id.startsWith(POLICY_RULE_PREFIX))) {
    for (const model of ruleModels(rule)) {
      if (!assigned.has(model)) add(model, rule, policy => [rule.id, sortedJson(policy)], entries.some(entry => entry.id === rule.id) ? undefined : rule.id)
    }
  }
  const legacyModels = new Set([
    ...normalized.model_policies.map(policy => policy.model),
    ...normalized.rules.filter(rule => rule.id.startsWith(MODEL_RULE_PREFIX)).flatMap(ruleModels),
  ])
  for (const model of legacyModels) {
    if (model === ALL || assigned.has(model)) continue
    const rule = normalized.rules.find(item => item.id === modelRuleId(model))
    add(model, rule, (policy, scheduling) => ['legacy', sortedJson(policy), scheduling.priority_mode, scheduling.scheduling_mode, rule?.actions, rule?.enabled, rule?.phase, rule?.stop_processing])
  }

  const fallback = normalized.model_policies.find(policy => policy.model === ALL)
  if (fallback || entries.length === 0) {
    entries.push({ ...createSchedulingPolicy(normalized, 'all'), policy: fallback ?? createEmptyModelPolicy(ALL) })
  }
  return entries
}

export function validateSchedulingPolicies(entries: SchedulingPolicy[]): string | null {
  if (entries.length === 0) return t('routing.validation.configRequired')
  const assigned = new Set<string>()
  let hasFallback = false
  for (const [position, entry] of entries.entries()) {
    if (entry.scope === 'all') {
      if (hasFallback) return t('routing.validation.oneDefault')
      hasFallback = true
      continue
    }
    if (entry.models.length === 0) return t('routing.validation.selectModels', { index: position + 1 })
    for (const model of entry.models) {
      if (!model.trim() || model === ALL) return t('routing.validation.invalidModels', { index: position + 1 })
      if (assigned.has(model)) return t('routing.validation.duplicateModel', { model })
      assigned.add(model)
    }
  }
  return null
}

export function writeSchedulingPolicies(config: RoutingGroupConfig, entries: SchedulingPolicy[]): RoutingGroupConfig {
  const next = normalizeProviderSchedulingConfig(config)
  const fallback = entries.find(entry => entry.scope === 'all')
  if (fallback) next.default_policy.scheduling_mode = fallback.schedulingMode
  next.model_policies = fallback ? [{ ...fallback.policy, model: ALL }] : []
  next.rules = next.rules.filter(rule => !isGeneratedRule(rule))
  for (const [index, entry] of entries.entries()) {
    if (entry.scope === 'all' || entry.models.length === 0) continue
    next.model_policies.push(...entry.models.map(model => ({ ...entry.policy, model })))
    const actions = [...entry.rule?.actions ?? []]
    const position = actions.findIndex(isSetScheduling)
    const action = { ...(position >= 0 ? actions[position] as SetSchedulingAction : {}), type: 'set_scheduling', priority_mode: 'provider', scheduling_mode: entry.schedulingMode }
    actions.splice(position >= 0 ? position : actions.length, position >= 0 ? 1 : 0, action)
    next.rules.push({
      priority: 10_000 + index,
      enabled: true,
      phase: 'client_request',
      stop_processing: false,
      ...entry.rule,
      id: entry.id,
      conditions: { any: entry.models.map(model => modelCondition(model.trim())) },
      actions,
    })
  }
  return normalizeProviderSchedulingConfig(next)
}
