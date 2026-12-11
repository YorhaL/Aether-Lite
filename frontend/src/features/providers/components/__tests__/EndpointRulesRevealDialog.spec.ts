import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, reactive } from 'vue'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'
import EndpointRulesRevealDialog from '../EndpointRulesRevealDialog.vue'
import type { ProviderEndpointRules } from '@/api/endpoints'

const api = vi.hoisted(() => ({ revealEndpointRules: vi.fn() }))
vi.mock('@/api/endpoints', () => api)
vi.mock('@/components/ui', async () => (await import('@/tests/helpers/uiStubs')).createUiStubs())

const savedRules: ProviderEndpointRules = {
  header_rules: [{ action: 'set', key: 'x-auth', value: 'request-secret' }],
  body_rules: [{ action: 'set', path: 'auth.token', value: 'body-secret' }],
  response_header_rules: [{ action: 'set', key: 'x-auth', value: 'response-secret' }],
}
const emptyRules: ProviderEndpointRules = { header_rules: [], body_rules: [], response_header_rules: [] }
const settle = () => flushPromises(5)

async function mountDialog(open = true) {
  const props = reactive({ modelValue: open, endpointId: 'endpoint-1' as string | null })
  const { root } = mountComponent(defineComponent({
    setup: () => () => h(EndpointRulesRevealDialog, { ...props, 'onUpdate:modelValue': (v: boolean) => { props.modelValue = v } }),
  }))
  await settle()
  const shown = () => root.querySelector('textarea')
  return { props, root, shown, json: () => JSON.parse(shown()!.value), signal: (call = 0) => api.revealEndpointRules.mock.calls[call][1] as AbortSignal }
}

/** Makes the next reveal request hang until the returned resolver is called. */
function deferNextReveal() {
  let resolve!: (rules: ProviderEndpointRules) => void
  api.revealEndpointRules.mockImplementationOnce(() => new Promise(r => { resolve = r }))
  return (rules: ProviderEndpointRules) => resolve(rules)
}

beforeEach(() => {
  api.revealEndpointRules.mockReset().mockResolvedValue(savedRules)
})

describe('endpoint rule reveal', () => {
  it('fetches only on demand and displays saved rules read-only', async () => {
    const { props, shown, json } = await mountDialog(false)
    expect(api.revealEndpointRules).not.toHaveBeenCalled()
    props.modelValue = true
    await settle()
    expect(api.revealEndpointRules).toHaveBeenCalledOnce()
    expect(api.revealEndpointRules.mock.calls[0][0]).toBe('endpoint-1')
    expect(json()).toEqual(savedRules)
    expect(shown()!.readOnly).toBe(true)
  })

  it('clears plaintext on close and fetches again instead of caching', async () => {
    const { props, root, shown, json, signal } = await mountDialog()
    root.querySelector('button')!.click()
    await settle()
    expect(signal().aborted).toBe(true)
    expect(shown()).toBeNull()
    api.revealEndpointRules.mockResolvedValue(emptyRules)
    props.modelValue = true
    await settle()
    expect(api.revealEndpointRules).toHaveBeenCalledTimes(2)
    expect(json().body_rules).toEqual([])
  })

  it('ignores an old endpoint response after switching endpoints', async () => {
    const resolveFirst = deferNextReveal()
    const { props, json, signal } = await mountDialog()
    api.revealEndpointRules.mockResolvedValue(emptyRules)
    props.endpointId = 'endpoint-2'
    await settle()
    expect(signal().aborted).toBe(true)
    resolveFirst(savedRules)
    await settle()
    expect(json().header_rules).toEqual([])
  })

  it('ignores an in-flight response after the dialog closes', async () => {
    const resolve = deferNextReveal()
    const { props, root, shown } = await mountDialog()
    props.modelValue = false
    await settle()
    resolve(savedRules)
    await settle()
    expect(shown()).toBeNull()
    expect(root.innerHTML).not.toContain('secret')
  })

  it('does not expose API error details in the dialog', async () => {
    api.revealEndpointRules.mockRejectedValue(new Error('Bearer upstream-secret'))
    const { root } = await mountDialog()
    expect(root.querySelector('[role="alert"]')).not.toBeNull()
    expect(root.innerHTML).not.toContain('upstream-secret')
  })
})
