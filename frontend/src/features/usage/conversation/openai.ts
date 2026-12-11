import {
  array, image, message, str, text, toolResult, toolUse,
  type Conversation, type FormatParser, type MessageRole, type Raw, type RenderBlock,
} from './types'

const ROLES = ['user', 'assistant', 'system', 'tool']
const mapRole = (role: unknown, fallback: MessageRole = 'user'): MessageRole => (
  ROLES.includes(str(role)) ? role as MessageRole : role === 'model' ? 'assistant' : fallback
)

const isResponsesEvent = (chunk: Raw | undefined) => (
  typeof chunk?.type === 'string' && (chunk.type.startsWith('response.') || chunk.object === 'response')
)
const isResponsesRequest = (body: Raw | undefined) => body?.input !== undefined || body?.instructions !== undefined
const isCall = (item: Raw | undefined) => typeof item?.type === 'string' && item.type.endsWith('_call')
const callId = (item: Raw) => str(item.call_id || item.id)
const callName = (item: Raw) => (typeof item.name === 'string' && item.name.trim()) || (typeof item.type === 'string' ? item.type : 'tool_call')

function callInputCandidate(item: Raw): unknown {
  if (item.type === 'function_call') return item.arguments
  if (item.type === 'custom_tool_call') return item.input
  return ['input', 'arguments', 'action', 'query', 'code', 'prompt'].map(key => item[key]).find(value => value != null)
}

function callInput(item: Raw): string {
  const input = callInputCandidate(item)
  if (typeof input === 'string') return input
  if (input != null) return JSON.stringify(input, null, 2)
  return item.type === 'function_call' ? '{}' : item.type === 'custom_tool_call' ? '' : JSON.stringify(item, null, 2)
}

/** Input that should replace streamed deltas; empty placeholders must not clobber them. */
function finalCallInput(item: Raw): string {
  const input = callInputCandidate(item)
  if (input == null) return item.type === 'function_call' || item.type === 'custom_tool_call' ? '' : callInput(item)
  return input === '' ? '' : callInput(item)
}

const callBlock = (item: Raw) => toolUse(callName(item), callInput(item), callId(item))
const toolCallBlocks = (calls: unknown) => array(calls).map(call => {
  const fn = call.function as Raw | undefined
  return toolUse(str(fn?.name), str(fn?.arguments || '{}'), str(call.id))
})

function chatMessage(msg: Raw) {
  const content: RenderBlock[] = typeof msg.content === 'string' ? [text(msg.content)] : array(msg.content).flatMap(part => (
    part.type === 'text' ? [text(str(part.text))]
      : part.type === 'image_url' ? [image((part.image_url as Raw | undefined)?.url, undefined, '[图片]')] : []
  ))
  content.push(...toolCallBlocks(msg.tool_calls))
  if (msg.tool_call_id) {
    content.push(toolResult(typeof msg.content === 'string' ? msg.content : JSON.stringify(msg.content, null, 2) ?? '', false))
  }
  return message(mapRole(msg.role), content)
}

/** One Responses API input/output item (message, `*_call`, or `function_call_output`). */
export function responsesItem(item: Raw, fallbackRole: MessageRole = 'user') {
  if (item?.type === 'message' || item?.role) {
    const content = typeof item.content === 'string' ? [text(item.content)] : array(item.content)
      .filter(part => ['input_text', 'output_text', 'text'].includes(str(part.type)))
      .map(part => text(str(part.text)))
    return message(mapRole(item.role, fallbackRole), content)
  }
  if (isCall(item)) return message('assistant', [callBlock(item)])
  if (item?.type === 'function_call_output') {
    return message('tool', [toolResult(typeof item.output === 'string' ? item.output : JSON.stringify(item.output, null, 2) ?? '')])
  }
  return message('assistant', [])
}

function chatStream(chunks: Raw[]): Conversation {
  let content = ''
  const calls = new Map<number, { id: string, name: string, args: string }>()
  for (const chunk of chunks) {
    const delta = (array(chunk.choices)[0]?.delta ?? {}) as Raw
    if (typeof delta.content === 'string') content += delta.content
    for (const call of array(delta.tool_calls)) {
      const fn = call.function as Raw | undefined
      const index = typeof call.index === 'number' ? call.index : 0
      const entry = calls.get(index) ?? { id: '', name: '', args: '' }
      calls.set(index, entry)
      if (typeof fn?.name === 'string') entry.name = fn.name
      if (typeof call.id === 'string') entry.id = call.id
      if (typeof fn?.arguments === 'string') entry.args += fn.arguments
    }
  }
  return streamed(content, calls.values())
}

