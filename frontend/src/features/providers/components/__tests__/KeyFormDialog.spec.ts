import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'
import KeyFormDialog from '@/features/providers/components/KeyFormDialog.vue'
import { makeProviderKey } from './providerKey.fixture'

const api = vi.hoisted(() => ({ addProviderKey: vi.fn(), updateProviderKey: vi.fn() }))

vi.mock('@/api/endpoints', () => ({ ...api, sortApiFormats: (formats: string[]) => [...formats].sort() }))
vi.mock('@/components/ui', async () => (await import('@/tests/helpers/uiStubs')).createUiStubs())
vi.mock('@/components/common/HelpHint.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).EmptyStub }))
vi.mock('@/composables/useToast', () => ({ useToast: () => ({ success: vi.fn(), error: vi.fn() }) }))
vi.mock('lucide-vue-next', async () => (await import('@/tests/helpers/uiStubs')).createIconStubs(['Key', 'SquarePen']))

async function mountForm(props: Record<string, unknown>) {
  const { root } = mountComponent(KeyFormDialog, {
    props: { open: true, endpoint: null, editingKey: null, providerId: 'provider-1', availableApiFormats: ['openai:chat'], ...props },
  })
  await flushPromises()
  const input = (selector: string) => root.querySelector<HTMLInputElement>(selector)!
  const type = (selector: string, value: string) => {
    input(selector).value = value
    input(selector).dispatchEvent(new Event('input', { bubbles: true }))
  }
  const submit = async () => {
    root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))
    await flushPromises()
  }
  return { input, type, submit }
}

beforeEach(() => {
  api.addProviderKey.mockReset().mockResolvedValue(makeProviderKey())
  api.updateProviderKey.mockReset().mockResolvedValue(makeProviderKey())
})

describe('KeyFormDialog', () => {
  it.each([
    ['keeps a positive number', '5', 5],
    ['clears to null instead of an empty string', '', null],
  ])('concurrent_limit %s', async (_, typed, expected) => {
    const saved = vi.fn()
    const form = await mountForm({ editingKey: makeProviderKey({ rpm_limit: 42, concurrent_limit: 3 }), onSaved: saved })
    expect(form.input('#concurrent_limit').value).toBe('3')
    expect(form.input('#rpm_limit').value).toBe('42')

    form.type('#concurrent_limit', typed)
    await form.submit()

    expect(api.updateProviderKey).toHaveBeenCalledWith('provider-key-1', expect.objectContaining({ concurrent_limit: expected, rpm_limit: 42 }))
    expect(saved).toHaveBeenCalled()
  })

  it('creates a key with parsed patterns and stays open for the next one', async () => {
    const onClose = vi.fn()
    const form = await mountForm({ onClose })
    form.type('[id^="key-name-"]', 'Backup')
    await form.submit()

    expect(api.addProviderKey).toHaveBeenCalledWith('provider-1', expect.objectContaining({
      name: 'Backup',
      api_formats: ['openai:chat'],
      auth_type: 'api_key',
      rate_multipliers: null,
      model_include_patterns: [],
    }))
    expect(onClose).not.toHaveBeenCalled()
  })
})
