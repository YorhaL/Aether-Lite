import { describe, expect, it, vi } from 'vitest'

const queryProviderModels = vi.hoisted(() => vi.fn())
vi.mock('@/api/admin', () => ({ adminApi: { queryProviderModels } }))

import { fetchUpstreamModels } from '../useUpstreamModelsCache'

const response = (id: string) => ({ success: true, data: { models: [{ id, api_format: 'openai:chat' }] } })

describe('fetchUpstreamModels', () => {
  it('shares a concurrent request and lets a forced refresh bypass it', async () => {
    let resolve!: (value: ReturnType<typeof response>) => void
    queryProviderModels.mockReturnValueOnce(new Promise((done) => { resolve = done }))
    queryProviderModels.mockResolvedValueOnce(response('gpt-5.6-luna'))

    const first = fetchUpstreamModels('provider-1', 'key-a')
    expect(fetchUpstreamModels('provider-1', 'key-a')).toBe(first)
    const forced = fetchUpstreamModels('provider-1', 'key-a', true)
    expect(queryProviderModels).toHaveBeenCalledTimes(2)
    expect(queryProviderModels).toHaveBeenLastCalledWith('provider-1', 'key-a', true)

    resolve(response('gpt-5.6-sol'))
    await expect(first).resolves.toEqual({ models: [{ id: 'gpt-5.6-sol', api_format: 'openai:chat', api_formats: ['openai:chat'] }], warning: undefined })
    await expect(forced).resolves.toMatchObject({ models: [{ id: 'gpt-5.6-luna' }] })
  })

  it('turns request failures into an error result', async () => {
    queryProviderModels.mockRejectedValueOnce(new Error('boom'))
    await expect(fetchUpstreamModels('provider-2')).resolves.toMatchObject({ models: [], error: expect.any(String) })
  })
})
