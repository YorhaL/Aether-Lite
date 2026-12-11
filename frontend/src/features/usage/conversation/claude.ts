import { translate } from '@/i18n'
import {
  array, base64Image, image, message, str, text, toolResult, toolUse,
  type FormatParser, type MessageRole, type Raw, type RenderBlock,
} from './types'

const thinking = (content: string): RenderBlock => ({ type: 'thinking', title: `思考过程 (${content.length} 字符)`, content })

function claudeImage(block: Raw): RenderBlock {
  const source = block.source as Raw | undefined
  if (source?.type === 'base64') return base64Image(source.data, source.media_type)
  if (source?.type === 'url') return image(source.url, source.media_type)
  return image(undefined, undefined, '[图片]')
}

function toolResultText(content: unknown): string {
  if (typeof content === 'string') return content
  const parts = array(content).flatMap(item => (
    item?.type === 'text' ? [str(item.text)] : item?.type === 'image' ? [translate('ui.imagea71f445')] : []
  ))
  return parts.length ? parts.filter(Boolean).join('\n') : JSON.stringify(content, null, 2) ?? ''
}

function contentBlock(block: Raw): RenderBlock | null {
  switch (block?.type) {
    case 'text': return text(str(block.text))
    case 'thinking': return thinking(str(block.thinking))
    case 'tool_use': return toolUse(str(block.name), block.input ?? {}, str(block.id))
    case 'tool_result': return toolResult(toolResultText(block.content), Boolean(block.is_error))
    case 'image': return claudeImage(block)
    default: return null
  }
}

const contentBlocks = (content: unknown) => (
  typeof content === 'string' ? [text(content)] : array(content).map(contentBlock).filter(block => block !== null)
)

export const claude: FormatParser = {
  name: 'claude',
  modelHints: ['claude'],
  detect(request, response) {
    if (!Array.isArray(request?.messages)) return 0
    const type = str(response?.type)
    if (type === 'message' || type.startsWith('content_block') || type.startsWith('message_')) return 90
    if (response?.choices || str(response?.object).includes('chat.completion')) return 0
    return request.system !== undefined ? 70 : 50
  },
  request(body) {
    const system = typeof body.system === 'string' ? body.system
      : Array.isArray(body.system) ? array(body.system).filter(b => b.type === 'text').map(b => str(b.text)).join('\n') : undefined
    return {
      system: system || undefined,
      messages: array(body.messages).filter(m => m?.role).map(m => message(m.role as MessageRole, contentBlocks(m.content))),
    }
  },
  response(body) {
    return { messages: [message('assistant', Array.isArray(body.content) ? contentBlocks(body.content) : [])] }
  },
  stream(chunks) {
    const blocks = new Map<number, { type: unknown, content: string, name: string, id: string }>()
    for (const chunk of chunks) {
      const index = typeof chunk.index === 'number' ? chunk.index : 0
      const start = chunk.content_block as Raw | undefined
      const delta = chunk.delta as Raw | undefined
      const block = blocks.get(index)
      if (chunk.type === 'content_block_start' && start && ['text', 'thinking', 'tool_use'].includes(str(start.type))) {
        blocks.set(index, { type: start.type, content: str(start.text ?? start.thinking), name: str(start.name), id: str(start.id) })
      } else if (chunk.type === 'content_block_delta' && delta && block) {
        block.content += str(delta.text ?? delta.thinking ?? delta.partial_json)
      }
    }
    const content = [...blocks].sort(([a], [b]) => a - b).map(([, block]) => (
      block.type === 'text' ? text(block.content)
        : block.type === 'thinking' ? thinking(block.content)
          : toolUse(block.name, block.content || '{}', block.id)
    ))
    return { messages: [message('assistant', content)] }
  },
}
