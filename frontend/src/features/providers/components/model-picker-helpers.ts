import type { ProviderModelAlias } from '@/api/endpoints'
import type { MessageKey } from '@/i18n'
import { modelMappingOperationsKey } from '../utils/modelMappingScope'

export function normalizeStringList(values: string[] | undefined): string[] {
  const seen = new Set<string>()
  const result: string[] = []
  for (const value of values ?? []) {
    const normalized = value.trim()
    if (!normalized || seen.has(normalized)) continue
    seen.add(normalized)
    result.push(normalized)
  }
  return result
}

export function getScopeKey(values: string[] | undefined): string {
  return normalizeStringList(values).sort().join(',')
}

export function sortStringsByQueryMatch(items: string[], query: string): string[] {
  const search = query.toLowerCase().trim()
  if (!search) return items
  const matched: string[] = []
  const unmatched: string[] = []
  for (const item of items) {
    if (item.toLowerCase().includes(search)) matched.push(item)
    else unmatched.push(item)
  }
  return [...matched, ...unmatched]
}

export function toggleCollapsedGroup(collapsed: Set<string>, group: string): Set<string> {
  const next = new Set(collapsed)
  if (next.has(group)) next.delete(group)
  else next.add(group)
  return next
}

export function toggleAllInArray(selected: string[], candidates: string[], allSelected: boolean): string[] {
  if (allSelected) {
    const candidateSet = new Set(candidates)
    return selected.filter(item => !candidateSet.has(item))
  }
  const next = [...selected]
  const existing = new Set(selected)
  for (const candidate of candidates) {
    if (!existing.has(candidate)) {
      existing.add(candidate)
      next.push(candidate)
    }
  }
  return next
}

export function createRequestScopeLabels(t: (key: MessageKey, params?: Record<string, string | number>) => string) {
  return {
    allRequests: t('providers.modelMapping.scope.allRequests'),
    sessionCompactionOnly: t('providers.modelMapping.scope.sessionCompactionOnly'),
    customOperations: (operations: string[]) => t(
      'providers.modelMapping.scope.customOperations',
      { operations: operations.join(', ') },
    ),
  }
}

export function filterOutAliasGroup(
  aliases: ProviderModelAlias[],
  group: {
    apiFormatsKey: string
    endpointIdsKey: string
    operations: string[]
    operationsKey?: string
    aliases: ProviderModelAlias[]
  },
  useGroupOperationsKey = false,
): ProviderModelAlias[] {
  const targetOperationsKey = useGroupOperationsKey && group.operationsKey !== undefined
    ? group.operationsKey
    : modelMappingOperationsKey(group.operations)
  const targetNames = new Set(group.aliases.map(alias => alias.name))
  return aliases.filter(alias => !(
    getScopeKey(alias.api_formats) === group.apiFormatsKey
    && getScopeKey(alias.endpoint_ids) === group.endpointIdsKey
    && modelMappingOperationsKey(alias.operations) === targetOperationsKey
    && targetNames.has(alias.name)
  ))
}
