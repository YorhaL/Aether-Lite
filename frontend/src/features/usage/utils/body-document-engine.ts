import { renderRequest, renderResponse, type RenderBlock, type RenderMessage, type RenderResult } from '../conversation'
import { createJsonPager } from './json-viewer'
import {
  BodyDocumentError, MAX_BODY_BYTES, MAX_ENCODED_BODY_BYTES,
  type BodyConversationOptions, type BodyConversationPage, type BodyEncoding,
} from './body-document-protocol'

const MESSAGES_PER_PAGE = 10
const BLOCKS_PER_PAGE = 200

/** Streams (optionally gunzips) and parses a captured body, enforcing the decompressed size limit. */
export async function decodeBody(bytes: ArrayBuffer, encoding: BodyEncoding, limit = MAX_BODY_BYTES) {
  if (bytes.byteLength > MAX_ENCODED_BODY_BYTES) throw new BodyDocumentError('too_large')
  if (encoding === 'gzip' && typeof globalThis.DecompressionStream === 'undefined') throw new BodyDocumentError('unsupported')
  const source = new ReadableStream<Uint8Array>({
    start(controller) {
      controller.enqueue(new Uint8Array(bytes))
      controller.close()
    },
  })
  const reader = (encoding === 'gzip' ? source.pipeThrough(new DecompressionStream('gzip')) : source).getReader()
  const decoder = new TextDecoder('utf-8', { fatal: true })
  let text = ''
  let byteLength = 0
  try {
    for (let chunk = await reader.read(); !chunk.done; chunk = await reader.read()) {
      byteLength += chunk.value.byteLength
      if (byteLength > limit) throw new BodyDocumentError('too_large')
      text += decoder.decode(chunk.value, { stream: true })
    }
    return { value: JSON.parse(text + decoder.decode()) as unknown, byteLength }
  } catch (error) {
    await reader.cancel().catch(() => undefined)
    throw error instanceof BodyDocumentError ? error : new BodyDocumentError('decode_failed')
  } finally {
    reader.releaseLock()
  }
}

/** Worker-side model of one decoded body: paged JSON lines, paged conversation previews and full-text copy. */
export class BodyDocumentEngine {
  readonly json: ReturnType<typeof createJsonPager>
  private conversation?: { key: string, result: RenderResult }

  constructor(private readonly value: unknown) {
    this.json = createJsonPager(value)
  }

  private render({ kind, apiFormat }: BodyConversationOptions): RenderResult {
    const key = `${kind}:${apiFormat ?? ''}`
    if (this.conversation?.key !== key) {
      const render = kind === 'request' ? renderRequest : renderResponse
      this.conversation = { key, result: render(this.value, undefined, apiFormat) }
    }
    return this.conversation.result
  }

  /** One page of messages with text bounded by `previewLimit`; `copy` always returns the full content. */
  conversationPage(options: BodyConversationOptions): BodyConversationPage {
    const result = this.render(options)
    const first = Math.max(0, options.page ?? 0) * MESSAGES_PER_PAGE
    let budget = Math.min(Math.max(options.previewLimit ?? 64_000, 1000), 1_024_000)
    let blocksLeft = BLOCKS_PER_PAGE
    let truncated = false
    const clip = (value: string) => {
      if (value.length <= budget) {
        budget -= value.length
        return value
      }
      truncated = true
      const preview = value.slice(0, budget)
      budget = 0
      return `${preview}…（内容较长，复制可获取完整内容）`
    }
    const clipBlock = (block: RenderBlock): RenderBlock => {
      if (block.type === 'image' && block.src && block.src.length > budget) {
        truncated = true
        return { ...block, src: undefined, alt: '图片较大，请复制正文查看完整内容' }
      }
      return Object.fromEntries(Object.entries(block).map(([key, value]) => (
        [key, typeof value === 'string' && key !== 'type' ? clip(value) : value]
      ))) as RenderBlock
    }
    const messages: RenderMessage[] = []
    const exhausted = () => (budget <= 0 || blocksLeft <= 0) && (truncated = true)
    for (const message of result.messages.slice(first, first + MESSAGES_PER_PAGE)) {
      if (exhausted()) break
      const content: RenderBlock[] = []
      for (const block of message.content) {
        if (exhausted()) break
        blocksLeft -= 1
        content.push(clipBlock(block))
      }
      messages.push({ ...message, content })
    }
    return {
      result: { messages, isStream: result.isStream, error: result.error?.slice(0, 2000) },
      hasNext: result.messages.length > first + MESSAGES_PER_PAGE,
      truncated,
    }
  }

  copy(conversation?: BodyConversationOptions): string {
    if (!conversation) return JSON.stringify(this.value, null, 2)
    const result = this.render(conversation)
    if (result.error) return `[Error] ${result.error}`
    return result.messages.map(message => (
      `[${message.roleLabel}]\n${message.content.map(blockText).filter(Boolean).join('\n\n')}`
    )).join('\n\n---\n\n')
  }
}

function blockText(block: RenderBlock): string {
  switch (block.type) {
    case 'text': return block.content
    case 'thinking': return `[${block.title}]\n\`\`\`\n${block.content}\n\`\`\``
    case 'image': return `[Image: ${block.mimeType || block.alt || 'unknown'}]`
    case 'tool_use': return `[Tool: ${block.toolName}]\n${block.input}`
    case 'tool_result': return `[Tool Result${block.isError ? ' (Error)' : ''}]\n${block.content}`
  }
}
