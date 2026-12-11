import { describe, expect, it } from 'vitest'
import { mergeUsageBillingSnapshot as merge, resolveUsageBilling as resolve } from '../usageBilling'

describe('resolveUsageBilling', () => {
  it.each([
    ['invalid multiplier falls back to the historical charge', { cost: 2, actual_cost: 0.5, billing_multiplier: -1 }, 0.5, 1],
    ['absent multiplier falls back to the historical charge', { cost: 2, actual_cost: 0.5 }, 0.5, 1],
    ['no historical charge stays unknown', { cost: 2 }, null, 1],
    ['a zero historical charge is real', { cost: 2, actual_cost: 0 }, 0, 1],
    ['an explicit unavailable charge is never recalculated', { cost: 2, actual_cost: 0.5, billing_multiplier: 3, billing_cost: null }, null, 3],
    ['an invalid charge is unavailable', { cost: 2, billing_multiplier: 3, billing_cost: Number.NaN }, null, 3],
    ['an overflowing product stays unknown', { cost: Number.MAX_VALUE, billing_multiplier: 2 }, null, 2],
    ['an unknown base cost stays unknown', { cost: Number.NaN, billing_multiplier: 0 }, null, 0],
    ['a captured zero is kept', { cost: 2, billing_multiplier: 3, billing_cost: 0 }, 0, 3],
  ])('%s', (_, record, cost, multiplier) => {
    expect(resolve(record)).toEqual({ cost, multiplier })
  })
})

describe('mergeUsageBillingSnapshot', () => {
  it('keeps a snapshot across sparse or stale updates and accepts authoritative zeroes', () => {
    const existing = { billing_multiplier: 2, billing_cost: 4 }
    const free = { billing_multiplier: 0, billing_cost: 0 }
    expect(merge(existing, {})).toEqual(existing)
    expect(merge(existing, { billing_multiplier: null })).toEqual(existing)
    expect(merge(existing, free, false)).toEqual(existing)
    expect(merge(existing, free)).toEqual(free)
  })

  it.each([null, Number.NaN, -1])('retains an authoritative unavailable amount %s across sparse refreshes', (billingCost) => {
    const unavailable = merge({ cost: 2, billing_multiplier: 2, billing_cost: 4 }, { billing_cost: billingCost })
    expect(unavailable.billing_cost).toBeNull()
    const refreshed = merge({ ...unavailable, cost: 2 }, { cost: 3, billing_multiplier: 4 })
    expect(resolve({ ...refreshed, cost: 3 })).toEqual({ cost: null, multiplier: 4 })
    expect(merge(refreshed, { billing_cost: 12 }).billing_cost).toBe(12)
  })

  it('never attaches one group name or amount to another group', () => {
    const existing = { routing_group_id: 'g1', routing_group_name: '历史分组', billing_multiplier: 2, billing_cost: 4 }
    expect(merge(existing, { routing_group_id: 'g2', routing_group_name: '新分组' }, false)).toEqual(existing)
    const changed = merge(existing, { routing_group_id: 'g2' })
    expect(changed).toEqual({ routing_group_id: 'g2', routing_group_name: undefined, billing_multiplier: undefined, billing_cost: null })
    expect(resolve({ ...changed, cost: 2, actual_cost: 0.5 })).toEqual({ cost: null, multiplier: 1 })
    expect(resolve({ ...merge(existing, { routing_group_id: 'g2', billing_multiplier: 3, billing_cost: 6 }), cost: 2 })).toEqual({ cost: 6, multiplier: 3 })
  })

  it.each([
    ['a new multiplier', { billing_multiplier: 2, billing_cost: 4 }, { billing_multiplier: 0 }, 2, { cost: 0, multiplier: 0 }],
    ['a first multiplier', { billing_cost: 4 }, { billing_multiplier: 0 }, 2, { cost: 0, multiplier: 0 }],
    ['a changed factor in the same group', { cost: 2, routing_group_id: 'g1', billing_multiplier: 2, billing_cost: 4 }, { routing_group_id: 'g1', billing_multiplier: 6 }, 2, { cost: 12, multiplier: 6 }],
    ['an advanced base cost', { cost: 0, routing_group_id: 'g1', billing_multiplier: 2, billing_cost: 0 }, { cost: 3, routing_group_id: 'g1', billing_multiplier: 2 }, 3, { cost: 6, multiplier: 2 }],
  ])('recalculates instead of reusing a paired amount after %s', (_, existing, next, cost, expected) => {
    expect(resolve({ ...merge(existing, next), cost })).toEqual(expected)
  })

  it('keeps a pending amount for stale updates and accepts a paired amount', () => {
    const pending = { cost: 0, routing_group_id: 'g1', billing_multiplier: 2, billing_cost: 0 }
    expect(merge(pending, { cost: 3 }, false).billing_cost).toBe(0)
    expect(merge(pending, { cost: 3, billing_cost: 5.99999999 }).billing_cost).toBe(5.99999999)
  })
})
