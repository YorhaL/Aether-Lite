/**
 * OpenAI API 格式解析器
 */

import type {
  ApiFormatParser,
  ParsedConversation,
  ParsedMessage,
  ContentBlock,
  MessageRole,
} from './types'
import {
  createEmptyConversation,
  createMessage,
  createTextBlock,
  createToolUseBlock,
  createToolResultBlock,
  createImageBlock,
  isStreamResponse,
} from './types'
import type { RenderResult } from './render'
import { createEmptyRenderResult } from './render'
import {
  type SharedRenderOptions,
  renderParsedConversation,
  renderStreamFromParser,
} from './sharedRenderer'

/** Raw JSON object from API (loosely typed) */
type RawObject = Record<string, unknown>

const OPENAI_RENDER_OPTIONS: SharedRenderOptions = {
  decodeHtml: true,
}

/**
 * OpenAI API 格式解析器
 */
export class OpenAIParser implements ApiFormatParser {
  readonly format = 'openai' as const
  readonly displayName = 'OpenAI'

  /**
   * 检测是否为 OpenAI 格式（包括 Chat Completions 和 CLI/Responses API）
   */
  detect(requestBody: unknown, responseBody: unknown, hint?: string): number {
    if (hint) {
      const lowerHint = hint.toLowerCase()
      if (lowerHint.includes('openai')) return 100
      if (lowerHint.includes('claude') || lowerHint.includes('gemini')) return 0
    }

    const req = requestBody as RawObject | null | undefined
    const model = (typeof req?.model === 'string' ? req.model : '').toLowerCase()
    if (model.includes('gpt') || model.includes('o1') || model.includes('o3')) return 95

    const isCliFormat = req?.input !== undefined || req?.instructions !== undefined
    const isChatFormat = req?.messages && Array.isArray(req.messages)
    if (!isCliFormat && !isChatFormat) return 0

    const respBody = (isStreamResponse(responseBody)
      ? (responseBody.chunks?.[0] as RawObject | undefined)
      : responseBody) as RawObject | null | undefined

    if (respBody) {
      if (this.isCliResponseEvent(respBody)) return 95
      const respObject = typeof respBody.object === 'string' ? respBody.object : ''
      if (respBody.choices || respObject.includes('chat.completion')) return 90
      const respType = typeof respBody.type === 'string' ? respBody.type : ''
      if (respType === 'message' || respType.startsWith('content_block')) return 0
    }

    if (isCliFormat) return 80

    const messages = req?.messages as RawObject[] | undefined
    if (messages?.some((m: RawObject) => m.role === 'system')) return 60
    return 0
  }

  private isCliResponseEvent(chunk: RawObject | null | undefined): boolean {
    const type = chunk?.type
    if (typeof type !== 'string') return false
    return type.startsWith('response.') || chunk?.object === 'response'
  }

  /**
   * 解析请求体（支持 Chat Completions 和 CLI/Responses API 格式）
   */
  parseRequest(requestBody: unknown): ParsedConversation {
    if (!requestBody) return createEmptyConversation('openai', '无请求体')
    const body = requestBody as RawObject
    const isCliFormat = body.input !== undefined || body.instructions !== undefined
    return isCliFormat ? this.parseCliRequest(body) : this.parseChatRequest(body)
  }

  private parseChatRequest(requestBody: RawObject): ParsedConversation {
    try {
      const result: ParsedConversation = {
        messages: [],
        isStream: requestBody.stream === true,
        apiFormat: 'openai',
        model: typeof requestBody.model === 'string' ? requestBody.model : undefined,
      }

      if (Array.isArray(requestBody.messages)) {
        for (const rawMsg of requestBody.messages) {
          const msg = rawMsg as RawObject
          if (msg.role === 'system') {
            const systemText = typeof msg.content === 'string' ? msg.content : ''
            result.system = result.system ? `${result.system}\n${systemText}` : systemText
            continue
          }
          const parsedMsg = this.parseMessage(msg)
          if (parsedMsg) result.messages.push(parsedMsg)
        }
      }

      return result
    } catch (e) {
      return createEmptyConversation('openai', `解析失败: ${e}`)
    }
  }

