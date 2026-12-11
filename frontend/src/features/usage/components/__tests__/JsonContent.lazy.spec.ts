import { afterEach, describe, expect, it, vi } from 'vitest'
import { createApp, defineComponent, h, nextTick, shallowRef, type App, type VNode } from 'vue'
import JsonContent from '../RequestDetailDrawer/JsonContent.vue'
import JsonContentPanel from '../JsonContentPanel.vue'
import BodyConversationContent from '../RequestDetailDrawer/BodyConversationContent.vue'
import { BodyDocumentEngine } from '../../utils/body-document-engine'
import type { BodyDocument } from '../../utils/body-document'
import { JSON_PAGE_SIZE, JSON_SCROLL_CHUNK_SIZE, JSON_TEXT_CHUNK_SIZE, type JsonPageOptions } from '../../utils/json-viewer'

const apps: Array<{ app: App, root: HTMLElement }> = []
afterEach(() => { for (const { app, root } of apps.splice(0)) { app.unmount(); root.remove() } })

function mountRoot(render: () => VNode) {
  const root = document.createElement('div')
  document.body.appendChild(root)
  const app = createApp(defineComponent({ setup: () => render }))
  app.mount(root)
  apps.push({ app, root })
  return root
}

/** Mounts JsonContent either with in-memory data or backed by a (simulated) worker document. */
function mountJson(value: unknown, { worker = false, expandDepth = 999 } = {}) {
  const engine = new BodyDocumentEngine(value)
  const json = vi.fn(async (options: JsonPageOptions) => engine.json(options))
  const data = shallowRef(value)
  const bodyDocument = shallowRef(worker ? { json } as unknown as BodyDocument : null)
  const depth = shallowRef(expandDepth)
  const errors: unknown[] = []
  const root = mountRoot(() => h(JsonContent, {
    data: worker ? null : data.value, bodyDocument: bodyDocument.value, expandDepth: depth.value, isDark: false, emptyMessage: '无数据',
    onLoadError: (error: unknown) => errors.push(error),
  }))
  return { root, data, bodyDocument, depth, json, engine, errors }
}

async function scrollToChunk(root: HTMLElement, index: number, selector = '.json-line') {
  const viewport = root.querySelector<HTMLElement>('.virtual-body-scroll')!
  viewport.scrollTop = index * 1000
  viewport.dispatchEvent(new Event('scroll'))
  await vi.waitFor(() => expect(root.querySelector(`[data-body-chunk="${index}"] ${selector}`)).not.toBeNull())
  return viewport
}

const modes = [['in-memory', false], ['worker-backed', true]] as const
const lines = (root: HTMLElement) => root.querySelectorAll('.json-line')

