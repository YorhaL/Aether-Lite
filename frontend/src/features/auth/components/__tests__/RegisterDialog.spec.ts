import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises as settle, mountComponent } from '@/tests/helpers/mount'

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

vi.mock('@/components/ui', async () => ({ Dialog: (await import('@/tests/helpers/uiStubs')).DialogStub }))
vi.mock('@/components/ui/button.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).ButtonStub }))
vi.mock('@/components/ui/input.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).InputStub }))
vi.mock('@/components/ui/label.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).LabelStub }))

const mountRegisterDialog = (props: Record<string, unknown> = {}) => mountComponent(RegisterDialog, {
  props: { open: true, requireEmailVerification: true, emailConfigured: true, 'onUpdate:open': vi.fn(), ...props },
}).root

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
