// API 格式常量
export const API_FORMATS = {
  // 新模式：endpoint signature key（family:kind，全小写）
  CLAUDE: 'claude:messages',
  CLAUDE_MESSAGES: 'claude:messages',
  OPENAI: 'openai:chat',
  OPENAI_RESPONSES: 'openai:responses',
  OPENAI_RESPONSES_COMPACT: 'openai:responses:compact',
  OPENAI_REALTIME: 'openai:realtime',
  OPENAI_SEARCH: 'openai:search',
  OPENAI_IMAGE: 'openai:image',
  OPENAI_EMBEDDING: 'openai:embedding',
  OPENAI_RERANK: 'openai:rerank',
  GEMINI: 'gemini:generate_content',
  GEMINI_GENERATE_CONTENT: 'gemini:generate_content',
  GEMINI_INTERACTIONS: 'gemini:interactions',
  GEMINI_EMBEDDING: 'gemini:embedding',
} as const

export type APIFormat = typeof API_FORMATS[keyof typeof API_FORMATS]

const API_FORMAT_META: Record<string, readonly [label: string, short: string]> = {
  [API_FORMATS.CLAUDE_MESSAGES]: ['Claude Messages', 'CM'],
  [API_FORMATS.OPENAI]: ['OpenAI Chat', 'O'],
  [API_FORMATS.OPENAI_RESPONSES]: ['OpenAI Responses', 'OR'],
  [API_FORMATS.OPENAI_RESPONSES_COMPACT]: ['OpenAI Responses Compact', 'ORC'],
  [API_FORMATS.OPENAI_REALTIME]: ['OpenAI Realtime', 'ORT'],
  [API_FORMATS.OPENAI_SEARCH]: ['OpenAI Search', 'OS'],
  [API_FORMATS.OPENAI_IMAGE]: ['OpenAI Image', 'OI'],
  [API_FORMATS.OPENAI_EMBEDDING]: ['OpenAI Embedding', 'OE'],
  [API_FORMATS.OPENAI_RERANK]: ['OpenAI Rerank', 'ORR'],
  [API_FORMATS.GEMINI_GENERATE_CONTENT]: ['Gemini Generate Content', 'G'],
  [API_FORMATS.GEMINI_INTERACTIONS]: ['Gemini Interactions', 'GI'],
  [API_FORMATS.GEMINI_EMBEDDING]: ['Gemini Embedding', 'GE'],
}

// API 格式排序顺序（统一的显示顺序）
export const API_FORMAT_ORDER: string[] = [
  API_FORMATS.OPENAI,
  API_FORMATS.OPENAI_RESPONSES,
  API_FORMATS.OPENAI_RESPONSES_COMPACT,
  API_FORMATS.OPENAI_REALTIME,
  API_FORMATS.OPENAI_SEARCH,
  API_FORMATS.OPENAI_EMBEDDING,
  API_FORMATS.OPENAI_RERANK,
  API_FORMATS.OPENAI_IMAGE,
  API_FORMATS.CLAUDE_MESSAGES,
  API_FORMATS.GEMINI_GENERATE_CONTENT,
  API_FORMATS.GEMINI_INTERACTIONS,
  API_FORMATS.GEMINI_EMBEDDING,
]

const API_FORMAT_FAMILY_LABELS: Record<string, string> = {
  openai: 'OpenAI',
  claude: 'Claude',
  gemini: 'Gemini',
}

const FAMILY_ORDER = ['openai', 'claude', 'gemini']

