import { describe, expect, it } from 'vitest'
import { formatCandidateSkipReason } from '../skipReason'

describe('formatCandidateSkipReason', () => {
  it.each([
    ['key_rpm_exhausted', '密钥本分钟请求数已达上限'],
    ['provider_concurrency_limit_reached', '上游提供商并发已达上限'],
    ['  key_circuit_open  ', '密钥熔断中（连续失败后暂停）'],
    ['brand_new_reason', 'brand_new_reason'],
    [undefined, ''],
    [null, ''],
    ['   ', ''],
  ])('formats %j as %j', (reason, expected) => {
    expect(formatCandidateSkipReason(reason)).toBe(expected)
  })

  it.each([
    'account_quota_exhausted', 'api_key_concurrency_limit_reached', 'auth_api_key_concurrency_limit_reached',
    'key_health_score_zero', 'pool_key_lease_busy', 'provider_key_concurrency_limit_reached',
    'provider_quota_blocked', 'transport_unsupported',
  ])('labels the backend allowlisted reason %s', reason => {
    expect(formatCandidateSkipReason(reason)).not.toBe(reason)
  })
})
