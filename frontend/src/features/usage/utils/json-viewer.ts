export const JSON_PAGE_SIZE = 200
export const JSON_SCROLL_CHUNK_SIZE = 50
export const JSON_TEXT_CHUNK_SIZE = 2000
export const RAW_TEXT_CHUNK_SIZE = 16_000

export interface JsonDisplayToken {
  text: string
  /** key | string | number | boolean | null | bracket | punctuation | ellipsis | info */
  type: string
}

export interface JsonDisplayLine {
  id: string
  lineNumber: number
  indent: number
  tokens: JsonDisplayToken[]
  canFold: boolean
  collapsed: boolean
  /** Second and later fragments of a line split to bound DOM text size. */
  continuation?: boolean
}

export interface JsonPageOptions {
  page?: number
  pageSize?: number
  expandDepth?: number
  foldOverrides?: ReadonlyMap<string, boolean>
  stringChunkSize?: number
}

export interface BodyJsonPage {
  lines: JsonDisplayLine[]
  hasNext: boolean
  text?: string
  parseError?: string
}

type TreeLine = Omit<JsonDisplayLine, 'lineNumber'>

function splitsSurrogatePair(value: string, position: number) {
  const previous = value.charCodeAt(position - 1)
  const next = value.charCodeAt(position)
  return previous >= 0xd800 && previous <= 0xdbff && next >= 0xdc00 && next <= 0xdfff
}

export function getRawTextChunk(value: string, index = 0) {
  const offset = Math.max(0, Math.trunc(index)) * RAW_TEXT_CHUNK_SIZE
  const boundary = Math.min(offset + RAW_TEXT_CHUNK_SIZE, value.length)
  const start = offset + (splitsSurrogatePair(value, offset) ? 1 : 0)
  const end = boundary + (splitsSurrogatePair(value, boundary) ? 1 : 0)
  return { text: value.slice(start, end), hasNext: end < value.length }
}

/** Ids are index paths so they stay small even for giant keys; children are only read when their parent is open. */
function* walk(value: unknown, options: JsonPageOptions, path = '$', indent = 0, comma = '', key?: string): Generator<TreeLine> {
  const depth = options.expandDepth || 1
  const tokens: JsonDisplayToken[] = key === undefined ? [] : [{ text: JSON.stringify(key), type: 'key' }, { text: ': ', type: 'punctuation' }]
  if (value == null || typeof value !== 'object') {
    tokens.push(
      { text: typeof value === 'string' ? JSON.stringify(value) : String(value), type: value === null ? 'null' : typeof value },
      { text: comma, type: 'punctuation' },
    )
    yield { id: path, indent, tokens, canFold: false, collapsed: false }
    return
  }
  const isArray = Array.isArray(value)
  const keys = isArray ? [] : Object.keys(value)
  const count = isArray ? value.length : keys.length
  const collapsed = count === 0 || (options.foldOverrides?.get(path) ?? indent >= depth)
  const [open, close] = isArray ? ['[', ']'] : ['{', '}']
  tokens.push({ text: open, type: 'bracket' })
  if (collapsed) {
    if (count) tokens.push({ text: '...', type: 'ellipsis' })
    tokens.push({ text: close, type: 'bracket' }, { text: comma, type: 'punctuation' })
    if (count) tokens.push({ text: `${count} ${isArray ? 'items' : 'keys'}`, type: 'info' })
  }
  yield { id: path, indent, tokens, canFold: count > 0, collapsed }
  if (collapsed) return
  for (let index = 0; index < count; index += 1) {
    const child = isArray ? value[index] : (value as Record<string, unknown>)[keys[index]]
    yield* walk(child, options, `${path}/${index}`, indent + 1, index === count - 1 ? '' : ',', isArray ? undefined : keys[index])
  }
  yield { id: `close:${path}`, indent, tokens: [{ text: close, type: 'bracket' }, { text: comma, type: 'punctuation' }], canFold: false, collapsed: false }
}

