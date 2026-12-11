import { beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'

import ModelDirectivesManagement from '../ModelDirectivesManagement.vue'

const apiMocks = vi.hoisted(() => ({
  getSystemConfig: vi.fn(),
  updateSystemConfig: vi.fn(),
}))
const toastMocks = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn() }))

vi.mock('@/api/admin', () => ({
  adminApi: {
    getSystemConfig: apiMocks.getSystemConfig,
    updateSystemConfig: apiMocks.updateSystemConfig,
  },
}))

vi.mock('@/composables/useToast', () => ({ useToast: () => toastMocks }))
vi.mock('@/utils/logger', () => ({ log: { error: vi.fn() } }))

vi.mock('@/components/layout', async () => {
  const { slotPassthroughStub } = await import('@/tests/helpers/uiStubs')
  return { PageContainer: slotPassthroughStub('main'), PageHeader: slotPassthroughStub('header') }
})
vi.mock('@/components/ui/button.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).ButtonStub }))
vi.mock('@/components/ui/card.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).passthroughStub('section', 'CardStub') }))
vi.mock('@/components/ui/switch.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).SwitchStub }))

vi.mock('@/features/model-directives/ModelDirectivesPanel.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return { default: defineComponent({
    props: { config: { type: Object, required: true }, loading: Boolean },
    emits: ['save'],
    setup(props, { emit }) {
      return () => h('div', [
        h('div', {
          'data-testid': 'directive-panel',
          'data-reasoning-enabled': String(
            (props.config as { reasoning_effort?: { enabled?: boolean } }).reasoning_effort?.enabled,
          ),
        }),
        h('button', {
          'data-testid': 'save-config',
          onClick: () => emit('save', {
            ...(props.config as Record<string, unknown>),
            reasoning_effort: {
              ...((props.config as { reasoning_effort: Record<string, unknown> }).reasoning_effort),
              enabled: false,
            },
          }),
        }),
      ])
    },
  }) }
})

beforeEach(() => {
  vi.clearAllMocks()
  apiMocks.getSystemConfig.mockImplementation(async (key: string) => {
    if (key === 'enable_model_directives') {
      return { key, value: false }
    }
    return {
      key: 'model_directives',
      value: { reasoning_effort: { enabled: true, api_formats: {} } },
    }
  })
  apiMocks.updateSystemConfig.mockResolvedValue(undefined)
})

describe('ModelDirectivesManagement', () => {
  it('binds the page switch directly to enable_model_directives, not the reasoning sub-setting', async () => {
    const { root } = mountComponent(ModelDirectivesManagement)
    await flushPromises()

    const moduleSwitch = root.querySelector(
      'button[aria-label="启用模型后缀参数模块"]',
    ) as HTMLButtonElement
    expect(moduleSwitch.getAttribute('aria-pressed')).toBe('false')
    expect(root.querySelector('[data-testid="directive-panel"]')
      ?.getAttribute('data-reasoning-enabled')).toBe('true')

    moduleSwitch.click()
    await flushPromises()

    expect(apiMocks.updateSystemConfig).toHaveBeenCalledWith(
      'enable_model_directives',
      true,
      '模型后缀参数启用状态',
    )
    expect(moduleSwitch.getAttribute('aria-pressed')).toBe('true')
  })

  it('keeps the configuration visible when only the enable_model_directives request fails', async () => {
    apiMocks.getSystemConfig.mockImplementation(async (key: string) => {
      if (key === 'enable_model_directives') {
        throw new Error('toggle status unavailable')
      }
      return {
        key: 'model_directives',
        value: { reasoning_effort: { enabled: true, api_formats: {} } },
      }
    })
    const { root } = mountComponent(ModelDirectivesManagement)
    await flushPromises()

    expect(root.querySelector('[data-testid="directive-panel"]')
      ?.getAttribute('data-reasoning-enabled')).toBe('true')
    expect(toastMocks.error).toHaveBeenCalledWith('获取模型后缀参数模块状态失败')
  })

  it('applies enable_model_directives even when the configuration request fails', async () => {
    apiMocks.getSystemConfig.mockImplementation(async (key: string) => {
      if (key === 'enable_model_directives') {
        return { key, value: true }
      }
      throw new Error('configuration unavailable')
    })
    const { root } = mountComponent(ModelDirectivesManagement)
    await flushPromises()

    const moduleSwitch = root.querySelector(
      'button[aria-label="启用模型后缀参数模块"]',
    ) as HTMLButtonElement
    expect(moduleSwitch.getAttribute('aria-pressed')).toBe('true')
    expect(toastMocks.error).toHaveBeenCalledWith('获取模型后缀参数配置失败')
  })
})
