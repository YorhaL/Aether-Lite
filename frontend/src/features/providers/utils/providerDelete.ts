import { getProviderDeleteTask, type ProviderDeleteTaskResponse } from '@/api/endpoints'

/** Poll a background provider deletion until it finishes; resolves null when aborted. */
export async function waitForProviderDelete(
  providerId: string,
  taskId: string,
  { signal, onProgress }: { signal?: AbortSignal; onProgress?: (task: ProviderDeleteTaskResponse) => void } = {},
): Promise<ProviderDeleteTaskResponse | null> {
  const deadline = Date.now() + 30 * 60 * 1000
  let failures = 0
  while (Date.now() < deadline) {
    if (signal?.aborted) return null
    let task: ProviderDeleteTaskResponse | null = null
    try {
      task = await getProviderDeleteTask(providerId, taskId)
      failures = 0
    } catch (err) {
      if (++failures >= 3) throw err
    }
    if (task) {
      onProgress?.(task)
      if (task.status === 'completed') return task
      if (task.status === 'failed') throw new Error(task.message || 'provider delete task failed')
    }
    await new Promise<void>((resolve) => {
      const timer = setTimeout(resolve, 2000)
      signal?.addEventListener('abort', () => { clearTimeout(timer); resolve() }, { once: true })
    })
  }
  throw new Error('provider delete task timeout')
}