  private parseCliRequest(requestBody: RawObject): ParsedConversation {
    try {
      const result: ParsedConversation = {
        messages: [],
        isStream: requestBody.stream === true,
        apiFormat: 'openai',
        model: typeof requestBody.model === 'string' ? requestBody.model : undefined,
      }

      if (typeof requestBody.instructions === 'string') {
        result.system = requestBody.instructions
      }

      const input = requestBody.input
      if (typeof input === 'string') {
        result.messages.push(createMessage('user', [createTextBlock(input)]))
      } else if (Array.isArray(input)) {
        for (const item of input) {
          const parsedMsg = this.parseCliInputItem(item as RawObject)
          if (parsedMsg) result.messages.push(parsedMsg)
        }
      } else if (input && typeof input === 'object') {
        const inputObj = input as RawObject
        if (Array.isArray(inputObj.messages)) {
          for (const item of inputObj.messages) {
            const parsedMsg = this.parseCliInputItem(item as RawObject)
            if (parsedMsg) result.messages.push(parsedMsg)
          }
        }
      }

      return result
    } catch (e) {
      return createEmptyConversation('openai', `CLI 格式解析失败: ${e}`)
    }
  }

  private parseCliInputItem(item: RawObject): ParsedMessage | null {
    if (!item) return null
    const itemType = item.type

    if (itemType === 'message' || item.role) {
      const role = this.mapRole(String(item.role || ''))
      const contentBlocks: ContentBlock[] = []
      const content = item.content
      if (typeof content === 'string') {
        contentBlocks.push(createTextBlock(content))
      } else if (Array.isArray(content)) {
        for (const rawPart of content) {
          const part = rawPart as RawObject
          if (part.type === 'input_text' || part.type === 'output_text' || part.type === 'text') {
            contentBlocks.push(createTextBlock(String(part.text || '')))
          }
        }
      }
      return contentBlocks.length > 0 ? createMessage(role, contentBlocks) : null
    }

    if (this.isResponsesCallItemType(itemType)) {
      return createMessage('assistant', [
        createToolUseBlock(
          this.responsesCallId(item),
          this.responsesCallName(item),
          this.responsesCallInput(item),
        ),
      ])
    }

    if (itemType === 'function_call_output') {
      const toolUseId = String(item.call_id || item.id || '')
      const output = typeof item.output === 'string' ? item.output : JSON.stringify(item.output, null, 2)
      return createMessage('tool', [createToolResultBlock(toolUseId, output)])
    }

    return null
  }

  /**
   * 解析响应体（支持 Chat Completions 和 CLI/Responses API 格式）
   */
  parseResponse(responseBody: unknown): ParsedConversation {
    if (!responseBody) return createEmptyConversation('openai', '无响应体')
    const body = responseBody as RawObject
    const isCliFormat = this.isCliResponseEvent(body) || body.object === 'response' || body.output !== undefined
    return isCliFormat ? this.parseCliResponse(body) : this.parseChatResponse(body)
  }

  private parseChatResponse(responseBody: RawObject): ParsedConversation {
    try {
      const result: ParsedConversation = {
        messages: [],
        isStream: false,
        apiFormat: 'openai',
        model: typeof responseBody.model === 'string' ? responseBody.model : undefined,
      }

      const choices = responseBody.choices as RawObject[] | undefined
      const message = (choices?.[0] as RawObject | undefined)?.message as RawObject | undefined
      if (message) {
        const contentBlocks: ContentBlock[] = []
        if (typeof message.content === 'string') contentBlocks.push(createTextBlock(message.content))
        if (Array.isArray(message.tool_calls)) {
          for (const rawCall of message.tool_calls) {
            const call = rawCall as RawObject
            const fn = call.function as RawObject | undefined
            contentBlocks.push(createToolUseBlock(
              String(call.id || ''),
              String(fn?.name || ''),
              String(fn?.arguments || '{}'),
            ))
          }
        }
        if (contentBlocks.length > 0) result.messages.push(createMessage('assistant', contentBlocks))
      }

      return result
    } catch (e) {
      return createEmptyConversation('openai', `解析失败: ${e}`)
    }
  }

