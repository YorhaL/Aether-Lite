import { describe, expect, it } from 'vitest'
import { renderRequest, renderResponse } from '..'

const sse = (...events: unknown[]) => `${events.map(event => `data: ${JSON.stringify(event)}\n\n`).join('')}data: [DONE]\n\n`
const tool = (toolName: string, input: string, toolId?: string) => ({ type: 'tool_use', toolName, input, ...(toolId ? { toolId } : {}) })
const responsesRequest = { model: 'gpt-5.5', stream: true, input: 'Hi' }
const callAdded = (item: object, index = 0) => ({ type: 'response.output_item.added', output_index: index, item })
const callDone = (item: object, index = 0) => ({ type: 'response.output_item.done', output_index: index, item })

describe('conversation rendering', () => {
  it('renders a Claude request with system prompt, thinking, tools and images', () => {
    const result = renderRequest({
      model: 'claude-sonnet',
      system: [{ type: 'text', text: 'Be brief' }],
      messages: [
        { role: 'user', content: 'Hello' },
        { role: 'assistant', content: [
          { type: 'thinking', thinking: 'hmm' },
          { type: 'tool_use', id: 't1', name: 'search', input: { q: 'x' } },
        ] },
        { role: 'user', content: [
          { type: 'tool_result', tool_use_id: 't1', content: [{ type: 'text', text: 'found' }], is_error: true },
          { type: 'image', source: { type: 'base64', media_type: 'image/jpeg', data: 'AAA' } },
        ] },
      ],
    })
    expect(result.messages.map(message => [message.role, message.roleLabel, message.badges.map(badge => badge.label)])).toEqual([
      ['system', 'System', []],
      ['user', 'User', []],
      ['assistant', 'Assistant', ['思考', '工具调用']],
      ['user', 'User', ['工具结果', '图片']],
    ])
    expect(result.messages[0].content).toEqual([{ type: 'text', content: 'Be brief' }])
    expect(result.messages[2].content).toEqual([
      { type: 'thinking', title: '思考过程 (3 字符)', content: 'hmm' },
      tool('search', JSON.stringify({ q: 'x' }, null, 2), 't1'),
    ])
    expect(result.messages[3].content).toMatchObject([
      { type: 'tool_result', content: 'found', isError: true },
      { type: 'image', src: 'data:image/jpeg;base64,AAA', mimeType: 'image/jpeg' },
    ])
  })

  it('assembles Claude stream blocks in index order', () => {
    const result = renderResponse({ metadata: { stream: true }, chunks: [
      { type: 'message_start', message: { model: 'claude' } },
      { type: 'content_block_start', index: 1, content_block: { type: 'tool_use', id: 't', name: 'run' } },
      { type: 'content_block_delta', index: 1, delta: { type: 'input_json_delta', partial_json: '{"a":' } },
      { type: 'content_block_delta', index: 1, delta: { type: 'input_json_delta', partial_json: '1}' } },
      { type: 'content_block_start', index: 0, content_block: { type: 'text', text: '' } },
      { type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'Done' } },
    ] }, undefined, 'claude:chat')
    expect(result.isStream).toBe(true)
    expect(result.messages[0].content).toEqual([{ type: 'text', content: 'Done' }, tool('run', '{\n  "a": 1\n}', 't')])
  })

  it.each([
    ['openai chat SSE', 'openai:chat', sse(
      { object: 'chat.completion.chunk', choices: [{ delta: { role: 'assistant' } }] },
      { object: 'chat.completion.chunk', choices: [{ delta: { content: 'Hello from stream' } }] },
    ), [{ type: 'text', content: 'Hello from stream' }]],
    ['responses text with completed echo', 'openai:responses', sse(
      { type: 'response.output_text.delta', delta: 'Hello' },
      { type: 'response.completed', response: { output: [{ type: 'message', content: [{ type: 'output_text', text: 'Hello' }] }] } },
    ), [{ type: 'text', content: 'Hello' }]],
    ['legacy outtext alias', 'openai:responses', sse({ type: 'response.outtext.delta', delta: 'legacy' }), [{ type: 'text', content: 'legacy' }]],
    ['custom tool call input', 'openai:responses', sse(
      callAdded({ id: 'ctc', type: 'custom_tool_call', call_id: 'call_1', input: '', name: 'apply_patch' }),
      { type: 'response.custom_tool_call_input.delta', item_id: 'ctc', delta: '*** Begin Patch\n' },
      { type: 'response.custom_tool_call_input.done', item_id: 'ctc', input: '*** Begin Patch\n*** End Patch\n' },
      callDone({ id: 'ctc', type: 'custom_tool_call', call_id: 'call_1', input: '*** Begin Patch\n*** End Patch\n', name: 'apply_patch' }),
    ), [tool('apply_patch', '*** Begin Patch\n*** End Patch\n', 'call_1')]],
    ['text followed by a tool call', 'openai:responses', sse(
      { type: 'response.output_text.delta', delta: 'I will patch it.' },
      callAdded({ id: 'ctc', type: 'custom_tool_call', call_id: 'c', input: '', name: 'apply_patch' }, 1),
      { type: 'response.custom_tool_call_input.delta', output_index: 1, delta: 'patch text' },
    ), [{ type: 'text', content: 'I will patch it.' }, tool('apply_patch', 'patch text', 'c')]],
    ['unknown *_call items via generic fallback', 'openai:responses', sse(
      callAdded({ id: 'shell_1', type: 'shell_call' }),
      callDone({ id: 'shell_1', type: 'shell_call', action: { command: 'npm test' } }),
    ), [tool('shell_call', JSON.stringify({ command: 'npm test' }, null, 2), 'shell_1')]],
    ['streamed arguments kept when completed omits them', 'openai:responses', sse(
      callAdded({ id: 'fc', type: 'function_call', call_id: 'call_1', name: 'get_weather', arguments: '' }),
      { type: 'response.function_call_arguments.delta', item_id: 'fc', delta: '{"city":' },
      { type: 'response.function_call_arguments.delta', item_id: 'fc', delta: '"SF"}' },
      { type: 'response.completed', response: { output: [{ id: 'fc', type: 'function_call', call_id: 'call_1', name: 'get_weather' }] } },
    ), [tool('get_weather', '{\n  "city": "SF"\n}', 'call_1')]],
  ])('renders %s from stored raw SSE text', (_name, hint, body, content) => {
    const result = renderResponse(body, responsesRequest, hint)
    expect(result.error).toBeUndefined()
    expect(result.isStream).toBe(true)
    expect(result.messages).toHaveLength(1)
    expect(result.messages[0]).toMatchObject({ role: 'assistant', content })
  })

  it('decodes HTML-entity encoded OpenAI tool arguments into formatted JSON', () => {
    const result = renderResponse({ object: 'chat.completion', choices: [{ message: { role: 'assistant', content: null, tool_calls: [{
      id: 'call_1', function: { name: 'skill', arguments: '{&quot;msg&quot;:&quot;A &amp; B &lt; C &#39;ok&#39;&quot;}' },
    }] } }] }, { model: 'gpt-5.4', messages: [] }, 'openai:chat')
    expect(result.messages[0].content).toEqual([tool('skill', JSON.stringify({ msg: "A & B < C 'ok'" }, null, 2), 'call_1')])
  })

  it('labels OpenAI Responses instructions and chat system prompts', () => {
    const responses = renderRequest({ instructions: '', input: [{ type: 'message', role: 'user', content: [{ type: 'input_text', text: 'Hi' }] }] })
    expect(responses.messages.map(message => message.roleLabel)).toEqual(['Instructions', 'User'])
    const chat = renderRequest({ model: 'gpt-4o', stream: true, messages: [{ role: 'system', content: 'sys' }, { role: 'tool', tool_call_id: 'c', content: 'ok' }] })
    expect(chat.isStream).toBe(true)
    expect(chat.messages.map(message => message.roleLabel)).toEqual(['System', 'Tool'])
  })

  it('renders Gemini contents, candidates and normalized output with Gemini labels', () => {
    const request = renderRequest({
      systemInstruction: { parts: [{ text: 'sys' }] },
      contents: [{ role: 'user', parts: [{ text: 'Hi' }] }, { role: 'model', parts: [{ functionCall: { name: 'f', args: { a: 1 } } }] }],
    })
    expect(request.messages.map(message => [message.roleLabel, message.badges.map(badge => badge.label)])).toEqual([
      ['System', []], ['User', []], ['Model', ['函数调用']],
    ])
    const stream = renderResponse({ metadata: { stream: true }, chunks: [
      { candidates: [{ content: { parts: [{ text: 'Hel' }] } }] },
      { candidates: [{ content: { parts: [{ text: 'lo' }] } }] },
    ] }, { model: 'gemini-2.5' })
    expect(stream.messages[0].content).toEqual([{ type: 'text', content: 'Hello' }])
    const normalized = renderResponse({ output: [{ type: 'message', role: 'assistant', content: [{ type: 'output_text', text: 'Hello!' }] }] }, undefined, 'gemini:generate_content')
    expect(normalized.messages[0]).toMatchObject({ role: 'assistant', roleLabel: 'Model', content: [{ type: 'text', content: 'Hello!' }] })
  })

  it.each([
    [() => renderRequest(null), '无请求体'],
    [() => renderResponse(''), '无响应体'],
    [() => renderRequest({ foo: 1 }), '无法识别的 API 格式'],
    [() => renderResponse({ metadata: { stream: true }, chunks: [] }, undefined, 'openai'), '无响应数据'],
  ])('reports %#', (render, error) => {
    expect(render()).toEqual({ messages: [], error })
  })
})
