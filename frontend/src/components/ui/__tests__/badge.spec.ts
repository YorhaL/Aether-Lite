import { afterEach, describe, expect, it } from 'vitest'
import { createApp, h, type App } from 'vue'

import Badge from '../badge.vue'

const mountedApps: Array<{ app: App, root: HTMLElement }> = []

afterEach(() => {
  for (const { app, root } of mountedApps.splice(0)) {
    app.unmount()
    root.remove()
  }
})

describe('Badge', () => {
  it('renders the transparent outline variant without the card background', () => {
    const root = document.createElement('div')
    document.body.appendChild(root)
    const app = createApp({
      render: () => h(Badge, { variant: 'outline-transparent' }, () => 'Fast'),
    })

    app.mount(root)
    mountedApps.push({ app, root })

    const badge = root.firstElementChild
    expect(badge?.classList.contains('border-border')).toBe(true)
    expect(badge?.classList.contains('bg-transparent')).toBe(true)
    expect(badge?.classList.contains('bg-card/50')).toBe(false)
    expect(badge?.classList.contains('whitespace-nowrap')).toBe(true)
    expect(badge?.classList.contains('shrink-0')).toBe(true)
  })

  it('uses distinct semantic styling for success and dark variants without wrapping', () => {
    const root = document.createElement('div')
    document.body.appendChild(root)
    const app = createApp({
      render: () => [
        h(Badge, { variant: 'success' }, () => '活跃'),
        h(Badge, { variant: 'dark' }, () => '暗色'),
      ],
    })

    app.mount(root)
    mountedApps.push({ app, root })

    const [successBadge, darkBadge] = Array.from(root.children)
    expect(successBadge?.classList.contains('whitespace-nowrap')).toBe(true)
    expect(successBadge?.classList.contains('bg-primary')).toBe(false)
    expect(successBadge?.className).toContain('emerald')
    expect(darkBadge?.className).toContain('dark:bg-muted')
  })
})
