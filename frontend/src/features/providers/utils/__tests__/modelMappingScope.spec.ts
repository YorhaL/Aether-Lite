import { describe, expect, it } from 'vitest'

import {
  formatEndpointLabel, formatRequestScope, groupAliases, normalizeOperations, operationsKey, requestScopeOptions,
  supportsSessionCompaction, withoutAliasGroup,
} from '../modelMappingScope'
import { makeEndpoint, makeModel } from '../../components/__tests__/modelFixtures'

describe('model mapping request scope', () => {
  it.each([
    [undefined, '所有请求'],
    [['compact'], '仅会话压缩'],
    [['future_operation', 'compact'], '仅匹配：future_operation, compact'],
  ])('formats %o as %s', (operations, label) => {
    expect(formatRequestScope(operations)).toBe(label)
  })

  it('normalizes operations using backend matching semantics', () => {
    expect(normalizeOperations([' Compact ', 'compact', '', 'SEARCH'])).toEqual(['compact', 'search'])
    expect(operationsKey(['SEARCH', ' compact ', 'Compact'])).toBe('compact,search')
  })

  it('offers compact only when available and keeps an unknown saved scope selectable', () => {
    const labels = (ops: string[] | undefined, compact: boolean) => requestScopeOptions(ops, compact).map(option => option.label)
    expect(labels(undefined, false)).toEqual(['所有请求'])
    expect(labels(undefined, true)).toEqual(['所有请求', '仅会话压缩'])
    expect(labels(['compact'], false)).toEqual(['所有请求'])
    expect(labels(['future_operation'], false)).toEqual(['所有请求', '仅匹配：future_operation'])
  })

  it('requires every explicitly selected endpoint to use OpenAI Responses', () => {
    const endpoints = [makeEndpoint('responses', 'OPENAI_RESPONSES'), makeEndpoint('chat', 'openai:chat')]
    expect(supportsSessionCompaction(undefined, endpoints)).toBe(false)
    expect(supportsSessionCompaction(['responses'], endpoints)).toBe(true)
    expect(supportsSessionCompaction(['responses', 'chat'], endpoints)).toBe(false)
  })

  it('disambiguates endpoints that share an API format', () => {
    const endpoints = [
      makeEndpoint('endpoint-1', 'openai:responses'),
      makeEndpoint('endpoint-2', 'openai:responses', { base_url: 'https://backup.example.com/v1', custom_path: '/backend-api/codex/responses', is_active: false }),
    ]
    expect(formatEndpointLabel(endpoints[0], endpoints)).toBe('OpenAI Responses · api.example.com/v1')
    expect(formatEndpointLabel(endpoints[1], endpoints)).toBe('OpenAI Responses · backup.example.com/backend-api/codex/responses（停用）')
  })

  it('groups exact aliases by normalized scope and removes exactly one group', () => {
    const model = makeModel({
      provider_model_mappings: [
        { name: 'b', priority: 2, operations: ['Compact'] },
        { name: 'a', priority: 1, operations: ['compact'] },
        { name: 'c', priority: 1, endpoint_ids: ['e1'] },
      ],
    })
    const groups = groupAliases([model])
    expect(groups.map(group => group.aliases.map(alias => alias.name))).toEqual([['a', 'b'], ['c']])
    expect(groups[0].operations).toEqual(['compact'])
    expect(withoutAliasGroup(model.provider_model_mappings ?? [], groups[0]).map(alias => alias.name)).toEqual(['c'])
  })
})
