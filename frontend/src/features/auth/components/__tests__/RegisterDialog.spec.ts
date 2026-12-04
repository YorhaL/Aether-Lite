import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { createApp, nextTick, type App } from 'vue'

import RegisterDialog from '../RegisterDialog.vue'

const authApiMocks = vi.hoisted(() => ({
  sendVerificationCode: vi.fn(),
  getVerificationStatus: vi.fn(),
  verifyEmail: vi.fn(),
  register: vi.fn(),
}))

vi.mock('@/api/auth', () => ({
  authApi: authApiMocks,
}))

vi.mock('@/composables/useToast', () => ({
  useToast: () => ({
    success: vi.fn(),
    error: vi.fn(),
  }),
}))

vi.mock('@/utils/errorParser', () => ({
  parseApiError: (_error: unknown, fallback: string) => fallback,
}))

vi.mock('@/components/ui', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    Dialog: defineComponent({
      name: 'DialogStub',
      props: { open: { type: Boolean, default: false } },
      emits: ['update:open'],
      setup(props, { slots }) {
        return () => props.open
          ? h('div', [slots.default?.(), slots.footer?.()])
          : null
      },
    }),
  }
})

vi.mock('@/components/ui/button.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'ButtonStub',
      props: {
        disabled: { type: Boolean, default: false },
        type: { type: String, default: 'button' },
      },
      emits: ['click'],
      setup(props, { attrs, emit, slots }) {
        return () => h('button', {
          ...attrs,
          type: props.type,
          disabled: props.disabled,
          onClick: (event: MouseEvent) => emit('click', event),
        }, slots.default?.())
      },
    }),
  }
})

vi.mock('@/components/ui/input.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'InputStub',
      props: {
        modelValue: { type: [String, Number], default: '' },
        disabled: { type: Boolean, default: false },
        type: { type: String, default: 'text' },
        id: { type: String, default: undefined },
      },
      emits: ['update:modelValue'],
      setup(props, { attrs, emit }) {
        return () => h('input', {
          ...attrs,
          id: props.id,
          type: props.type,
          disabled: props.disabled,
          value: props.modelValue,
          onInput: (event: Event) => emit('update:modelValue', (event.target as HTMLInputElement).value),
        })
      },
    }),
  }
})

vi.mock('@/components/ui/label.vue', async () => {
  const { defineComponent, h } = await import('vue')
  return {
    default: defineComponent({
      name: 'LabelStub',
      setup(_props, { attrs, slots }) {
        return () => h('label', attrs, slots.default?.())
      },
    }),
  }
})

const mountedApps: Array<{ app: App, root: HTMLElement }> = []

function mountRegisterDialog(props: Record<string, unknown> = {}) {
  const root = document.createElement('div')
  document.body.appendChild(root)
  const app = createApp(RegisterDialog, {
    open: true,
    requireEmailVerification: true,
    emailConfigured: true,
    'onUpdate:open': vi.fn(),
    ...props,
  })
  app.mount(root)
  mountedApps.push({ app, root })
  return root
}

async function settle() {
  for (let index = 0; index < 4; index += 1) {
    await Promise.resolve()
    await nextTick()
  }
}

beforeEach(() => {
  localStorage.clear()
  window.history.replaceState({}, '', '/')
  authApiMocks.sendVerificationCode.mockReset()
  authApiMocks.getVerificationStatus.mockReset()
  authApiMocks.verifyEmail.mockReset()
  authApiMocks.register.mockReset()
  authApiMocks.getVerificationStatus.mockResolvedValue({
    has_pending_code: false,
    is_verified: false,
    cooldown_remaining: null,
    code_expires_in: null,
  })
  authApiMocks.sendVerificationCode.mockResolvedValue({
    success: true,
    message: 'ok',
    expire_minutes: 5,
    verification_token: 'verification-session-token',
  })
})

afterEach(() => {
  for (const { app, root } of mountedApps.splice(0)) {
    app.unmount()
    root.remove()
  }
  document.body.innerHTML = ''
})

describe('RegisterDialog email verification flow', () => {
  it('enables sending verification code once email is entered', async () => {
    const root = mountRegisterDialog()
    await settle()

    const emailInput = root.querySelector('#reg-email') as HTMLInputElement
    emailInput.value = 'alice@example.com'
    emailInput.dispatchEvent(new Event('input'))
    await settle()

    const buttons = Array.from(root.querySelectorAll('button')) as HTMLButtonElement[]
    const sendButton = buttons.find((button) => button.type === 'button' && !button.disabled) as HTMLButtonElement
    expect(sendButton).toBeDefined()
    sendButton.click()
    await settle()

    expect(authApiMocks.sendVerificationCode).toHaveBeenCalledWith('alice@example.com')
  })
})

async function fillRegistration(root: HTMLElement) {
  for (const [selector, value] of [['#reg-uname', 'new-user'], ['input[autocomplete="new-password"]', 'securePass123']]) {
    const fields = root.querySelectorAll<HTMLInputElement>(selector)
    for (const input of fields) {
      input.value = value
      input.dispatchEvent(new Event('input'))
    }
  }
  await settle()
}
function submit(root: HTMLElement) { root.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true })) }

describe('Lite direct registration', () => {
  it('registers directly without an invitation input or validation request', async () => {
    authApiMocks.register.mockResolvedValue({ message: '注册成功' })
    const root = mountRegisterDialog({ requireEmailVerification: false })
    await settle()
    expect(root.querySelector('#reg-invite-code')).toBeNull()
    await fillRegistration(root)
    submit(root)
    await settle()
    expect(authApiMocks.register).toHaveBeenCalledWith({ username: 'new-user', password: 'securePass123' })
  })
})
