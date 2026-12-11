import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mountComponent } from '@/tests/helpers/mount'

import AuthCallback from '../AuthCallback.vue'

const routerReplaceMock = vi.hoisted(() => vi.fn())
const authStoreMock = vi.hoisted(() => ({
  canAccessAdmin: false,
  restoreSession: vi.fn(),
  fetchCurrentUser: vi.fn(),
}))
const toastMocks = vi.hoisted(() => ({ success: vi.fn(), error: vi.fn() }))

vi.mock('vue-router', async (importOriginal) => {
  const actual = await importOriginal<typeof import('vue-router')>()
  return {
    ...actual,
    useRoute: () => ({ query: {} }),
    useRouter: () => ({ replace: routerReplaceMock }),
  }
})

vi.mock('@/stores/auth', () => ({ useAuthStore: () => authStoreMock }))
vi.mock('@/composables/useToast', () => ({ useToast: () => toastMocks }))
vi.mock('@/i18n', () => ({
  useI18n: () => ({ t: (key: string) => key }),
  setI18nLocale: vi.fn(),
}))
vi.mock('@/components/ui/card.vue', async () => ({ default: (await import('@/tests/helpers/uiStubs')).passthroughStub('div', 'CardStub') }))

describe('AuthCallback', () => {
  beforeEach(() => {
    routerReplaceMock.mockReset()
    authStoreMock.restoreSession.mockReset().mockResolvedValue(true)
    authStoreMock.fetchCurrentUser.mockReset().mockResolvedValue({ id: 'user-1' })
    toastMocks.success.mockReset()
    toastMocks.error.mockReset()
    sessionStorage.clear()
    window.history.replaceState({}, '', '/auth/callback#access_token=legacy-url-token')
  })

  afterEach(() => {
    document.body.innerHTML = ''
  })

  it('discards a legacy fragment and restores only through the HttpOnly cookie', async () => {
    mountComponent(AuthCallback)
    await flushPromises(5)

    expect(window.location.hash).toBe('')
    expect(authStoreMock.restoreSession).toHaveBeenCalledWith(false, true)
    expect(authStoreMock.fetchCurrentUser).toHaveBeenCalledTimes(1)
    expect(routerReplaceMock).toHaveBeenCalledWith('/dashboard')
  })
})
