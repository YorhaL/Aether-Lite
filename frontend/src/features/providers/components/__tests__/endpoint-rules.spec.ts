import { describe, expect, it } from 'vitest'
import type { BodyRule, BodyRuleCondition, HeaderRule } from '@/api/endpoints'
import { getDefaultEndpointBaseUrl, getDefaultEndpointPath } from '../endpoint-default-paths'
import {
  conditionToApi, conditionToEditable, emptyRule, parseRulesJson, rulesError, rulesToApi, rulesToEditable, ruleValueCheck, setRuleField,
  type ConditionLeaf, type ConditionNode, type EditableRule, type RuleAction,
} from '../endpoint-rules'

const leafOf = (node: ConditionNode | null) => (node?.kind === 'group' ? node.children[0] : node) as ConditionLeaf

describe('endpoint rule secret markers', () => {
  it('round-trips a masked request-header condition through a nested group', () => {
    const condition: BodyRuleCondition = { all: [{ source: 'request_headers', path: 'x-tenant-token', op: 'eq', value: '***', has_value: true }] }
    const editable = conditionToEditable(condition)
    expect(leafOf(editable).retainValue).toBe(true)
    expect(conditionToApi(editable)).toEqual(condition)
    Object.assign(leafOf(editable), { value: 'Bearer replacement-token', retainValue: false })
    expect(conditionToApi(editable)).toEqual({ all: [{ source: 'request_headers', path: 'x-tenant-token', op: 'eq', value: 'Bearer replacement-token' }] })
  })

  it('keeps markers only while the redacted value is untouched', () => {
    const header: HeaderRule[] = [{ action: 'set', key: 'x-auth', value: '***', has_value: true }]
    const body: BodyRule[] = [{ action: 'regex_replace', path: 'a', pattern: '***', has_pattern: true, replacement: '***', has_replacement: true }]
    expect(rulesToApi(rulesToEditable(header, 'header'), 'header')).toEqual(header)
    expect(rulesToApi(rulesToEditable(body, 'body'), 'body')).toEqual(body)
    const edited = rulesToEditable(body, 'body')
    setRuleField(edited[0], 'replacement', '***')
    expect(rulesToApi(edited, 'body')).toEqual([{ action: 'regex_replace', path: 'a', pattern: '***', has_pattern: true, replacement: '***' }])
    expect(rulesError(edited, 'body')).toBeNull()
  })
})

describe('endpoint body rules', () => {
  it('converts every action and the {{$original}} placeholder', () => {
    const rules: EditableRule[] = []
    const add = (action: RuleAction, fields: Partial<EditableRule>) => rules.push({ ...emptyRule(action), ...fields })
    add('set', { path: 'meta.id', value: '{"orig": {{$original}}, "s": "x_{{$original}}"}' })
    add('drop', { path: 'tmp' })
    add('rename', { from: 'a', to: 'b' })
    add('insert', { path: 'messages', index: '-1', value: '"hi"' })
    add('insert', { path: 'messages', index: 'x', value: '1' })
    add('regex_replace', { path: 'p', pattern: 'a+', replacement: 'b', flags: 'i', count: '2' })
    expect(rulesToApi(rules, 'body')).toEqual([
      { action: 'set', path: 'meta.id', value: { orig: '{{$original}}', s: 'x_{{$original}}' } },
      { action: 'drop', path: 'tmp' },
      { action: 'rename', from: 'a', to: 'b' },
      { action: 'insert', path: 'messages', index: -1, value: 'hi' },
      { action: 'regex_replace', path: 'p', pattern: 'a+', replacement: 'b', flags: 'i', count: 2 },
    ])
    expect(ruleValueCheck(rules[0]).ok).toBe(true)
  })

  it.each([
    [[{ action: 'set', path: 'stream', value: true }], '"stream"'],
    [[{ action: 'set', path: 'a..b', value: 1 }], '第 1 条请求体规则'],
    [[{ action: 'drop', path: 'x' }, { action: 'drop', path: 'X' }], '第 1 条请求体规则：'],
    [[{ action: 'regex_replace', path: 'x', pattern: '(', replacement: '' }], '正则表达式无效'],
    [[{ action: 'regex_replace', path: 'x', pattern: 'a', replacement: '', flags: 'g' }], ': g'],
    [[{ action: 'set', path: 'x', value: 1, condition: { path: 'n', op: 'gt', value: 'abc' } }], '第 1 条请求体规则'],
  ] as Array<[BodyRule[], string]>)('rejects invalid body rules %#', (rules, message) => {
    expect(rulesError(rulesToEditable(rules, 'body'), 'body')).toContain(message)
  })

  it('rejects reserved and duplicate header names', () => {
    expect(rulesError(rulesToEditable([{ action: 'set', key: 'Authorization', value: 'x' }], 'header'), 'header')).toContain('"Authorization"')
    expect(rulesError(rulesToEditable([{ action: 'set', key: 'x', value: '1' }, { action: 'drop', key: 'X' }], 'response'), 'response'))
      .toBe('第 1 条响应头规则：响应头名称重复')
  })
})