  private parseCliResponse(responseBody: RawObject): ParsedConversation {
    try {
      const result: ParsedConversation = {
        messages: [],
        isStream: false,
        apiFormat: 'openai',
        model: typeof responseBody.model === 'string' ? responseBody.model : undefined,
      }

      const output = responseBody.output
      if (!Array.isArray(output)) return result

      for (const rawItem of output) {
        const item = rawItem as RawObject
        if (item?.type === 'message') {
          const contentBlocks: ContentBlock[] = []
          if (Array.isArray(item.content)) {
            for (const rawContent of item.content) {
              const content = rawContent as RawObject
              if (content?.type === 'output_text' && typeof content?.text === 'string') {
                contentBlocks.push(createTextBlock(content.text))
              }
            }
          }
          if (contentBlocks.length > 0) result.messages.push(createMessage('assistant', contentBlocks))
        } else if (item && this.isResponsesCallItemType(item.type)) {
          result.messages.push(createMessage('assistant', [
            createToolUseBlock(
              this.responsesCallId(item),
              this.responsesCallName(item),
              this.responsesCallInput(item),
            ),
          ]))
        }
      }

      return result
    } catch (e) {
      return createEmptyConversation('openai', `CLI 格式解析失败: ${e}`)
    }
  }

  /**
   * 解析流式响应（支持 Chat Completions 和 CLI/Responses API 格式）
   */
  parseStreamResponse(chunks: unknown[]): ParsedConversation {
    if (!chunks || chunks.length === 0) return createEmptyConversation('openai', '无响应数据')
    const isCliFormat = chunks.some(chunk => this.isCliResponseEvent(chunk as RawObject))
    return isCliFormat ? this.parseCliStreamResponse(chunks) : this.parseChatStreamResponse(chunks)
  }

  private parseChatStreamResponse(chunks: unknown[]): ParsedConversation {
    try {
      const result: ParsedConversation = { messages: [], isStream: true, apiFormat: 'openai' }
      const textParts: string[] = []
      const toolCalls = new Map<number, { name: string; id: string; args: string[] }>()

      for (const rawChunk of chunks) {
        const chunk = rawChunk as RawObject
        if (typeof chunk.model === 'string' && !result.model) result.model = chunk.model

        const delta = ((chunk.choices as RawObject[] | undefined)?.[0] as RawObject | undefined)?.delta as RawObject | undefined
        if (typeof delta?.content === 'string') textParts.push(delta.content)
        if (Array.isArray(delta?.tool_calls)) {
          for (const rawCall of delta.tool_calls as unknown[]) {
            const call = rawCall as RawObject
            const fn = call.function as RawObject | undefined
            const index = typeof call.index === 'number' ? call.index : 0
            let existing = toolCalls.get(index)
            if (!existing) {
              existing = { name: String(fn?.name || ''), id: String(call.id || ''), args: [] }
              toolCalls.set(index, existing)
            }
            if (typeof fn?.name === 'string') existing.name = fn.name
            if (typeof call.id === 'string') existing.id = call.id
            if (typeof fn?.arguments === 'string') existing.args.push(fn.arguments)
          }
        }
      }

      const contentBlocks: ContentBlock[] = []
      if (textParts.length > 0) contentBlocks.push(createTextBlock(textParts.join('')))
      for (const [, call] of toolCalls) {
        contentBlocks.push(createToolUseBlock(call.id, call.name, call.args.join('')))
      }
      if (contentBlocks.length > 0) result.messages.push(createMessage('assistant', contentBlocks))

      return result
    } catch (e) {
      return createEmptyConversation('openai', `解析失败: ${e}`)
    }
  }

