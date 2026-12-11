import { translate as t } from '@/i18n'
import { API_FORMATS, formatApiFormat, normalizeApiFormatAlias } from '@/api/endpoints/types/api-format'
import type { Model, ProviderModelAlias } from '@/api/endpoints'

export interface ModelMappingEndpoint {
  id: string
  api_format: string
  base_url: string
  custom_path?: string
  is_active: boolean
}

/** Exact mappings of one model that share the same endpoint/operation (and legacy api-format) scope. */
export interface AliasGroup {
  key: string
  model: Model
  endpointIds: string[]
  operations: string[]
  aliases: ProviderModelAlias[]
}

/** Trimmed, de-duplicated, order-preserving. */
export const uniq = (values: string[] | undefined): string[] =>
  [...new Set((values ?? []).map(value => value.trim()).filter(Boolean))]

export const normalizeOperations = (operations: string[] | undefined) =>
  uniq(operations?.map(operation => operation.toLowerCase()))

const setKey = (values: string[]) => [...values].sort().join(',')
export const operationsKey = (operations: string[] | undefined) => setKey(normalizeOperations(operations))
export const aliasScopeKey = (alias: ProviderModelAlias) =>
  [setKey(uniq(alias.api_formats)), setKey(uniq(alias.endpoint_ids)), operationsKey(alias.operations)].join('|')

export function groupAliases(models: Model[]): AliasGroup[] {
  const groups = new Map<string, AliasGroup>()
  for (const model of models) {
    for (const alias of model.provider_model_mappings ?? []) {
      const key = aliasScopeKey(alias)
      const id = `${model.id}|${key}`
      if (!groups.has(id)) {
        groups.set(id, { key, model, endpointIds: uniq(alias.endpoint_ids), operations: normalizeOperations(alias.operations), aliases: [] })
      }
      groups.get(id)?.aliases.push(alias)
    }
  }
  for (const group of groups.values()) group.aliases.sort((a, b) => a.priority - b.priority)
  return [...groups.values()]
}

export const withoutAliasGroup = (aliases: ProviderModelAlias[], group: AliasGroup) => {
  const names = new Set(group.aliases.map(alias => alias.name))
  return aliases.filter(alias => !(aliasScopeKey(alias) === group.key && names.has(alias.name)))
}

export function formatRequestScope(operations: string[] | undefined): string {
  const normalized = normalizeOperations(operations)
  if (normalized.length === 0) return t('providers.modelMapping.scope.allRequests')
  if (normalized.join() === 'compact') return t('providers.modelMapping.scope.sessionCompactionOnly')
  return t('providers.modelMapping.scope.customOperations', { operations: normalized.join(', ') })
}

function describeRequestScope(operations: string[], compactAvailable: boolean): string {
  if (operations.length === 0) {
    return t(compactAvailable ? 'providers.modelMapping.scope.allRequestsDescription' : 'providers.modelMapping.scope.allRequestsDefaultDescription')
  }
  if (operations.join() === 'compact') return t('providers.modelMapping.scope.sessionCompactionDescription')
  return t('providers.modelMapping.scope.customOperationsDescription', { operations: operations.join(', ') })
}

/** Radio options for the request scope; an unknown saved scope stays selectable while editing. */
export function requestScopeOptions(operations: string[] | undefined, compactAvailable: boolean) {
  const current = normalizeOperations(operations)
  const options = [[], ...(compactAvailable ? [['compact']] : [])]
  const known = options.some(option => option.join() === current.join())
  if (!known && !(current.join() === 'compact' && !compactAvailable)) options.push(current)
  return options.map(ops => ({ operations: ops, label: formatRequestScope(ops), description: describeRequestScope(ops, compactAvailable) }))
}

export function supportsSessionCompaction(endpointIds: string[] | undefined, endpoints: ModelMappingEndpoint[]) {
  const ids = uniq(endpointIds)
  return ids.length > 0 && ids.every((id) => {
    const endpoint = endpoints.find(item => item.id === id)
    return endpoint !== undefined && normalizeApiFormatAlias(endpoint.api_format) === API_FORMATS.OPENAI_RESPONSES
  })
}

export function formatEndpointLabel(endpoint: ModelMappingEndpoint, endpoints: ModelMappingEndpoint[]): string {
  let discriminator = ''
  if (endpoints.filter(item => item.api_format === endpoint.api_format).length > 1) {
    const baseUrl = endpoint.base_url.trim()
    try {
      const parsed = new URL(baseUrl)
      const path = (endpoint.custom_path?.trim() || parsed.pathname).replace(/\/$/, '')
      discriminator = ` · ${parsed.host}${path && path !== '/' ? path : ''}`
    } catch {
      discriminator = ` · ${baseUrl || endpoint.id.slice(0, 8)}`
    }
  }
  return `${formatApiFormat(endpoint.api_format)}${discriminator}${endpoint.is_active ? '' : t('providers.migration.disabled69ee44')}`
}

export const endpointLabels = (ids: string[], endpoints: ModelMappingEndpoint[]) =>
  ids.map((id) => {
    const endpoint = endpoints.find(item => item.id === id)
    return endpoint ? formatEndpointLabel(endpoint, endpoints) : id
  })

export function formatEndpointScope(ids: string[], endpoints: ModelMappingEndpoint[]): string {
  if (ids.length === 0) return t('providers.modelMapping.scope.allEndpoints')
  return ids.length === 1
    ? endpointLabels(ids, endpoints)[0]
    : t('providers.modelMapping.scope.endpointCount', { count: ids.length })
}

/** Selects every candidate, or deselects them all when all are already selected. */
export const toggleAllIn = (selected: string[], candidates: string[], allSelected: boolean) =>
  allSelected ? selected.filter(id => !candidates.includes(id)) : [...new Set([...selected, ...candidates])]

/** Moves query matches to the front, keeping relative order. */
export function matchesFirst(items: string[], query: string): string[] {
  const q = query.trim().toLowerCase()
  const hit = (item: string) => item.toLowerCase().includes(q)
  return q ? [...items.filter(hit), ...items.filter(item => !hit(item))] : items
}

export const toggleIn = (list: string[], id: string) => list.includes(id) ? list.filter(item => item !== id) : [...list, id]
