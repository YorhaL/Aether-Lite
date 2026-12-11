import { afterEach, describe, expect, it, vi } from 'vitest'
import { createApp, h, nextTick, reactive, type App } from 'vue'
import ElapsedTimeText from '../ElapsedTimeText.vue'

const mounted: App[] = []
afterEach(() => {
  vi.useRealTimers()
  mounted.splice(0).forEach(app => app.unmount())
})

async function mountElapsed(initialProps: Record<string, unknown>) {
  const props = reactive(initialProps)
  const root = document.createElement('div')
  const app = createApp({ render: () => h(ElapsedTimeText, { ...props }) })
  mounted.push(app)
  app.mount(root)
  await nextTick()
  return { props, root }
}

describe('ElapsedTimeText', () => {
  it.each([
    ['anchors active timing on response_time_updated_at', { status: 'streaming', createdAt: '2026-06-08T11:59:00Z', responseTimeUpdatedAt: '2026-06-08T12:00:06Z', responseTimeMs: 1500 }, '5.50s'],
    ['falls back to created_at before the backend reports timing', { status: 'pending', createdAt: '2026-06-08T12:00:06Z' }, '4.00s'],
    ['shows the final duration once the request ends', { status: 'completed', createdAt: '2026-06-08T12:00:00Z', responseTimeMs: 2345 }, '2.35s'],
  ])('%s', async (_, props, expected) => {
    vi.useFakeTimers()
    vi.setSystemTime(new Date('2026-06-08T12:00:10.000Z'))
    expect((await mountElapsed(props)).root.textContent).toBe(expected)
  })

  it('does not pause or move total time backwards when the first-byte clock arrives', async () => {
    vi.useFakeTimers()
    vi.setSystemTime(new Date('2026-07-17T12:00:06.250Z'))
    const { props, root } = await mountElapsed({ status: 'pending', createdAt: '2026-07-17T12:00:00Z' })
    expect(root.textContent).toBe('6.25s')

    // The first-byte snapshot implies 5.85s at the same instant because its timestamp is truncated.
    Object.assign(props, { status: 'streaming', responseTimeUpdatedAt: '2026-07-17T12:00:06Z', responseTimeMs: 5600 })
    await nextTick()
    expect(root.textContent).toBe('6.25s')

    vi.advanceTimersByTime(500)
    await nextTick()
    expect(Number.parseFloat(root.textContent ?? '')).toBeGreaterThanOrEqual(6.74)
  })
})