/** Splits a line into fragments of at most `size` characters without breaking surrogate pairs. */
function* fragments(line: TreeLine, size: number): Generator<TreeLine> {
  if (line.tokens.reduce((length, token) => length + token.text.length, 0) <= size) {
    yield line
    return
  }
  let tokens: JsonDisplayToken[] = []
  let used = 0
  let part = 0
  const flush = (): TreeLine => {
    const fragment = { ...line, id: part ? `fragment:${line.id}:${part}` : line.id, tokens, continuation: part > 0, canFold: part === 0 && line.canFold }
    tokens = []
    used = 0
    part += 1
    return fragment
  }
  for (const token of line.tokens) {
    let offset = 0
    while (offset < token.text.length) {
      let end = Math.min(offset + size - used, token.text.length)
      if (splitsSurrogatePair(token.text, end)) end -= 1
      if (end === offset) {
        yield flush()
        continue
      }
      tokens.push({ type: token.type, text: token.text.slice(offset, end) })
      used += end - offset
      offset = end
      if (used === size) yield flush()
    }
  }
  if (tokens.length) yield flush()
}

function* jsonLines(data: unknown, options: JsonPageOptions): Generator<JsonDisplayLine> {
  const size = Math.max(2, options.stringChunkSize ?? JSON_TEXT_CHUNK_SIZE)
  let lineNumber = 0
  for (const line of walk(data, options)) {
    lineNumber += 1
    for (const fragment of fragments(line, size)) yield { ...fragment, lineNumber }
  }
}

/** Sequential page cursor over the lazily generated lines, with a small cache for revisited pages. */
export class JsonPageReader {
  private readonly pageSize: number
  private iterator!: Generator<JsonDisplayLine>
  private nextLine!: IteratorResult<JsonDisplayLine>
  private nextPage = 0
  private readonly cache = new Map<number, { lines: JsonDisplayLine[], hasNext: boolean }>()

  constructor(private readonly data: unknown, private readonly options: JsonPageOptions = {}) {
    this.pageSize = Math.max(1, Math.trunc(options.pageSize ?? JSON_PAGE_SIZE))
    this.rewind()
  }

  private rewind() {
    this.iterator = jsonLines(this.data, this.options)
    this.nextLine = this.iterator.next()
    this.nextPage = 0
  }

  read(page = 0): { lines: JsonDisplayLine[], hasNext: boolean } {
    const requested = Math.max(0, Math.trunc(page))
    const cached = this.cache.get(requested)
    if (cached) return cached
    if (requested < this.nextPage) this.rewind()
    let result = { lines: [] as JsonDisplayLine[], hasNext: false }
    while (this.nextPage <= requested) {
      const lines: JsonDisplayLine[] = []
      while (lines.length < this.pageSize && !this.nextLine.done) {
        lines.push(this.nextLine.value)
        this.nextLine = this.iterator.next()
      }
      result = { lines, hasNext: !this.nextLine.done }
      this.cache.set(this.nextPage, result)
      if (this.cache.size > 6) this.cache.delete(this.cache.keys().next().value as number)
      this.nextPage += 1
      if (!result.hasNext && this.nextPage <= requested) return { lines: [], hasNext: false }
    }
    return result
  }
}

/** Page source for a body value: raw text (or an unparsable upstream response) is chunked, JSON is paged. */
export function createJsonPager(value: unknown) {
  const record = value && typeof value === 'object' ? value as Record<string, unknown> : undefined
  const parseError = record?.raw_response && (record.metadata as Record<string, unknown> | undefined)?.parse_error
  const text = typeof value === 'string' ? value : parseError ? String(record?.raw_response) : undefined
  let cached: { key: string, reader: JsonPageReader } | undefined
  return (options: JsonPageOptions = {}): BodyJsonPage => {
    if (text !== undefined) {
      return { lines: [], ...getRawTextChunk(text, options.page), parseError: parseError ? String(parseError).slice(0, 2000) : undefined }
    }
    const pageSize = Math.min(JSON_PAGE_SIZE, Math.max(1, Math.trunc(options.pageSize ?? JSON_PAGE_SIZE)))
    const key = JSON.stringify([pageSize, options.expandDepth, [...(options.foldOverrides ?? [])]])
    if (cached?.key !== key) cached = { key, reader: new JsonPageReader(value, { ...options, pageSize }) }
    return cached.reader.read(options.page)
  }
}
