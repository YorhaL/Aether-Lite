import { describe, expect, it } from 'vitest'

import {
  calculateOutputRate,
  formatDurationMs,
  formatOutputRate,
  formatOutputRateValue,
  getDisplayOutputRate,
  getGenerationTimeMs,
  getOutputRateDurationMs,
} from '../performance'

const timing = (overrides = {}) => ({ output_tokens: 50, response_time_ms: 1000, first_byte_time_ms: 500, upstream_is_stream: true, ...overrides })

describe('usage performance metrics', () => {
  it('measures stream rates after the first byte and standard rates over the whole request', () => {
    expect(getGenerationTimeMs({ response_time_ms: 1000, first_byte_time_ms: 250 })).toBe(750)
    expect(calculateOutputRate(timing())).toBe(100)
    expect(getOutputRateDurationMs(timing({ upstream_is_stream: false }))).toBe(1000)
    expect(getDisplayOutputRate(timing({ upstream_is_stream: false }))).toBe(50)
    expect(getDisplayOutputRate(timing({ upstream_is_stream: false, first_byte_time_ms: undefined }))).toBe(50)
  })

  it.each([
    ['no output tokens', { output_tokens: 0 }],
    ['first byte at completion', { first_byte_time_ms: 1000 }],
  ])('has no rate with %s', (_, overrides) => {
    expect(calculateOutputRate(timing(overrides))).toBeNull()
  })

  it('hides implausible rates from very short generation tails', () => {
    const tail = timing({ output_tokens: 300, first_byte_time_ms: 950 })
    expect(calculateOutputRate(tail)).toBe(6000)
    expect(getDisplayOutputRate(tail)).toBeNull()
  })

  it('formats durations and output rates for compact UI display', () => {
    expect(formatDurationMs(456)).toBe('456ms')
    expect(formatDurationMs(1234)).toBe('1.23s')
    expect(formatOutputRateValue(87.65)).toBe('87.7')
    expect(formatOutputRate(87.65)).toBe('87.7 tps')
    expect(formatOutputRate(1200)).toBe('1,200 tps')
    expect(formatOutputRate(null)).toBe('-')
  })
})
