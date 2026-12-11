import { translate } from '@/i18n'
import type { ContentBlock, MessageRole, ParsedConversation } from './types'
import type { BadgeRenderBlock, RenderBlock, RenderResult } from './render'
import {
  createBadgeBlock,
  createCodeBlock,
  createCollapsibleBlock,
  createEmptyRenderResult,
  createErrorBlock as createErrorRenderBlock,
  createImageBlock as createImageRenderBlock,
  createMessageBlock,
  createTextBlock as createTextRenderBlock,
  createToolResultBlock as createToolResultRenderBlock,
  createToolUseBlock as createToolUseRenderBlock,
} from './render'

export interface SharedRenderOptions {
  assistantLabel?: string
  systemRoleLabel?: string
  allowEmptySystem?: boolean
  defaultToolName?: string
  toolUseBadgeLabel?: string
  toolResultBadgeLabel?: string
  includeThinking?: boolean
  includeError?: boolean
  includeToolId?: boolean
  decodeHtml?: boolean
  defaultImageAlt?: string
  omitEmptyBadges?: boolean
}

type JsonParseResult =
  | { ok: true; value: unknown }
  | { ok: false }

const HTML_ENTITY_MAP: Record<string, string> = {
  amp: '&',
  apos: "'",
  gt: '>',
  lt: '<',
  nbsp: '\u00A0',
  quot: '"',
}

function parseJsonString(input: string): JsonParseResult {
  try {
    return { ok: true, value: JSON.parse(input) as unknown }
  } catch {
    return { ok: false }
  }
}

function decodeHtmlEntityToken(entity: string): string {
  const normalized = entity.toLowerCase()
  const named = HTML_ENTITY_MAP[normalized]
  if (named !== undefined) return named

  if (normalized.startsWith('#x')) {
    const codePoint = Number.parseInt(normalized.slice(2), 16)
    if (Number.isFinite(codePoint) && codePoint >= 0 && codePoint <= 0x10FFFF) {
      return String.fromCodePoint(codePoint)
    }
  } else if (normalized.startsWith('#')) {
    const codePoint = Number.parseInt(normalized.slice(1), 10)
    if (Number.isFinite(codePoint) && codePoint >= 0 && codePoint <= 0x10FFFF) {
      return String.fromCodePoint(codePoint)
    }
  }

  return `&${entity};`
}

