/**
 * Gemini API 格式解析器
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
  formatJson,
  renderParsedConversation,
  renderStreamFromParser,
} from './sharedRenderer'

/** Raw JSON object from API (loosely typed) */
type RawObject = Record<string, unknown>

const GEMINI_RENDER_OPTIONS: SharedRenderOptions = {
  assistantLabel: 'Model',
  defaultToolName: '函数调用',
  toolUseBadgeLabel: '函数调用',
  toolResultBadgeLabel: '函数结果',
  includeToolId: false,
}

/**
 * Gemini API 格式解析器
 */
export class GeminiParser implements ApiFormatParser {
  readonly format = 'gemini' as const
  readonly displayName = 'Gemini'

  /**
   * 检测是否为 Gemini 格式
   */
  detect(requestBody: unknown, responseBody: unknown, hint?: string): number {
    if (hint) {
      const lowerHint = hint.toLowerCase()
      if (lowerHint.includes('gemini')) return 100
      if (lowerHint.includes('claude') || lowerHint.includes('openai')) return 0
    }

    const req = requestBody as RawObject | null | undefined
    const model = (typeof req?.model === 'string' ? req.model : '').toLowerCase()
    if (model.includes('gemini')) return 95

    if (req?.contents && Array.isArray(req.contents)) return 90

    const respBody = (isStreamResponse(responseBody)
      ? (responseBody.chunks?.[0] as RawObject | undefined)
      : responseBody) as RawObject | null | undefined

    if (respBody?.candidates) return 85
    return 0
  }

  /**
   * 解析请求体
   */
  parseRequest(requestBody: unknown): ParsedConversation {
    if (!requestBody) {
      return createEmptyConversation('gemini', '无请求体')
    }

    try {
      const body = requestBody as RawObject
      const result: ParsedConversation = {
        messages: [],
        isStream: false,
        apiFormat: 'gemini',
        model: typeof body.model === 'string' ? body.model : undefined,
      }

      const sysInst = (body.system_instruction || body.systemInstruction) as RawObject | undefined
      if (sysInst?.parts && Array.isArray(sysInst.parts)) {
        result.system = (sysInst.parts as RawObject[])
          .filter((p: RawObject) => typeof p.text === 'string')
          .map((p: RawObject) => String(p.text))
          .join('\n')
      }

      if (Array.isArray(body.contents)) {
        for (const content of body.contents) {
          const parsedMsg = this.parseContent(content as RawObject)
          if (parsedMsg) result.messages.push(parsedMsg)
        }
      }

      return result
    } catch (e) {
      return createEmptyConversation('gemini', `解析失败: ${e}`)
    }
  }

  /**
   * 解析响应体
   */
  parseResponse(responseBody: unknown): ParsedConversation {
    if (!responseBody) {
      return createEmptyConversation('gemini', '无响应体')
    }

    try {
      const body = responseBody as RawObject
      const result: ParsedConversation = {
        messages: [],
        isStream: false,
        apiFormat: 'gemini',
      }

      const candidateParts = this.getCandidateParts(body)
      if (candidateParts.length > 0) {
        const contentBlocks = this.parseParts(candidateParts)
        if (contentBlocks.length > 0) {
          result.messages.push(createMessage('assistant', contentBlocks))
          return result
        }
      }

      const unifiedMessages = this.parseUnifiedOutputMessages(body)
      if (unifiedMessages.length > 0) {
        result.messages.push(...unifiedMessages)
      }

      return result
    } catch (e) {
      return createEmptyConversation('gemini', `解析失败: ${e}`)
    }
  }

  /**
   * 解析流式响应
   */
  parseStreamResponse(chunks: unknown[]): ParsedConversation {
    if (!chunks || chunks.length === 0) {
      return createEmptyConversation('gemini', '无响应数据')
    }

    try {
      const result: ParsedConversation = {
        messages: [],
        isStream: true,
        apiFormat: 'gemini',
      }

      const textParts: string[] = []
      const toolCalls: { name: string; args: Record<string, unknown> }[] = []

      for (const rawChunk of chunks) {
        const chunk = rawChunk as RawObject
        const candidates = chunk.candidates as RawObject[] | undefined
        const firstCandidate = candidates?.[0] as RawObject | undefined
        const candidateContent = firstCandidate?.content as RawObject | undefined
        const parts = candidateContent?.parts as RawObject[] | undefined
        if (parts) {
          for (const part of parts) {
            if (typeof part.text === 'string') {
              textParts.push(part.text)
            } else if (part.functionCall) {
              const fc = part.functionCall as RawObject
              toolCalls.push({
                name: String(fc.name || ''),
                args: (fc.args as Record<string, unknown>) || {},
              })
            }
          }
        }
      }

      const contentBlocks: ContentBlock[] = []
      if (textParts.length > 0) contentBlocks.push(createTextBlock(textParts.join('')))
      for (const call of toolCalls) {
        contentBlocks.push(createToolUseBlock('', call.name || '', call.args || {}))
      }

      if (contentBlocks.length > 0) {
        result.messages.push(createMessage('assistant', contentBlocks))
      }

      return result
    } catch (e) {
      return createEmptyConversation('gemini', `解析失败: ${e}`)
    }
  }