function responsesStream(chunks: Raw[]): Conversation {
  let content = ''
  let currentKey = ''
  const calls = new Map<string, { id: string, name: string, args: string }>()
  const keyByIndex = new Map<number, string>()
  const upsert = (key: string, item: Raw, input: string) => {
    const entry = calls.get(key)
    if (!entry) calls.set(key, { id: callId(item), name: callName(item), args: input })
    else Object.assign(entry, { id: callId(item) || entry.id, name: callName(item) || entry.name, args: input || entry.args })
  }
  const keyOf = (chunk: Raw) => str(chunk.item_id)
    || (typeof chunk.output_index === 'number' ? keyByIndex.get(chunk.output_index) : undefined)
    || currentKey

  for (const chunk of chunks) {
    const type = str(chunk.type)
    const item = chunk.item as Raw | undefined
    if (type === 'response.output_text.delta' || type === 'response.outtext.delta') {
      const delta = chunk.delta as Raw | string | undefined
      content += typeof delta === 'string' ? delta : str(typeof delta?.text === 'string' ? delta.text : '')
    } else if ((type === 'response.output_item.added' || type === 'response.output_item.done') && item && isCall(item)) {
      currentKey = str(item.id) || callId(item) || str(chunk.output_index)
      upsert(currentKey, item, type.endsWith('.done') ? finalCallInput(item) : '')
      if (typeof chunk.output_index === 'number') keyByIndex.set(chunk.output_index, currentKey)
    } else if (type === 'response.function_call_arguments.delta' || type === 'response.custom_tool_call_input.delta') {
      const entry = calls.get(keyOf(chunk))
      if (entry && typeof chunk.delta === 'string') entry.args += chunk.delta
    } else if (type === 'response.function_call_arguments.done' || type === 'response.custom_tool_call_input.done') {
      const entry = calls.get(keyOf(chunk))
      const args = [chunk.arguments, chunk.input, chunk.delta].find(value => typeof value === 'string')
      if (entry && typeof args === 'string') entry.args = args
    } else if (type === 'response.completed') {
      array((chunk.response as Raw | undefined)?.output).forEach((output, index) => {
        if (!content && output?.type === 'message') {
          content += array(output.content).filter(part => part?.type === 'output_text' && typeof part.text === 'string').map(part => part.text).join('')
        } else if (isCall(output)) {
          upsert(str(output.id) || callId(output) || keyByIndex.get(index) || String(index), output, finalCallInput(output))
        }
      })
    }
  }
  return streamed(content, calls.values())
}

function streamed(content: string, calls: Iterable<{ id: string, name: string, args: string }>): Conversation {
  const blocks = content ? [text(content)] : []
  for (const call of calls) blocks.push(toolUse(call.name, call.args, call.id))
  return { messages: [message('assistant', blocks)] }
}

export const openai: FormatParser = {
  name: 'openai',
  modelHints: ['gpt', 'o1', 'o3'],
  detect(request, response) {
    const messages = Array.isArray(request?.messages) ? array(request.messages) : undefined
    if (!isResponsesRequest(request) && !messages) return 0
    if (isResponsesEvent(response)) return 95
    if (response?.choices || str(response?.object).includes('chat.completion')) return 90
    const type = str(response?.type)
    if (type === 'message' || type.startsWith('content_block')) return 0
    if (isResponsesRequest(request)) return 80
    return messages?.some(m => m?.role === 'system') ? 60 : 0
  },
  request(body) {
    if (!isResponsesRequest(body)) {
      const all = array(body.messages)
      const system = all.filter(m => m?.role === 'system').map(m => (typeof m.content === 'string' ? m.content : ''))
      return { system: system.length ? system.join('\n') : undefined, messages: all.filter(m => m?.role && m.role !== 'system').map(chatMessage) }
    }
    const input = body.input
    const items = typeof input === 'string' ? [message('user', [text(input)])]
      : array(Array.isArray(input) ? input : (input as Raw | undefined)?.messages).map(item => responsesItem(item))
    return typeof body.instructions === 'string'
      ? { system: body.instructions, systemLabel: 'Instructions', messages: items }
      : { messages: items }
  },
  response(body) {
    if (isResponsesEvent(body) || body.object === 'response' || body.output !== undefined) {
      return { messages: array(body.output).filter(item => item?.type === 'message' || isCall(item)).map(item => responsesItem(item, 'assistant')) }
    }
    const msg = array(body.choices)[0]?.message as Raw | undefined
    return { messages: msg ? [chatMessage({ ...msg, role: 'assistant' })] : [] }
  },
  stream(chunks) {
    return chunks.some(isResponsesEvent) ? responsesStream(chunks) : chatStream(chunks)
  },
}
