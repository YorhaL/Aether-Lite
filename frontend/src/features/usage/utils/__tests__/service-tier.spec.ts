import { describe, expect, it } from 'vitest'

import { formatServiceTierFact } from '../service-tier'

describe('formatServiceTierFact', () => {
  it.each([
    ['priority', 'Fast'],
    ['fast', 'Fast'],
    [' Priority ', 'Fast'],
    ['FAST', 'Fast'],
    ['  Batch  ', 'Batch'],
    ['  ', null],
    [0, null],
  ])('formats %j as %j', (tier, expected) => {
    expect(formatServiceTierFact(tier)).toBe(expected)
  })
})