describe('endpoint rules JSON mode', () => {
  it.each([
    ['[]', '对象'],
    ['{"header_rules": {}}', 'header_rules'],
    ['{"header_rules": [{"action": "move"}]}', 'action 必须是 set/drop/rename'],
    ['{"body_rules": [{"action": "insert", "path": "a", "value": 1}]}', 'index 必须是整数'],
    ['{"body_rules": [{"action": "set", "path": "a"}]}', 'value 不能为空'],
    ['{"header_rules": [{"action": "set", "key": "a", "value": "b", "condition": {"path": "p", "op": "nope"}}]}', 'condition.op'],
  ])('reports %s', (draft, message) => {
    const parsed = parseRulesJson(draft)
    expect('error' in parsed && parsed.error).toContain(message)
  })

  it('accepts a valid payload', () => {
    expect(parseRulesJson('')).toEqual({ value: { header_rules: [], body_rules: [], response_header_rules: [] } })
    expect(parseRulesJson('{"response_header_rules": [{"action": "drop", "key": "x"}]}'))
      .toEqual({ value: { header_rules: [], body_rules: [], response_header_rules: [{ action: 'drop', key: 'x' }] } })
  })
})

describe('endpoint default paths', () => {
  const apiFormats = [
    ['openai:chat', '/v1/chat/completions'], ['openai:responses', '/v1/responses'], ['openai:search', '/v1/alpha/search'],
    ['openai:realtime', '/v1/realtime'], ['openai:embedding', '/v1/embeddings'], ['openai:image', '/v1/images/generations'],
    ['claude:messages', '/v1/messages'], ['gemini:generate_content', '/v1beta/models/{model}:{action}'],
    ['gemini:embedding', '/v1beta/models/{model}:embedContent'], ['gemini:interactions', '/v1/interactions'],
  ].map(([value, default_path]) => ({ value, default_path }))

  it.each([
    ['gemini:generate_content', undefined, '/models/{model}:{action}'],
    ['gemini:embedding', undefined, '/models/{model}:embedContent'],
    ['gemini:interactions', undefined, '/interactions'],
    ['openai:search', 'https://api.openai.com/v1', '/alpha/search'],
    ['openai:realtime', 'https://api.openai.com/v1', '/realtime'],
    ['openai:chat', 'https://proxy.example.com/api', '/chat/completions'],
    ['openai:embedding', 'https://proxy.example.com/api?tenant=demo', '/embeddings'],
    ['openai:image', 'https://proxy.example.com', '/images/generations'],
    ['openai:chat', 'https://open.bigmodel.cn/api/coding/paas/v4', '/chat/completions'],
    ['claude:messages', 'https://proxy.example.com/anthropic', '/messages'],
  ])('path for %s at %s', (apiFormat, baseUrl, expected) => {
    expect(getDefaultEndpointPath({ apiFormat, baseUrl, apiFormats })).toBe(expected)
  })

  it.each([
    ['openai:chat', 'https://api.openai.com', 'https://api.openai.com/v1'],
    ['openai:responses', 'https://gateway.example.com/compatible-mode', 'https://gateway.example.com/compatible-mode/v1'],
    ['claude:messages', 'https://api.anthropic.com', 'https://api.anthropic.com/v1'],
    ['gemini:generate_content', 'https://generativelanguage.googleapis.com', 'https://generativelanguage.googleapis.com/v1beta'],
    ['gemini:interactions', 'https://generativelanguage.googleapis.com', 'https://generativelanguage.googleapis.com/v1'],
    ['openai:chat', 'https://open.bigmodel.cn/api/coding/paas/v4', 'https://open.bigmodel.cn/api/coding/paas/v4'],
    ['openai:chat', 'https://generativelanguage.googleapis.com/v1beta/openai', 'https://generativelanguage.googleapis.com/v1beta/openai'],
  ])('base URL for %s from %s', (apiFormat, baseUrl, expected) => {
    expect(getDefaultEndpointBaseUrl({ apiFormat, baseUrl })).toBe(expected)
  })
})