  private parseContent(content: RawObject): ParsedMessage | null {
    if (!content) return null
    const role = this.mapRole(typeof content.role === 'string' ? content.role : undefined)
    const parts = Array.isArray(content.parts) ? content.parts as RawObject[] : []
    const contentBlocks = this.parseParts(parts)
    return contentBlocks.length > 0 ? createMessage(role, contentBlocks) : null
  }

  private parseParts(parts: RawObject[]): ContentBlock[] {
    const result: ContentBlock[] = []
    for (const part of parts) {
      const block = this.parsePart(part)
      if (block) result.push(block)
    }
    return result
  }

  private parsePart(part: RawObject): ContentBlock | null {
    if (!part) return null
    if (part.text !== undefined) return createTextBlock(String(part.text))

    if (part.inlineData) {
      const inlineData = part.inlineData as RawObject
      return createImageBlock('base64', {
        data: typeof inlineData.data === 'string' ? inlineData.data : undefined,
        mimeType: typeof inlineData.mimeType === 'string' ? inlineData.mimeType : undefined,
      })
    }

    if (part.functionCall) {
      const fc = part.functionCall as RawObject
      return createToolUseBlock('', String(fc.name || ''), (fc.args as Record<string, unknown>) || {})
    }

    if (part.functionResponse) {
      const fr = part.functionResponse as RawObject
      return createToolResultBlock('', formatJson(fr.response))
    }

    return null
  }

  private mapRole(role: string | undefined): MessageRole {
    return role === 'model' ? 'assistant' : 'user'
  }

  private getCandidateParts(body: RawObject): RawObject[] {
    const candidates = body.candidates as RawObject[] | undefined
    const candidate = candidates?.[0] as RawObject | undefined
    const candidateContent = candidate?.content as RawObject | undefined
    return Array.isArray(candidateContent?.parts) ? (candidateContent.parts as RawObject[]) : []
  }

  private parseUnifiedOutputMessages(body: RawObject): ParsedMessage[] {
    const output = body.output
    if (!Array.isArray(output)) return []

    const messages: ParsedMessage[] = []
    for (const rawItem of output) {
      const item = rawItem as RawObject
      if (item?.type !== 'message') continue
      const texts = this.extractUnifiedOutputTexts(item.content)
      if (texts.length === 0) continue
      messages.push(createMessage(
        this.mapUnifiedOutputRole(item.role),
        texts.map(text => createTextBlock(text)),
      ))
    }
    return messages
  }

  private extractUnifiedOutputTexts(content: unknown): string[] {
    if (typeof content === 'string') return content ? [content] : []
    if (!Array.isArray(content)) return []

    const texts: string[] = []
    for (const rawPart of content) {
      const part = rawPart as RawObject
      if (
        (part.type === 'output_text' || part.type === 'text' || part.type === 'input_text') &&
        typeof part.text === 'string'
      ) {
        texts.push(part.text)
      }
    }
    return texts
  }

  private mapUnifiedOutputRole(role: unknown): MessageRole {
    if (role === 'assistant' || role === 'model') return 'assistant'
    if (role === 'user') return 'user'
    if (role === 'system') return 'system'
    if (role === 'tool') return 'tool'
    return 'assistant'
  }

  // ============================================================
  // 渲染方法
  // ============================================================

  renderRequest(requestBody: unknown): RenderResult {
    if (!requestBody) return createEmptyRenderResult('无请求体')
    return renderParsedConversation(this.parseRequest(requestBody), GEMINI_RENDER_OPTIONS)
  }

  renderResponse(responseBody: unknown): RenderResult {
    if (!responseBody) return createEmptyRenderResult('无响应体')
    if (isStreamResponse(responseBody)) {
      return renderStreamFromParser(
        responseBody.chunks || [],
        chunks => this.parseStreamResponse(chunks),
        GEMINI_RENDER_OPTIONS,
      )
    }
    return renderParsedConversation(this.parseResponse(responseBody), GEMINI_RENDER_OPTIONS)
  }
}

/** 单例实例 */
export const geminiParser = new GeminiParser()
