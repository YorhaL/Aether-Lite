import { describe, expect, it } from 'vitest'

import { isCyberPolicyError } from '../cyberError'

describe('isCyberPolicyError', () => {
  it.each([
    { error: { type: 'invalid_request', code: 400, message: 'This content was flagged for possible cybersecurity risk. https://chatgpt.com/cyber' } },
    { error: { code: 'CYBER_POLICY' } },
    { error: { type: 'CYBER' } },
    { error: { reason: 'cyber-policy' } },
    { error: { category: 'cyber_policy_violation' } },
    { error: { type: 'cybersecurity-risk' } },
    '{"error":{"type":"cyber"}}',
  ])('recognizes the provider Cyber Policy refusal %o', (error) => {
    expect(isCyberPolicyError(error)).toBe(true)
  })

  it.each([
    { error: { type: 'invalid_request', message: 'The request payload is malformed', code: 400 } },
    'The cyber security report was generated successfully',
  ])('does not classify %o as a Cyber Policy failure', (error) => {
    expect(isCyberPolicyError(error)).toBe(false)
  })
})
