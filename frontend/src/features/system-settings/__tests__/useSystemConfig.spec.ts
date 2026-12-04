import { beforeEach, describe, expect, it, vi } from 'vitest'

const { getAllSystemConfigsMock, updateSystemConfigMock, updateReferralSettingsMock, successMock, errorMock, logErrorMock } = vi.hoisted(() => ({
  getAllSystemConfigsMock: vi.fn(),
  updateSystemConfigMock: vi.fn(),
  updateReferralSettingsMock: vi.fn(),
  successMock: vi.fn(),
  errorMock: vi.fn(),
  logErrorMock: vi.fn(),
}))

vi.mock('@/api/admin', () => ({
  adminApi: {
    getAllSystemConfigs: getAllSystemConfigsMock,
    updateSystemConfig: updateSystemConfigMock,
    updateReferralSettings: updateReferralSettingsMock,
    getSystemVersion: vi.fn(),
  },
}))

vi.mock('@/composables/useToast', () => ({
  useToast: () => ({
    success: successMock,
    error: errorMock,
  }),
}))

vi.mock('@/composables/useSiteInfo', () => ({
  useSiteInfo: () => ({
    refreshSiteInfo: vi.fn(),
  }),
}))

vi.mock('@/utils/logger', () => ({
  log: {
    error: logErrorMock,
  },
}))

import { useSystemConfig } from '../composables/useSystemConfig'
import { getI18nLocale, setI18nLocale } from '@/i18n'

describe('useSystemConfig', () => {
  beforeEach(() => {
    getAllSystemConfigsMock.mockReset()
    updateSystemConfigMock.mockReset()
    updateReferralSettingsMock.mockReset()
    successMock.mockReset()
    errorMock.mockReset()
    logErrorMock.mockReset()
  })

  it('loads config keys in one request and keeps change detection disabled until the baseline is ready', async () => {
    let resolveConfigs!: (value: Array<{ key: string, value: unknown, is_set?: boolean }>) => void
    getAllSystemConfigsMock.mockImplementation(() => new Promise((resolve) => {
      resolveConfigs = resolve
    }))

    const state = useSystemConfig()
    const loadPromise = state.loadSystemConfig()

    expect(getAllSystemConfigsMock).toHaveBeenCalledTimes(1)
    expect(getAllSystemConfigsMock).toHaveBeenCalledWith({ cacheTtlMs: 30_000 })

    state.systemConfig.value.request_record_level = 'headers'
    expect(state.systemConfigLoading.value).toBe(true)
    expect(state.hasLogConfigChanges.value).toBe(false)

    resolveConfigs([
      { key: 'request_record_level', value: 'basic' },
      { key: 'proxy_node_metrics_cleanup_batch_size', value: 5000 },
    ])
    await loadPromise

    expect(state.systemConfigLoading.value).toBe(false)
    expect(state.systemConfig.value.request_record_level).toBe('basic')
    expect(state.hasLogConfigChanges.value).toBe(false)

    state.systemConfig.value.request_record_level = 'full'
    expect(state.hasLogConfigChanges.value).toBe(true)
  })

  it('uses backend-compatible defaults when config rows have not been persisted yet', async () => {
    getAllSystemConfigsMock.mockResolvedValue([])

    const state = useSystemConfig()
    await state.loadSystemConfig()

    expect(state.systemConfig.value.request_record_level).toBe('basic')
    expect(state.systemConfig.value.request_record_compact_base64_images).toBe(false)
    expect(state.systemConfig.value.request_record_max_body_size_kb).toBe(0)
    expect(state.systemConfig.value).not.toHaveProperty('max_request_body_size')
    expect(state.systemConfig.value).not.toHaveProperty('max_response_body_size')
    expect(state.systemConfig.value).not.toHaveProperty('enable_openai_image_sync_heartbeat')
    expect(state.systemConfig.value).not.toHaveProperty('enable_standard_text_sync_heartbeat')
    expect(state.systemConfig.value).not.toHaveProperty('cyber_continue_failover')
  })











  it('loads and saves request-record body storage controls', async () => {
    getAllSystemConfigsMock.mockResolvedValue([
      { key: 'request_record_compact_base64_images', value: true },
      { key: 'request_record_max_body_size_kb', value: 512 },
    ])
    updateSystemConfigMock.mockResolvedValue({})

    const state = useSystemConfig()
    await state.loadSystemConfig()

    expect(state.systemConfig.value.request_record_compact_base64_images).toBe(true)
    expect(state.systemConfig.value.request_record_max_body_size_kb).toBe(512)
    state.systemConfig.value.request_record_max_body_size_kb = 256
    expect(state.hasLogConfigChanges.value).toBe(true)

    await state.saveLogConfig()

    expect(updateSystemConfigMock).toHaveBeenCalledWith(
      'request_record_compact_base64_images',
      true,
      '请求记录 Base64 图片精简开关'
    )
    expect(updateSystemConfigMock).toHaveBeenCalledWith(
      'request_record_max_body_size_kb',
      256,
      '请求记录单个 Body 大小上限（KB），0 表示不限制'
    )
    expect(state.hasLogConfigChanges.value).toBe(false)
  })
  it('keeps persisted configuration metadata and user values independent of the UI language', async () => {
    const previous = getI18nLocale()
    try {
      setI18nLocale('en-US')
      getAllSystemConfigsMock.mockResolvedValue([])
      updateSystemConfigMock.mockResolvedValue(undefined)
      const state = useSystemConfig()
      await state.loadSystemConfig()
      state.systemConfig.value.site_name = '保存'
      state.systemConfig.value.site_subtitle = '删除'
      await state.saveSiteInfo()
      expect(updateSystemConfigMock).toHaveBeenCalledWith('site_name', '保存', '站点名称')
      expect(updateSystemConfigMock).toHaveBeenCalledWith('site_subtitle', '删除', '站点副标题')
      expect(successMock).toHaveBeenCalledWith('Site information saved')
    } finally {
      setI18nLocale(previous)
    }
  })
})