function decodeHtmlEntities(input: string): string {
  let decoded = input
  for (let pass = 0; pass < 3; pass += 1) {
    const next = decoded.replace(
      /&(#x[0-9a-f]+|#\d+|[a-z][a-z0-9]+);/gi,
      (_match, entity: string) => decodeHtmlEntityToken(entity),
    )
    if (next === decoded) break
    decoded = next
  }
  return decoded
}

/** 格式化 JSON（可选支持先解码 HTML 实体再格式化） */
export function formatJson(input: unknown, options?: { decodeHtml?: boolean }): string {
  if (typeof input === 'string') {
    const parsed = parseJsonString(input)
    if (parsed.ok) return JSON.stringify(parsed.value, null, 2)

    if (options?.decodeHtml) {
      const decoded = decodeHtmlEntities(input)
      if (decoded !== input) {
        const parsedDecoded = parseJsonString(decoded)
        if (parsedDecoded.ok) return JSON.stringify(parsedDecoded.value, null, 2)
        return decoded
      }
    }

    return input
  }
  return JSON.stringify(input, null, 2)
}

/** 格式化已解析的工具结果内容 */
export function formatParsedToolResultContent(content: ContentBlock[]): string {
  return content
    .map(block => {
      if (block.type === 'text') return block.text
      if (block.type === 'image') return translate('ui.imagea71f445')
      if (block.type === 'error') return `[错误: ${block.message}]`
      return ''
    })
    .filter(Boolean)
    .join('\n')
}

/** 获取角色显示标签 */
export function getRoleLabel(role: MessageRole, assistantLabel = 'Assistant'): string {
  switch (role) {
    case 'user': return 'User'
    case 'assistant': return assistantLabel
    case 'system': return 'System'
    case 'tool': return 'Tool'
    default: return role
  }
}

/** 渲染单个已解析的内容块 */
export function renderParsedContentBlock(
  block: ContentBlock,
  options: SharedRenderOptions = {},
): RenderBlock | null {
  switch (block.type) {
    case 'text':
      return createTextRenderBlock(block.text)

    case 'thinking':
      if (!options.includeThinking) return null
      return createCollapsibleBlock(
        `思考过程 (${block.thinking.length} 字符)`,
        [createCodeBlock(block.thinking)],
        { defaultOpen: false, className: 'thinking-block' },
      )

    case 'tool_use':
      return createToolUseRenderBlock(
        block.toolName || options.defaultToolName || '工具调用',
        formatJson(block.input, { decodeHtml: options.decodeHtml }),
        options.includeToolId === false ? undefined : (block.toolId || undefined),
      )

    case 'tool_result': {
      const content = typeof block.content === 'string'
        ? block.content
        : formatParsedToolResultContent(block.content)
      return createToolResultRenderBlock(content, block.isError)
    }

    case 'image': {
      const src = block.sourceType === 'base64'
        ? (block.data !== undefined ? `data:${block.mimeType || 'image/png'};base64,${block.data}` : undefined)
        : block.url
      const alt = block.alt ?? options.defaultImageAlt
      return createImageRenderBlock({
        ...(src !== undefined ? { src } : {}),
        ...(block.mimeType !== undefined ? { mimeType: block.mimeType } : {}),
        ...(alt !== undefined ? { alt } : {}),
      })
    }

    case 'error':
      return options.includeError ? createErrorRenderBlock(block.message, block.code) : null

    default:
      return null
  }
}

/** 渲染已解析的内容块数组 */
export function renderParsedContentBlocks(
  blocks: ContentBlock[],
  options: SharedRenderOptions = {},
): RenderBlock[] {
  const result: RenderBlock[] = []
  for (const block of blocks) {
    const rendered = renderParsedContentBlock(block, options)
    if (rendered) result.push(rendered)
  }
  return result
}

/** 获取已解析内容的徽章 */
export function getBadgesForParsedContent(
  content: ContentBlock[],
  options: SharedRenderOptions = {},
): BadgeRenderBlock[] {
  const badges: BadgeRenderBlock[] = []
  const types = new Set(content.map(b => b.type))

  if (options.includeThinking && types.has('thinking')) {
    badges.push(createBadgeBlock('思考', 'secondary'))
  }
  if (types.has('tool_use')) {
    badges.push(createBadgeBlock(options.toolUseBadgeLabel || '工具调用', 'outline'))
  }
  if (types.has('tool_result')) {
    badges.push(createBadgeBlock(options.toolResultBadgeLabel || '工具结果', 'outline'))
  }
  if (types.has('image')) {
    badges.push(createBadgeBlock('图片', 'secondary'))
  }

  return badges
}

/** 将已解析的对话结构转换为渲染块列表 */
export function renderParsedConversation(
  parsed: ParsedConversation,
  options: SharedRenderOptions = {},
): RenderResult {
  if (parsed.parseError) {
    return createEmptyRenderResult(parsed.parseError)
  }

  const blocks: RenderBlock[] = []

  if (parsed.system !== undefined && (options.allowEmptySystem || parsed.system)) {
    blocks.push(createMessageBlock('system', [
      createTextRenderBlock(parsed.system),
    ], { roleLabel: options.systemRoleLabel || 'System' }))
  }

  for (const msg of parsed.messages) {
    const contentBlocks = renderParsedContentBlocks(msg.content, options)
    if (contentBlocks.length > 0) {
      const badges = getBadgesForParsedContent(msg.content, options)
      blocks.push(createMessageBlock(msg.role, contentBlocks, {
        roleLabel: getRoleLabel(msg.role, options.assistantLabel),
        badges: options.omitEmptyBadges === false ? badges : (badges.length > 0 ? badges : undefined),
      }))
    }
  }

  return { blocks, isStream: parsed.isStream }
}

/** 通用的流式响应渲染入口 */
export function renderStreamFromParser(
  chunks: unknown[],
  parseStream: (chunks: unknown[]) => ParsedConversation,
  options: SharedRenderOptions = {},
): RenderResult {
  if (!chunks || chunks.length === 0) {
    return createEmptyRenderResult('无响应数据')
  }

  try {
    const parsed = parseStream(chunks)
    return renderParsedConversation(parsed, {
      ...options,
      defaultImageAlt: options.defaultImageAlt ?? '图片',
    })
  } catch (e) {
    return createEmptyRenderResult(`渲染失败: ${e}`)
  }
}
