import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { defineComponent, h, reactive, ref, type ComponentPublicInstance } from 'vue'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'
import EndpointFormDialog from '../EndpointFormDialog.vue'
import { refreshJson, rulePanelChanged, setRuleField, type EndpointDraft } from '../endpoint-rules'
import type { ProviderEndpoint, ProviderWithEndpointsSummary } from '@/api/endpoints'

const api = vi.hoisted(() => ({ createEndpoint: vi.fn(), updateEndpoint: vi.fn(), deleteEndpoint: vi.fn() }))
const toast = vi.hoisted(() => ({ error: vi.fn(), success: vi.fn() }))
vi.mock('@/api/endpoints', () => api)
vi.mock('@/api/admin', () => ({ adminApi: { getApiFormats: vi.fn().mockResolvedValue({ formats: [] }) } }))
vi.mock('@/composables/useToast', () => ({ useToast: () => toast }))
vi.mock('../EndpointConditionEditor.vue', () => ({ default: { render: () => null } }))
vi.mock('../EndpointRulesRevealDialog.vue', () => ({ default: { render: () => null } }))
vi.mock('@/components/common/AlertDialog.vue', () => ({ default: { render: () => null } }))
vi.mock('@/components/ui', async () => (await import('@/tests/helpers/uiStubs')).createUiStubs())

interface DialogState {
  localEndpoints: ProviderEndpoint[]
  drafts: Record<string, EndpointDraft>
  saveEndpoint: (endpoint: ProviderEndpoint) => Promise<void>
}

const endpoint: ProviderEndpoint = {
  id: 'endpoint-1', provider_id: 'provider-1', provider_name: 'Custom', api_format: 'openai:chat',
  base_url: 'https://example.test', is_active: true,
  header_rules: [{ action: 'set', key: 'x-auth', value: '***', has_value: true }],
  body_rules: [], config: {}, max_retries: 0, total_keys: 0, active_keys: 0,
  created_at: '2026-09-07T00:00:00Z', updated_at: '2026-09-07T00:00:00Z',
}
const settle = () => flushPromises(5)

async function mountDialog(endpoints = [structuredClone(endpoint)]) {
  const props = reactive({ modelValue: true, provider: { id: 'provider-1', name: 'Custom' } as ProviderWithEndpointsSummary, endpoints })
  const component = ref<ComponentPublicInstance>()
  mountComponent(defineComponent({ setup: () => () => h(EndpointFormDialog, { ...props, ref: component }) }))
  await settle()
  const state = (component.value!.$ as unknown as { setupState: DialogState }).setupState
  const draft = () => state.drafts[endpoints[0].id]
  const editSecret = (value: string) => setRuleField(draft().rules.header[0], 'value', value)
  const dirty = () => rulePanelChanged(draft(), state.localEndpoints[0])
  return { props, state, draft, editSecret, dirty, save: () => state.saveEndpoint(state.localEndpoints[0]) }
}

/** Makes the next save hang until the returned callback resolves it with the stored endpoint. */
function deferSave() {
  let resolveSave!: (saved: ProviderEndpoint) => void
  api.updateEndpoint.mockImplementationOnce(() => new Promise(resolve => { resolveSave = resolve }))
  return () => resolveSave(structuredClone(endpoint))
}

beforeEach(() => {
  api.updateEndpoint.mockReset().mockResolvedValue(structuredClone(endpoint))
  toast.error.mockReset()
})

describe('endpoint rule saving', () => {
  it('resets dirty state from the saved projection and preserves the new secret marker', async () => {
    const { draft, editSecret, dirty, save } = await mountDialog()
    editSecret('replacement-secret')
    expect(dirty()).toBe(true)
    await save()
    expect(api.updateEndpoint).toHaveBeenCalledWith(endpoint.id, { header_rules: [{ action: 'set', key: 'x-auth', value: 'replacement-secret' }] })
    expect(draft().rules.header[0]).toMatchObject({ value: '***', retainValue: true })
    expect(dirty()).toBe(false)
  })

  it('does not overwrite newer edits when a save finishes', async () => {
    const finishSave = deferSave()
    const { draft, editSecret, dirty, save } = await mountDialog()
    editSecret('first-edit')
    const saving = save()
    editSecret('newer-edit')
    finishSave()
    await saving
    expect(draft().rules.header[0].value).toBe('newer-edit')
    expect(dirty()).toBe(true)
  })

  it('refreshes JSON mode with the saved projection instead of retaining submitted plaintext', async () => {
    const { draft, dirty, save } = await mountDialog()
    refreshJson(draft())
    Object.assign(draft(), {
      jsonDirty: true,
      json: JSON.stringify({ header_rules: [{ action: 'set', key: 'x-auth', value: 'json-secret' }], body_rules: [], response_header_rules: [] }),
    })
    await save()
    expect(draft().json).not.toContain('json-secret')
    expect(JSON.parse(draft().json!).header_rules[0]).toMatchObject({ value: '***', has_value: true })
    expect(draft().jsonDirty).toBe(false)
    expect(dirty()).toBe(false)
  })

  it('clears secret drafts on close and ignores the stale save response', async () => {
    const finishSave = deferSave()
    const { props, state, editSecret, save } = await mountDialog()
    editSecret('unsaved-secret')
    const saving = save()
    props.modelValue = false
    await settle()
    finishSave()
    await saving
    expect(state.drafts).toEqual({})
    expect(state.localEndpoints).toEqual([])
  })

  it('saves a URL change while a regex rule retains its redacted pattern', async () => {
    const regexEndpoint: ProviderEndpoint = {
      ...structuredClone(endpoint), id: 'endpoint-regex', header_rules: [],
      body_rules: [{ action: 'regex_replace', path: 'messages.0.content', pattern: '***', has_pattern: true, replacement: '***', has_replacement: true }],
    }
    api.updateEndpoint.mockResolvedValueOnce(structuredClone(regexEndpoint))
    const { draft, save } = await mountDialog([regexEndpoint])
    draft().url = 'https://updated.example.test'
    await save()
    expect(toast.error).not.toHaveBeenCalled()
    expect(api.updateEndpoint).toHaveBeenCalledWith(regexEndpoint.id, { base_url: 'https://updated.example.test' })
  })

  it('portals the format selector outside the clipped dialog', () => {
    const source = readFileSync(resolve(process.cwd(), 'src/features/providers/components/EndpointFormDialog.vue'), 'utf8')
    const at = source.indexOf('v-model="newEndpoint.api_format"')
    const selector = source.slice(source.lastIndexOf('<Select', at), source.indexOf('</Select>', at))
    expect(selector).toContain(':disable-portal="false"')
    expect(selector).toContain('var(--radix-select-content-available-height)')
  })
})
