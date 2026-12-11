import { describe, expect, it } from 'vitest'
import { mountComponent } from '@/tests/helpers/mount'
import UsageStatsTable from '../UsageStatsTable.vue'

const mountStats = (kind: 'model' | 'provider' | 'api_format', items: object[], isAdmin = true) =>
  mountComponent(UsageStatsTable, { props: { kind, items, isAdmin } }).root

// Stacked values within a cell are joined with '|'.
const cells = (root: HTMLElement) => [...root.querySelectorAll('tbody td')]
  .map(cell => [...cell.querySelectorAll('span')].map(span => span.textContent?.trim()).join('|') || cell.textContent?.trim())

describe('UsageStatsTable', () => {
  it('shows model rows with cache reads only and the cost per million tokens', () => {
    const root = mountStats('model', [{
      model: 'claude-sonnet', request_count: 3, total_tokens: 1_000_000, effective_input_tokens: 60, output_tokens: 30,
      cache_read_tokens: 10, cache_creation_tokens: 5, cache_hit_rate: 12.5, total_cost: 1.5, actual_cost: 2,
    }])
    expect(root.textContent).toContain('效率')
    expect(cells(root)).toEqual(['sonnet', '3', '60 / 30|10', '$1.50|$2.00', '12.50%', '$1.50/M'])
  })

  it('accepts user summaries and hides the multiplied cost from non-admins', () => {
    const root = mountStats('model', [{ model: 'gpt-5', requests: 2, total_cost_usd: 0.5, actual_total_cost_usd: 1 }], false)
    expect(cells(root).slice(0, 4)).toEqual(['gpt-5', '2', '0 / 0|0', '$0.50'])
  })

  it('shows provider success rate and latency, flagging unhealthy providers', () => {
    const root = mountStats('provider', [{
      provider: 'OpenAI', provider_id: 'p1', request_count: 2, cache_read_tokens: 3, cache_creation_tokens: 4,
      total_cost: 0.2, success_rate: 80, avg_response_time_ms: 1200,
    }])
    expect(cells(root).slice(2)).toEqual(['0 / 0|7', '$0.20', '0.00%', '80%', '1.20s'])
    expect(root.querySelector('.text-destructive')?.textContent).toBe('80%')
  })

  it('formats API formats and shows an empty state', () => {
    expect(cells(mountStats('api_format', [{ api_format: 'openai:chat', request_count: 1 }]))[0]).not.toBe('openai:chat')
    expect(mountStats('api_format', []).textContent).toContain('暂无')
  })
})
