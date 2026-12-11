/**
 * Claude API 格式解析器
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
  createThinkingBlock,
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

const CLAUDE_RENDER_OPTIONS: SharedRenderOptions = {
  includeThinking: true,
  includeError: true,
  omitEmptyBadges: false,
}

/**
 * Claude API 格式解析器
 */
export class ClaudeParser implements ApiFormatParser {
  readonly format = 'claude' as const
  readonly displayName = 'Claude'

  /**
   * 检测是否为 Claude 格式
   */
  detect(requestBody: unknown, responseBody: unknown, hint?: string): number {
    if (hint) {
      const lowerHint = hint.toLowerCase()
      if (lowerHint.includes('claude')) return 100
      if (lowerHint.includes('openai') || lowerHint.includes('gemini')) return 0
    }

    const req = requestBody as RawObject | null | undefined
    const model = (typeof req?.model === 'string' ? req.model : '').toLowerCase()
    if (model.includes('claude')) return 95

    if (!req?.messages || !Array.isArray(req.messages)) {
      return 0
    }

    const respBody = (isStreamResponse(responseBody)
      ? (responseBody.chunks?.[0] as RawObject | undefined)
      : responseBody) as RawObject | null | undefined

    if (respBody) {
      const respType = typeof respBody.type === 'string' ? respBody.type : ''
      if (
        respType === 'message' ||
        respType.startsWith('content_block') ||
        respType.startsWith('message_')
      ) {
        return 90
      }
      const respObject = typeof respBody.object === 'string' ? respBody.object : ''
      if (respBody.choices || respObject.includes('chat.completion')) {
        return 0
      }
    }

    if (req.system !== undefined) {
      return 70
    }

    return 50
  }

  /**
   * 解析请求体
   */
  parseRequest(requestBody: unknown): ParsedConversation {
    if (!requestBody) {
      return createEmptyConversation('claude', '无请求体')
    }

    try {
      const body = requestBody as RawObject
      const result: ParsedConversation = {
        messages: [],
        isStream: body.stream === true,
        apiFormat: 'claude',
        model: typeof body.model === 'string' ? body.model : undefined,
      }

      result.system = this.extractSystemPrompt(body.system)

      if (Array.isArray(body.messages)) {
        for (const msg of body.messages) {
          const parsedMsg = this.parseMessage(msg as RawObject)
          if (parsedMsg) result.messages.push(parsedMsg)
        }
      }

      return result
    } catch (e) {
      return createEmptyConversation('claude', `解析失败: ${e}`)
    }
  }

  /**
   * 解析响应体
   */
  parseResponse(responseBody: unknown): ParsedConversation {
    if (!responseBody) {
      return createEmptyConversation('claude', '无响应体')
    }

    try {
      const body = responseBody as RawObject
      const result: ParsedConversation = {
        messages: [],
        isStream: false,
        apiFormat: 'claude',
        model: typeof body.model === 'string' ? body.model : undefined,
      }

      if (Array.isArray(body.content)) {
        const contentBlocks = this.parseContentBlocks(body.content as RawObject[], 'assistant')
        if (contentBlocks.length > 0) {
          result.messages.push(createMessage('assistant', contentBlocks))
        }
      }

      return result
    } catch (e) {
      return createEmptyConversation('claude', `解析失败: ${e}`)
    }
  }

  /**
   * 解析流式响应
   */
  parseStreamResponse(chunks: unknown[]): ParsedConversation {
    if (!chunks || chunks.length === 0) {
      return createEmptyConversation('claude', '无响应数据')
    }

    try {
      const result: ParsedConversation = {
        messages: [],
        isStream: true,
        apiFormat: 'claude',
      }

      const blocks = new Map<number, {
        type: ContentBlock['type']
        parts: string[]
        metadata?: Record<string, string>
      }>()

      for (const rawChunk of chunks) {
        const chunk = rawChunk as RawObject
        const chunkMessage = chunk.message as RawObject | undefined
        if (typeof chunkMessage?.model === 'string' && !result.model) {
          result.model = chunkMessage.model
        }

        if (chunk.type === 'content_block_start') {
          const index = typeof chunk.index === 'number' ? chunk.index : 0
          const block = chunk.content_block as RawObject | undefined
          if (block?.type === 'text') {
            blocks.set(index, { type: 'text', parts: [String(block.text || '')] })
          } else if (block?.type === 'thinking') {
            blocks.set(index, {
              type: 'thinking',
              parts: [String(block.thinking || '')],
              metadata: { signature: String(block.signature || '') },
            })
          } else if (block?.type === 'tool_use') {
            blocks.set(index, {
              type: 'tool_use',
              parts: [],
              metadata: { toolName: String(block.name || ''), toolId: String(block.id || '') },
            })
          }
        } else if (chunk.type === 'content_block_delta') {
          const index = typeof chunk.index === 'number' ? chunk.index : 0
          const delta = chunk.delta as RawObject | undefined
          const block = blocks.get(index)
          if (block && delta) {
            if (delta.type === 'text_delta') {
              block.parts.push(String(delta.text || ''))
            } else if (delta.type === 'thinking_delta') {
              block.parts.push(String(delta.thinking || ''))
            } else if (delta.type === 'input_json_delta') {
              block.parts.push(String(delta.partial_json || ''))
            } else if (delta.type === 'signature_delta') {
              block.metadata = block.metadata || {}
              block.metadata.signature = (block.metadata.signature || '') + String(delta.signature || '')
            }
          }
        }
      }

      const contentBlocks: ContentBlock[] = []
      const sortedEntries = Array.from(blocks.entries()).sort((a, b) => a[0] - b[0])

      for (const [, block] of sortedEntries) {
        const content = block.parts.join('')
        switch (block.type) {
          case 'text':
            contentBlocks.push(createTextBlock(content))
            break
          case 'thinking':
            contentBlocks.push(createThinkingBlock(content, block.metadata?.signature))
            break
          case 'tool_use':
            contentBlocks.push(createToolUseBlock(
              block.metadata?.toolId || '',
              block.metadata?.toolName || '',
              content || '{}',
            ))
            break
        }
      }

      if (contentBlocks.length > 0) {
        result.messages.push(createMessage('assistant', contentBlocks))
      }

      return result
    } catch (e) {
      return createEmptyConversation('claude', `解析失败: ${e}`)
    }
  }