describe('JsonContent lazy rendering', () => {
  it.each(modes)('%s: scrolls continuously to the last line and back with bounded DOM', async (_mode, worker) => {
    const values = Array.from({ length: 1000 }, (_value, index) => `value-${index}`)
    const { root, json, engine } = mountJson(values, { worker })
    await vi.waitFor(() => expect(lines(root)).toHaveLength(JSON_SCROLL_CHUNK_SIZE))
    expect(root.textContent).not.toMatch(/上一页|下一页|第 1 页/)
    for (let index = 1; index <= 20; index += 1) {
      await scrollToChunk(root, index)
      expect(lines(root).length).toBeLessThanOrEqual(JSON_PAGE_SIZE)
    }
    expect(root.textContent).toContain('value-999')
    expect(root.textContent).not.toContain('value-0"')
    if (worker) expect(json).toHaveBeenLastCalledWith(expect.objectContaining({ page: 20, pageSize: 50 }))
    expect(JSON.parse(engine.copy())).toEqual(values)
    await scrollToChunk(root, 0)
    await vi.waitFor(() => expect(root.querySelector('.line-number')?.textContent).toBe('1'))
  })

  it('resets the view when in-memory data is replaced', async () => {
    const { root, data } = mountJson([1, 2, 3])
    await vi.waitFor(() => expect(lines(root)).toHaveLength(5))
    data.value = { replacement: true }
    await vi.waitFor(() => expect(root.textContent).toContain('replacement'))
    expect(root.querySelector<HTMLElement>('.virtual-body-scroll')?.scrollTop).toBe(0)
  })

  it.each(modes)('%s: collapse-all resets every layer and nodes reopen one layer per click', async (_mode, worker) => {
    const { root, depth, json } = mountJson({ messages: [{ content: { text: 'deep content' } }] }, { worker })
    await vi.waitFor(() => expect(root.textContent).toContain('deep content'))
    for (let cycle = 0; cycle < 2; cycle += 1) {
      depth.value = 0
      await vi.waitFor(() => expect(lines(root)).toHaveLength(3))
      if (worker) expect(json).toHaveBeenLastCalledWith(expect.objectContaining({ expandDepth: 0, foldOverrides: new Map() }))
      for (const lineCount of [5, 7, 9]) {
        expect(root.textContent).not.toContain('deep content')
        const target = cycle ? 'button[aria-label="展开节点"]' : '.line-content.clickable-collapsed'
        root.querySelector<HTMLElement>(target)!.click()
        await vi.waitFor(() => expect(lines(root)).toHaveLength(lineCount))
      }
      expect(root.textContent).toContain('deep content')
      depth.value = 999
      await vi.waitFor(() => expect(root.textContent).toContain('deep content'))
      expect(root.querySelector('button[aria-label="展开节点"]')).toBeNull()
    }
  })

  it('collapses every layer through the panel toolbar and keeps expand-all working', async () => {
    const root = mountRoot(() => h(JsonContentPanel, { data: { messages: [{ content: { text: 'deep content' } }] }, isDark: false }))
    await vi.waitFor(() => expect(lines(root)).toHaveLength(3))
    for (let cycle = 0; cycle < 2; cycle += 1) {
      root.querySelector<HTMLButtonElement>('button[title="展开全部"]')!.click()
      await vi.waitFor(() => expect(root.textContent).toContain('deep content'))
      root.querySelector<HTMLButtonElement>('button[title="收缩全部"]')!.click()
      await vi.waitFor(() => expect(lines(root)).toHaveLength(3))
      for (const lineCount of [5, 7]) {
        root.querySelector<HTMLButtonElement>('button[aria-label="展开节点"]')!.click()
        await vi.waitFor(() => expect(lines(root)).toHaveLength(lineCount))
        expect(root.textContent).not.toContain('deep content')
      }
    }
  })

  it('preserves an explicitly folded child when its parent is reopened', async () => {
    const { root } = mountJson({ messages: [{ content: { text: 'hidden content' } }] })
    const nodeButton = (key: string) => [...lines(root)]
      .find(line => line.querySelector('.token-key')?.textContent === JSON.stringify(key))!
      .querySelector<HTMLButtonElement>('button')!
    await vi.waitFor(() => expect(root.textContent).toContain('hidden content'))
    for (const [key, expanded] of [['content', 'false'], ['messages', 'false'], ['messages', 'true']]) {
      nodeButton(key).click()
      await vi.waitFor(() => expect(nodeButton(key).getAttribute('aria-expanded')).toBe(expanded))
    }
    expect(nodeButton('content').getAttribute('aria-expanded')).toBe('false')
    expect(root.textContent).not.toContain('hidden content')
  })

  it.each(modes)('%s: streams every part of a long string without a show-more button', async (_mode, worker) => {
    const content = `${'x'.repeat(JSON_TEXT_CHUNK_SIZE * 120)}末尾🙂`
    const { root } = mountJson({ content }, { worker })
    await vi.waitFor(() => expect(lines(root)).toHaveLength(JSON_SCROLL_CHUNK_SIZE))
    expect(root.textContent).not.toContain('末尾🙂')
    for (let index = 1; index <= 2; index += 1) await scrollToChunk(root, index)
    expect(root.textContent).toContain('末尾🙂')
    expect(root.textContent).not.toMatch(/显示更多|继续显示|剩余.*字符/)
    const tail = [...root.querySelectorAll('[data-body-chunk="2"] .token-string')].map(element => element.textContent).join('')
    expect(JSON.stringify(content).endsWith(tail)).toBe(true)
  })

  it('streams complete raw text and escapes HTML in JSON strings', async () => {
    const text = `${'x'.repeat(100_000)}RAW-END`
    const { root } = mountJson(text)
    await vi.waitFor(() => expect(root.querySelector('pre')?.textContent).toHaveLength(16_000))
    const chunks = [root.querySelector('pre')!.textContent]
    for (let index = 1; index <= 6; index += 1) {
      await scrollToChunk(root, index, 'pre')
      chunks.push(root.querySelector(`[data-body-chunk="${index}"] pre`)!.textContent)
    }
    expect(chunks.join('')).toBe(text)
    expect(root.querySelector('button')).toBeNull()
    const escaped = mountJson({ content: '<img src=x onerror="alert(1)">'.repeat(200) }).root
    await vi.waitFor(() => expect(escaped.querySelector('.token-string')).not.toBeNull())
    expect(escaped.querySelector('img')).toBeNull()
    expect(escaped.textContent).toContain('<img')
  })

  it('folds nodes further down without resetting scroll position or dropping later content', async () => {
    const values = Array.from({ length: 300 }, (_value, index) => ({ content: `message-${index}` }))
    const { root, json } = mountJson(values, { worker: true })
    await vi.waitFor(() => expect(lines(root)).toHaveLength(50))
    let viewport!: HTMLElement
    for (let index = 1; index <= 3; index += 1) viewport = await scrollToChunk(root, index)
    root.querySelector<HTMLButtonElement>('[data-body-chunk="3"] button[aria-label="折叠节点"]')!.click()
    await vi.waitFor(() => expect(root.querySelector('[data-body-chunk="3"] button[aria-label="展开节点"]')).not.toBeNull())
    expect(viewport.scrollTop).toBe(3000)
    expect(json).toHaveBeenLastCalledWith(expect.objectContaining({ page: 3, foldOverrides: expect.any(Map) }))
    await scrollToChunk(root, 4)
  })

  it('ignores obsolete worker replies and propagates active worker failures', async () => {
    const { root, bodyDocument, errors } = mountJson({ initial: true }, { worker: true })
    await vi.waitFor(() => expect(root.textContent).toContain('initial'))
    let complete!: (value: ReturnType<BodyDocumentEngine['json']>) => void
    bodyDocument.value = { json: () => new Promise(resolve => { complete = resolve }) } as unknown as BodyDocument
    await nextTick()
    bodyDocument.value = { json: async () => new BodyDocumentEngine({ replacement: true }).json() } as unknown as BodyDocument
    await vi.waitFor(() => expect(root.textContent).toContain('replacement'))
    complete(new BodyDocumentEngine({ stale: true }).json())
    await nextTick()
    expect(root.textContent).not.toContain('stale')
    const error = new Error('worker failed')
    bodyDocument.value = { json: async () => { throw error } } as unknown as BodyDocument
    await vi.waitFor(() => expect(errors).toEqual([error]))
  })

  it.each([false, 0])('renders %s as a value rather than an empty body', async value => {
    const { root } = mountJson(value)
    await vi.waitFor(() => expect(root.textContent).toContain(String(value)))
    expect(root.textContent).not.toContain('无数据')
  })
})

