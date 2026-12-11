export type ApiFormat = 'claude' | 'openai' | 'gemini'
export type MessageRole = 'system' | 'user' | 'assistant' | 'tool'
export type Raw = Record<string, unknown>

export type RenderBlock =
  | { type: 'text', content: string }
  | { type: 'thinking', title: string, content: string }
  | { type: 'image', src?: string, alt?: string, mimeType?: string }
  | { type: 'tool_use', toolName: string, toolId?: string, input: string }
  | { type: 'tool_result', content: string, isError?: boolean }

export interface RenderMessage {
  role: MessageRole
  roleLabel: string
  badges: { label: string, variant: 'secondary' | 'outline' }[]
  content: RenderBlock[]
}

export interface RenderResult {
  messages: RenderMessage[]
  isStream?: boolean
  error?: string
}

/** Provider-neutral output of a parser, before labels and badges are attached. */
export interface Conversation {
  system?: string
  /** Shown even when empty (OpenAI Responses `instructions`). */
  systemLabel?: string
  messages: { role: MessageRole, content: RenderBlock[] }[]
}

export interface FormatParser {
  name: ApiFormat
  modelHints: string[]
  /** Structural score (0 = no match) once hint and model name were inconclusive. */
  detect(request: Raw | undefined, response: Raw | undefined): number
  request(body: Raw): Conversation
  response(body: Raw): Conversation
  stream(chunks: Raw[]): Conversation
  assistantLabel?: string
  toolLabels?: [use: string, result: string]
}

export const str = (value: unknown) => String(value ?? '')
export const array = (value: unknown) => (Array.isArray(value) ? value : []) as Raw[]
export const text = (content: string): RenderBlock => ({ type: 'text', content })
export const toolResult = (content: string, isError?: boolean): RenderBlock => ({ type: 'tool_result', content, isError })
export const message = (role: MessageRole, content: RenderBlock[]) => ({ role, content })

export function image(src: unknown, mimeType?: unknown, alt?: string): RenderBlock {
  return {
    type: 'image',
    src: typeof src === 'string' ? src : undefined,
    mimeType: typeof mimeType === 'string' ? mimeType : undefined,
    alt,
  }
}

export function base64Image(data: unknown, mimeType: unknown): RenderBlock {
  const src = typeof data === 'string' ? `data:${typeof mimeType === 'string' && mimeType ? mimeType : 'image/png'};base64,${data}` : undefined
  return image(src, mimeType)
}

export function toolUse(name: string, input: unknown, id?: string): RenderBlock {
  return { type: 'tool_use', toolName: name || '工具调用', toolId: id || undefined, input: formatJson(input, true) }
}

const ENTITIES = new Map(Object.entries({ amp: '&', apos: "'", gt: '>', lt: '<', nbsp: '\u00A0', quot: '"' }))

function decodeEntity(entity: string): string {
  const name = entity.toLowerCase()
  const named = ENTITIES.get(name)
  if (named !== undefined) return named
  const code = name.startsWith('#x') ? parseInt(name.slice(2), 16) : name.startsWith('#') ? parseInt(name.slice(1), 10) : NaN
  return code >= 0 && code <= 0x10FFFF ? String.fromCodePoint(code) : `&${entity};`
}

function tryParse(input: string): { value: unknown } | undefined {
  try {
    return { value: JSON.parse(input) }
  } catch {
    return undefined
  }
}

/** Pretty-prints JSON; strings that are not JSON may be HTML-entity encoded JSON (seen from some OpenAI proxies). */
export function formatJson(input: unknown, decodeHtml = false): string {
  if (typeof input !== 'string') return JSON.stringify(input, null, 2) ?? ''
  const parsed = tryParse(input)
  if (parsed) return JSON.stringify(parsed.value, null, 2)
  if (!decodeHtml) return input
  let decoded = input
  for (let pass = 0; pass < 3; pass += 1) {
    const next = decoded.replace(/&(#x[0-9a-f]+|#\d+|[a-z][a-z0-9]+);/gi, (_match, entity: string) => decodeEntity(entity))
    if (next === decoded) break
    decoded = next
  }
  const reparsed = decoded === input ? undefined : tryParse(decoded)
  return reparsed ? JSON.stringify(reparsed.value, null, 2) : decoded
}
