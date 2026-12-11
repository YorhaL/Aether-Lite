import { describe, expect, it } from 'vitest'
import type { EndpointHealthDetail } from '@/api/endpoints'
import { mountComponent } from '@/tests/helpers/mount'
import ProviderEndpointHealthGrid from '../ProviderEndpointHealthGrid.vue'

function mountGrid(compact: boolean, health_score: number | null, overrides: Partial<EndpointHealthDetail> = {}) {
  const endpoints = [{ api_format: 'openai:chat', health_score, is_active: true, total_keys: 1, active_keys: 1, ...overrides }]
  const { root } = mountComponent(ProviderEndpointHealthGrid, { props: { endpoints, compact }, withI18n: true })
  const cell = root.querySelector<HTMLElement>('[title]')!
  return { title: cell.title, label: cell.querySelectorAll('span')[1]?.textContent?.trim(), bar: cell.querySelector<HTMLElement>('.transition-all')! }
}

describe.each([false, true])('endpoint health grid (compact=%s)', (compact) => {
  it.each([
    { score: null, label: '-', width: '100%', color: 'bg-muted-foreground/40' },
    { score: 0, label: '0%', width: '5%', color: 'bg-red-500' },
    { score: 0.6, label: '60%', width: '60%', color: 'bg-amber-500' },
    { score: 1, label: '100%', width: '100%', color: 'bg-green-500' },
  ])('renders $score without confusing unknown health with zero', ({ score, label, width, color }) => {
    const grid = mountGrid(compact, score)
    expect(grid.title).toContain('OpenAI Chat')
    expect(grid.title).toContain('健康')
    expect(grid.label).toBe(label)
    expect(grid.bar.style.width).toBe(width)
    expect(grid.bar.classList.contains(color)).toBe(true)
  })

  it.each([
    { overrides: { is_active: false }, tooltip: '端点禁用' },
    { overrides: { active_keys: 0, total_keys: 0 }, tooltip: '未配置密钥' },
    { overrides: { active_keys: 0 }, tooltip: '无可用密钥' },
  ])('keeps $tooltip gray even when the health score defaults to one', ({ overrides, tooltip }) => {
    const grid = mountGrid(compact, 1, overrides)
    expect(grid.title).toContain(tooltip)
    expect(grid.label).toBe('-')
    expect(grid.bar.classList.contains('bg-muted-foreground/40')).toBe(true)
  })
})