  private parseCliStreamResponse(chunks: unknown[]): ParsedConversation {
    try {
      const result: ParsedConversation = { messages: [], isStream: true, apiFormat: 'openai' }
      const textParts: string[] = []
      const toolCalls = new Map<string, { name: string; id: string; args: string[] }>()
      const outputIndexToToolKey = new Map<number, string>()
      let currentToolKey = ''

      const ensureToolCall = (key: string, id: string, name: string, initialInput?: string) => {
        if (!key) return
        const existing = toolCalls.get(key)
        if (existing) {
          if (id) existing.id = id
          if (name) existing.name = name
          if (initialInput) existing.args = [initialInput]
          return
        }
        toolCalls.set(key, { name, id, args: initialInput ? [initialInput] : [] })
      }

      const resolveToolKey = (chunk: RawObject): string => {
        const itemId = typeof chunk.item_id === 'string' ? chunk.item_id : ''
        if (itemId) return itemId
        const outputIndex = typeof chunk.output_index === 'number' ? chunk.output_index : null
        return outputIndex != null ? (outputIndexToToolKey.get(outputIndex) || currentToolKey) : currentToolKey
      }

      for (const rawChunk of chunks) {
        const chunk = rawChunk as RawObject
        const eventType = chunk.type

        if (!result.model) {
          const response = chunk.response as RawObject | undefined
          if (typeof response?.model === 'string') result.model = response.model
        }

        if (eventType === 'response.output_text.delta' || eventType === 'response.outtext.delta') {
          const delta = chunk.delta
          if (typeof delta === 'string') {
            textParts.push(delta)
          } else if (delta && typeof delta === 'object' && typeof (delta as RawObject).text === 'string') {
            textParts.push((delta as RawObject).text as string)
          }
          continue
        }

        if (eventType === 'response.output_item.added' || eventType === 'response.output_item.done') {
          const item = chunk.item as RawObject | undefined
          if (item && this.isResponsesCallItemType(item.type)) {
            const itemId = typeof item.id === 'string' ? item.id : ''
            const toolId = this.responsesCallId(item)
            const key = itemId || toolId || String(chunk.output_index ?? '')
            const input = eventType === 'response.output_item.done' && this.responsesCallHasInput(item)
              ? this.responsesCallInput(item)
              : ''
            ensureToolCall(key, toolId, this.responsesCallName(item), input)
            currentToolKey = key
            if (typeof chunk.output_index === 'number') outputIndexToToolKey.set(chunk.output_index, key)
          }
          continue
        }

        if (
          eventType === 'response.function_call_arguments.delta' ||
          eventType === 'response.custom_tool_call_input.delta'
        ) {
          const key = resolveToolKey(chunk)
          if (typeof chunk.delta === 'string' && key && toolCalls.has(key)) {
            toolCalls.get(key)?.args.push(chunk.delta)
          }
          continue
        }

        if (eventType === 'response.function_call_arguments.done') {
          const key = resolveToolKey(chunk)
          const args = typeof chunk.arguments === 'string'
            ? chunk.arguments
            : typeof chunk.delta === 'string'
              ? chunk.delta
              : null
          const toolCall = key ? toolCalls.get(key) : undefined
          if (toolCall && args != null) toolCall.args = [args]
          continue
        }

        if (eventType === 'response.custom_tool_call_input.done') {
          const key = resolveToolKey(chunk)
          const toolCall = key ? toolCalls.get(key) : undefined
          if (toolCall && typeof chunk.input === 'string') toolCall.args = [chunk.input]
          continue
        }

        if (eventType === 'response.completed') {
          const response = chunk.response as RawObject | undefined
          if (typeof response?.model === 'string' && !result.model) result.model = response.model

          if (Array.isArray(response?.output)) {
            const output = response.output as unknown[]
            for (let index = 0; index < output.length; index++) {
              const item = output[index] as RawObject
              if (textParts.length === 0 && item?.type === 'message' && Array.isArray(item?.content)) {
                for (const rawContent of item.content as unknown[]) {
                  const content = rawContent as RawObject
                  if (content?.type === 'output_text' && typeof content?.text === 'string') {
                    textParts.push(content.text)
                  }
                }
              } else if (this.isResponsesCallItemType(item.type)) {
                const itemId = typeof item.id === 'string' ? item.id : ''
                const toolId = this.responsesCallId(item)
                const key = itemId || toolId || outputIndexToToolKey.get(index) || String(index)
                const input = this.responsesCallHasInput(item) ? this.responsesCallInput(item) : ''
                ensureToolCall(key, toolId, this.responsesCallName(item), input)
              }
            }
          }
          continue
        }
      }

      const contentBlocks: ContentBlock[] = []
      if (textParts.length > 0) contentBlocks.push(createTextBlock(textParts.join('')))
      for (const [, call] of toolCalls) {
        contentBlocks.push(createToolUseBlock(call.id, call.name, call.args.join('')))
      }
      if (contentBlocks.length > 0) result.messages.push(createMessage('assistant', contentBlocks))

      return result
    } catch (e) {
      return createEmptyConversation('openai', `CLI 格式解析失败: ${e}`)
    }
  }

