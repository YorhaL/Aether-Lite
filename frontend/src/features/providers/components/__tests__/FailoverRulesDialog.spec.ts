import { beforeEach, describe, expect, it, vi } from 'vitest'
import { nextTick } from 'vue'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'
import type { FailoverRulesConfig, ProviderWithEndpointsSummary } from '@/api/endpoints/types'
import FailoverRulesDialog from '../FailoverRulesDialog.vue'

const api = vi.hoisted(() => ({ updateProvider: vi.fn() }))
const toast = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn() }))
vi.mock('@/api/endpoints', () => api)
vi.mock('@/composables/useToast', () => ({ useToast: () => toast }))

async function mountDialog(failover_rules: FailoverRulesConfig | null = null) {
  mountComponent(FailoverRulesDialog, {
    props: { open: true, provider: { id: 'provider-1', failover_rules } as ProviderWithEndpointsSummary },
  })
  await flushPromises()
}

const transportSwitch = () => document.body.querySelector<HTMLButtonElement>('[role="switch"][aria-label="传输错误时继续尝试下一候选"]')!
const button = (text: string) => [...document.body.querySelectorAll<HTMLButtonElement>('button')].find(b => b.textContent?.trim() === text)!

beforeEach(() => {
  api.updateProvider.mockReset().mockResolvedValue({})
  toast.error.mockReset()
  document.body.innerHTML = ''
})

describe('FailoverRulesDialog', () => {
  it('continues on transport errors by default and explains why status rules do not apply', async () => {
    await mountDialog()
    expect(transportSwitch().getAttribute('aria-checked')).toBe('true')
    for (const text of ['没有可用于故障转移判断的上游 HTTP 状态码', 'DNS 解析', 'TCP 连接', 'TLS 握手', '响应提交前的连接重置或超时', '响应开始发送后无法切换候选']) {
      expect(document.body.textContent).toContain(text)
    }
  })

  it.each([
    ['persists stop_on_transport_errors when continuing is disabled', null, { stop_on_transport_errors: true }],
    ['removes only the stop rule when continuing is re-enabled', { max_retries: 2, stop_on_transport_errors: true }, { max_retries: 2 }],
  ])('%s', async (_, rules, expected) => {
    await mountDialog(rules as FailoverRulesConfig | null)
    transportSwitch().click()
    await nextTick()
    button('保存').click()
    await flushPromises()
    expect(api.updateProvider).toHaveBeenCalledWith('provider-1', { failover_rules: expected })
  })

  it('folds top-level stop status codes into error rules and saves them back as patterns', async () => {
    await mountDialog({ stop_status_codes: [429, 503] })
    expect(document.body.querySelector<HTMLInputElement>('input[placeholder="状态码 (选填，可多个)"]')?.value).toBe('429,503')
    button('保存').click()
    await flushPromises()
    expect(api.updateProvider).toHaveBeenCalledWith('provider-1', {
      failover_rules: { error_stop_patterns: [{ pattern: '', description: '', status_codes: [429, 503] }] },
    })
  })

  it('rejects invalid JSON drafts without saving', async () => {
    await mountDialog()
    const [successJsonToggle] = [...document.body.querySelectorAll<HTMLButtonElement>('button')].filter(b => b.textContent?.trim() === 'JSON')
    successJsonToggle.click()
    await nextTick()
    const textarea = document.body.querySelector('textarea')!
    textarea.value = '[{"pattern": ""}]'
    textarea.dispatchEvent(new Event('input'))
    button('保存').click()
    await flushPromises()
    expect(api.updateProvider).not.toHaveBeenCalled()
    expect(toast.error).toHaveBeenCalled()
  })
})