const ALIAS_MAP: Record<string, APIFormat> = {
  CLAUDE: API_FORMATS.CLAUDE_MESSAGES,
  CLAUDE_MESSAGES: API_FORMATS.CLAUDE_MESSAGES,
  OPENAI: API_FORMATS.OPENAI,
  OPENAI_RESPONSES: API_FORMATS.OPENAI_RESPONSES,
  OPENAI_RESPONSES_COMPACT: API_FORMATS.OPENAI_RESPONSES_COMPACT,
  OPENAI_REALTIME: API_FORMATS.OPENAI_REALTIME,
  OPENAI_SEARCH: API_FORMATS.OPENAI_SEARCH,
  SEARCH: API_FORMATS.OPENAI_SEARCH,
  OPENAI_IMAGE: API_FORMATS.OPENAI_IMAGE,
  OPENAI_EMBEDDING: API_FORMATS.OPENAI_EMBEDDING,
  OPENAI_RERANK: API_FORMATS.OPENAI_RERANK,
  GEMINI: API_FORMATS.GEMINI_GENERATE_CONTENT,
  GEMINI_GENERATE_CONTENT: API_FORMATS.GEMINI_GENERATE_CONTENT,
  GEMINI_INTERACTIONS: API_FORMATS.GEMINI_INTERACTIONS,
  GEMINI_EMBEDDING: API_FORMATS.GEMINI_EMBEDDING,
}

export function normalizeApiFormatAlias(format: string | null | undefined): string {
  const raw = format?.trim() ?? ''
  // Only normalize current enum-style frontend constants. Retired API format ids
  // are migrated in the database and intentionally do not map at runtime.
  return ALIAS_MAP[raw.toUpperCase()] ?? raw.toLowerCase()
}

export function apiFormatPermissionCovers(
  allowedFormat: string | null | undefined,
  requestedFormat: string | null | undefined,
): boolean {
  const allowed = normalizeApiFormatAlias(allowedFormat)
  const requested = normalizeApiFormatAlias(requestedFormat)
  return Boolean(allowed)
    && Boolean(requested)
    && (allowed === requested
      || (allowed === API_FORMATS.OPENAI_RESPONSES
        && (requested === API_FORMATS.OPENAI_RESPONSES_COMPACT
          || requested === API_FORMATS.OPENAI_SEARCH)))
}

export interface ApiFormatGroup {
  family: string
  label: string
  formats: string[]
}

export function groupApiFormats(formats: string[]): ApiFormatGroup[] {
  const groups = new Map<string, string[]>()
  for (const f of sortApiFormats(formats)) {
    const normalized = normalizeApiFormatAlias(f)
    const idx = normalized.indexOf(':')
    const family = idx === -1 ? normalized : normalized.slice(0, idx)
    if (!groups.has(family)) groups.set(family, [])
    groups.get(family)?.push(f)
  }
  return [...groups.entries()]
    .sort(([a], [b]) => {
      const ai = FAMILY_ORDER.indexOf(a)
      const bi = FAMILY_ORDER.indexOf(b)
      if (ai === -1 && bi === -1) return 0
      if (ai === -1) return 1
      if (bi === -1) return -1
      return ai - bi
    })
    .map(([family, fmts]) => ({
      family,
      label: API_FORMAT_FAMILY_LABELS[family] || family,
      formats: fmts,
    }))
}

export function formatApiFormat(format: string | null | undefined): string {
  if (!format) return '-'
  const normalized = normalizeApiFormatAlias(format)
  if (!normalized) return '-'
  return API_FORMAT_META[normalized]?.[0] || normalized
}

export function formatApiFormatShort(format: string | null | undefined): string {
  if (!format) return '-'
  const normalized = normalizeApiFormatAlias(format)
  if (!normalized) return '-'
  return API_FORMAT_META[normalized]?.[1] || normalized.substring(0, 2)
}

export function sortApiFormats(formats: string[]): string[] {
  return [...formats].sort(compareApiFormats)
}

export function compareApiFormats(a: string, b: string): number {
  const aIdx = API_FORMAT_ORDER.indexOf(normalizeApiFormatAlias(a))
  const bIdx = API_FORMAT_ORDER.indexOf(normalizeApiFormatAlias(b))
  if (aIdx === -1 && bIdx === -1) return 0
  if (aIdx === -1) return 1
  if (bIdx === -1) return -1
  return aIdx - bIdx
}
