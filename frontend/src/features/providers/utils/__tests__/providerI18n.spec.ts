import { afterEach, describe, expect, it } from 'vitest'
import { setI18nLocale } from '@/i18n'

import { CONDITION_OP_OPTIONS } from '@/features/providers/components/endpoint-rules'
import { formatRequestScope } from '../modelMappingScope'

afterEach(() => setI18nLocale('zh-CN'))

describe('provider locale switching', () => {
  it('updates shared option labels and generated validation messages', () => {
    expect(CONDITION_OP_OPTIONS[0].label).toBe('等于')
    expect(formatRequestScope(undefined)).toBe('所有请求')
    setI18nLocale('en-US')
    expect(CONDITION_OP_OPTIONS[0].label).toBe('Equals')
    expect(formatRequestScope(undefined)).toBe('All requests')
  })
})