describe('BodyConversationContent', () => {
  it('scrolls through bounded conversation previews and can show more of a truncated page', async () => {
    const conversation = vi.fn(async ({ page }: { page: number }) => ({
      result: { messages: [{ role: 'user', roleLabel: 'User', badges: [], content: [{ type: 'text', content: `message ${page}` }] }] },
      hasNext: page < 8,
      truncated: true,
    }))
    const root = mountRoot(() => h(BodyConversationContent, {
      bodyDocument: { conversation } as unknown as BodyDocument, kind: 'request', apiFormat: 'openai:chat', emptyMessage: '无数据',
    }))
    await vi.waitFor(() => expect(root.textContent).toContain('message 0'))
    expect(root.textContent).toContain('复制仍保留完整内容')
    for (let index = 1; index <= 8; index += 1) {
      await scrollToChunk(root, index, 'pre')
      expect(root.querySelectorAll('[data-body-chunk]').length).toBeLessThanOrEqual(4)
    }
    expect(root.textContent).not.toContain('message 0')
    await scrollToChunk(root, 0, 'pre')
    ;[...root.querySelectorAll('button')].find(button => button.textContent?.includes('显示更多'))!.click()
    await vi.waitFor(() => expect(conversation).toHaveBeenLastCalledWith(expect.objectContaining({ page: 0, previewLimit: 128_000 })))
  })
})
