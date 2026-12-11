/** Renders Claude / OpenAI / Gemini request and response bodies as chat messages. */
import { claude } from './claude'
import { gemini } from './gemini'
import { openai } from './openai'
import { str, text, type Conversation, type FormatParser, type Raw, type RenderMessage, type RenderResult } from './types'

export type { RenderBlock, RenderMessage, RenderResult } from './types'

const PARSERS: FormatParser[] = [claude, openai, gemini]

type StreamBody = { metadata: { stream: true }, chunks: Raw[] }
const isStreamBody = (body: unknown): body is StreamBody => (
  (body as StreamBody | null)?.metadata?.stream === true && Array.isArray((body as StreamBody).chunks)
)

/** Stored responses may be raw SSE text; turn it into the `{ metadata, chunks }` stream shape. */
function normalizeResponse(body: unknown): unknown {
  if (typeof body !== 'string' || !body.includes('data:')) return body
  const chunks = body.trim().split(/\r?\n\r?\n/).flatMap(event => {
    const payload = event.split(/\r?\n/).map(line => line.trim())
      .filter(line => line.startsWith('data:')).map(line => line.slice(5).trim()).filter(Boolean).join('\n')
    try {
      return payload && payload !== '[DONE]' ? [JSON.parse(payload) as Raw] : []
    } catch {
      return []
    }
  })
  return chunks.length ? { metadata: { stream: true }, chunks } : body
}

function detect(request: unknown, response: unknown, hint?: string): FormatParser | undefined {
  const req = request as Raw | undefined
  const resp = (isStreamBody(response) ? response.chunks[0] : response) as Raw | undefined
  const lowerHint = hint?.toLowerCase() ?? ''
  const model = str(req?.model).toLowerCase()
  let best: FormatParser | undefined
  let bestScore = 0
  for (const parser of PARSERS) {
    const score = lowerHint.includes(parser.name) ? 100
      : PARSERS.some(other => lowerHint.includes(other.name)) ? 0
        : parser.modelHints.some(name => model.includes(name)) ? 95
          : parser.detect(req, resp)
    if (score > bestScore) [best, bestScore] = [parser, score]
  }
  return best
}

const ROLE_LABELS: Record<string, string> = { user: 'User', assistant: 'Assistant', system: 'System', tool: 'Tool' }

function toResult(parser: FormatParser, conversation: Conversation, isStream: boolean): RenderResult {
  const [toolUse, toolResult] = parser.toolLabels ?? ['工具调用', '工具结果']
  const messages: RenderMessage[] = []
  if (conversation.system !== undefined && (conversation.system || conversation.systemLabel)) {
    messages.push({ role: 'system', roleLabel: conversation.systemLabel ?? 'System', badges: [], content: [text(conversation.system)] })
  }
  for (const { role, content } of conversation.messages) {
    if (!content.length) continue
    const types = new Set(content.map(block => block.type))
    const badges: RenderMessage['badges'] = [
      types.has('thinking') && { label: '思考', variant: 'secondary' as const },
      types.has('tool_use') && { label: toolUse, variant: 'outline' as const },
      types.has('tool_result') && { label: toolResult, variant: 'outline' as const },
      types.has('image') && { label: '图片', variant: 'secondary' as const },
    ].filter(badge => badge !== false)
    const roleLabel = role === 'assistant' ? parser.assistantLabel ?? 'Assistant' : ROLE_LABELS[role] ?? role
    messages.push({ role, roleLabel, badges, content })
  }
  return { messages, isStream }
}

function render(kind: 'request' | 'response', body: unknown, other: unknown, hint?: string): RenderResult {
  if (!body) return { messages: [], error: kind === 'request' ? '无请求体' : '无响应体' }
  const parser = kind === 'request' ? detect(body, normalizeResponse(other), hint) : detect(other, body, hint)
  if (!parser) return { messages: [], error: '无法识别的 API 格式' }
  try {
    if (kind === 'request') return toResult(parser, parser.request(body as Raw), (body as Raw).stream === true)
    if (!isStreamBody(body)) return toResult(parser, parser.response(body as Raw), false)
    if (!body.chunks.length) return { messages: [], error: '无响应数据' }
    return toResult(parser, parser.stream(body.chunks.filter(Boolean)), true)
  } catch (error) {
    return { messages: [], error: `解析失败: ${error}` }
  }
}

export const renderRequest = (requestBody: unknown, responseBody?: unknown, formatHint?: string) => (
  render('request', requestBody, responseBody, formatHint)
)

export const renderResponse = (responseBody: unknown, requestBody?: unknown, formatHint?: string) => (
  render('response', normalizeResponse(responseBody), requestBody, formatHint)
)