  private extractSystemPrompt(system: unknown): string | undefined {
    if (!system) return undefined
    if (typeof system === 'string') return system
    if (Array.isArray(system)) {
      return system
        .filter((b: RawObject) => b.type === 'text')
        .map((b: RawObject) => String(b.text || ''))
        .join('\n')
    }
    return undefined
  }

  private parseMessage(msg: RawObject): ParsedMessage | null {
    if (!msg || !msg.role) return null
    const role = msg.role as MessageRole
    const contentBlocks = this.parseMessageContent(msg.content, role)
    return contentBlocks.length > 0 ? createMessage(role, contentBlocks) : null
  }

  private parseMessageContent(content: unknown, role: MessageRole): ContentBlock[] {
    if (typeof content === 'string') return [createTextBlock(content)]
    if (Array.isArray(content)) return this.parseContentBlocks(content as RawObject[], role)
    return []
  }

  private parseContentBlocks(blocks: RawObject[], role: MessageRole): ContentBlock[] {
    const result: ContentBlock[] = []
    for (const block of blocks) {
      const parsed = this.parseContentBlock(block, role)
      if (parsed) result.push(parsed)
    }
    return result
  }

  private parseContentBlock(block: RawObject, _role: MessageRole): ContentBlock | null {
    if (!block || !block.type) return null

    switch (block.type) {
      case 'text':
        return createTextBlock(String(block.text || ''))
      case 'thinking':
        return createThinkingBlock(
          String(block.thinking || ''),
          typeof block.signature === 'string' ? block.signature : undefined,
        )
      case 'tool_use':
        return createToolUseBlock(
          String(block.id || ''),
          String(block.name || ''),
          (block.input as Record<string, unknown>) || {},
        )
      case 'tool_result':
        return createToolResultBlock(
          String(block.tool_use_id || ''),
          this.parseToolResultContent(block.content),
          block.is_error as boolean | undefined,
        )
      case 'image':
        return this.parseImageBlock(block)
      default:
        return null
    }
  }

  private parseImageBlock(block: RawObject): ContentBlock | null {
    const source = block.source as RawObject | undefined
    if (!source) return createImageBlock('base64', { alt: '[图片]' })

    if (source.type === 'base64') {
      return createImageBlock('base64', {
        data: typeof source.data === 'string' ? source.data : undefined,
        mimeType: typeof source.media_type === 'string' ? source.media_type : undefined,
      })
    }

    if (source.type === 'url') {
      return createImageBlock('url', {
        url: typeof source.url === 'string' ? source.url : undefined,
        mimeType: typeof source.media_type === 'string' ? source.media_type : undefined,
      })
    }

    return createImageBlock('base64', { alt: '[图片]' })
  }

  private parseToolResultContent(content: unknown): string | ContentBlock[] {
    if (typeof content === 'string') return content

    if (Array.isArray(content)) {
      const blocks: ContentBlock[] = []
      for (const rawItem of content) {
        const item = rawItem as RawObject
        if (item.type === 'text') {
          blocks.push(createTextBlock(String(item.text || '')))
        } else if (item.type === 'image') {
          const imgBlock = this.parseImageBlock(item)
          if (imgBlock) blocks.push(imgBlock)
        }
      }
      return blocks.length > 0 ? blocks : JSON.stringify(content, null, 2)
    }

    return JSON.stringify(content, null, 2)
  }

  // ============================================================
  // 渲染方法
  // ============================================================

  renderRequest(requestBody: unknown): RenderResult {
    if (!requestBody) return createEmptyRenderResult('无请求体')
    return renderParsedConversation(this.parseRequest(requestBody), CLAUDE_RENDER_OPTIONS)
  }

  renderResponse(responseBody: unknown): RenderResult {
    if (!responseBody) return createEmptyRenderResult('无响应体')
    if (isStreamResponse(responseBody)) {
      return renderStreamFromParser(
        responseBody.chunks || [],
        chunks => this.parseStreamResponse(chunks),
        CLAUDE_RENDER_OPTIONS,
      )
    }
    return renderParsedConversation(this.parseResponse(responseBody), CLAUDE_RENDER_OPTIONS)
  }
}

/** 单例实例 */
export const claudeParser = new ClaudeParser()