  private parseMessage(msg: RawObject): ParsedMessage | null {
    if (!msg || !msg.role) return null
    const role = this.mapRole(String(msg.role))
    const contentBlocks: ContentBlock[] = []

    if (typeof msg.content === 'string') {
      contentBlocks.push(createTextBlock(msg.content))
    } else if (Array.isArray(msg.content)) {
      for (const rawPart of msg.content) {
        const part = rawPart as RawObject
        if (part.type === 'text') {
          contentBlocks.push(createTextBlock(String(part.text || '')))
        } else if (part.type === 'image_url') {
          const imageUrl = part.image_url as RawObject | undefined
          contentBlocks.push(createImageBlock('url', {
            url: typeof imageUrl?.url === 'string' ? imageUrl.url : undefined,
            alt: '[图片]',
          }))
        }
      }
    }

    if (Array.isArray(msg.tool_calls)) {
      for (const rawCall of msg.tool_calls) {
        const call = rawCall as RawObject
        const fn = call.function as RawObject | undefined
        contentBlocks.push(createToolUseBlock(
          String(call.id || ''),
          String(fn?.name || ''),
          String(fn?.arguments || '{}'),
        ))
      }
    }

    if (msg.tool_call_id) {
      const content = typeof msg.content === 'string' ? msg.content : JSON.stringify(msg.content, null, 2)
      contentBlocks.push(createToolResultBlock(String(msg.tool_call_id), content))
    }

    return contentBlocks.length > 0 ? createMessage(role, contentBlocks) : null
  }

  private isResponsesCallItemType(itemType: unknown): boolean {
    return typeof itemType === 'string' && itemType.endsWith('_call')
  }

  private responsesCallId(item: RawObject): string {
    return String(item.call_id || item.id || '')
  }

  private responsesCallName(item: RawObject): string {
    const name = typeof item.name === 'string' ? item.name.trim() : ''
    if (name) return name
    return typeof item.type === 'string' ? item.type : 'tool_call'
  }

  private responsesCallInputCandidate(item: RawObject): unknown {
    if (item.type === 'function_call') return item.arguments
    if (item.type === 'custom_tool_call') return item.input
    for (const key of ['input', 'arguments', 'action', 'query', 'code', 'prompt']) {
      if (item[key] != null) return item[key]
    }
    return undefined
  }

  private responsesCallInput(item: RawObject): string {
    const input = this.responsesCallInputCandidate(item)
    if (typeof input === 'string') return input
    if (input == null) {
      if (item.type === 'function_call') return '{}'
      if (item.type === 'custom_tool_call') return ''
      return JSON.stringify(item, null, 2)
    }
    return JSON.stringify(input, null, 2)
  }

  private responsesCallHasInput(item: RawObject): boolean {
    const input = this.responsesCallInputCandidate(item)
    if (input == null) return item.type !== 'function_call' && item.type !== 'custom_tool_call'
    return typeof input === 'string' ? input.length > 0 : true
  }

  private mapRole(role: string): MessageRole {
    switch (role) {
      case 'user':
      case 'assistant':
      case 'system':
      case 'tool':
        return role
      default:
        return 'user'
    }
  }

  // ============================================================
  // 渲染方法
  // ============================================================

  renderRequest(requestBody: unknown): RenderResult {
    if (!requestBody) return createEmptyRenderResult('无请求体')
    const body = requestBody as RawObject
    const isCliFormat = body.input !== undefined || body.instructions !== undefined
    return renderParsedConversation(this.parseRequest(body), {
      ...OPENAI_RENDER_OPTIONS,
      systemRoleLabel: isCliFormat ? 'Instructions' : 'System',
      allowEmptySystem: isCliFormat,
    })
  }

  renderResponse(responseBody: unknown): RenderResult {
    if (!responseBody) return createEmptyRenderResult('无响应体')
    if (isStreamResponse(responseBody)) {
      return renderStreamFromParser(
        responseBody.chunks || [],
        chunks => this.parseStreamResponse(chunks),
        OPENAI_RENDER_OPTIONS,
      )
    }
    return renderParsedConversation(this.parseResponse(responseBody), OPENAI_RENDER_OPTIONS)
  }
}

/** 单例实例 */
export const openaiParser = new OpenAIParser()
