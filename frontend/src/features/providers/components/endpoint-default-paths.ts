// Formats whose base URL is the versioned API root (…/v1 or …/v1beta); their default paths are relative to it.
const API_ROOT_VERSION: Record<string, string> = {
  'openai:chat': '/v1', 'openai:responses': '/v1', 'openai:responses:compact': '/v1', 'openai:realtime': '/v1',
  'openai:search': '/v1', 'openai:embedding': '/v1', 'openai:rerank': '/v1', 'openai:image': '/v1',
  'claude:messages': '/v1', 'gemini:interactions': '/v1', 'gemini:generate_content': '/v1beta', 'gemini:embedding': '/v1beta',
}

function urlPath(baseUrl?: string | null): string {
  const raw = (baseUrl || '').trim()
  if (!raw) return ''
  try {
    return new URL(raw).pathname.replace(/\/+$/, '')
  } catch {
    const start = raw.indexOf('/')
    return start >= 0 ? raw.slice(start).split('?')[0].replace(/\/+$/, '') : ''
  }
}

export function getDefaultEndpointBaseUrl({ apiFormat, baseUrl }: { apiFormat: string; baseUrl?: string | null }): string {
  const raw = (baseUrl || '').trim()
  const suffix = API_ROOT_VERSION[apiFormat.trim().toLowerCase()]
  if (!raw || !suffix || /\/v\d+(?:beta\d*)?(?:\/|$)/i.test(urlPath(raw))) return raw
  try {
    const url = new URL(raw)
    url.pathname = `${url.pathname.replace(/\/+$/, '')}${suffix}`
    return url.toString().replace(/\/$/, '')
  } catch {
    const [base, query] = raw.split('?', 2)
    return `${base.replace(/\/+$/, '')}${suffix}${query === undefined ? '' : `?${query}`}`
  }
}

export function getDefaultEndpointPath(params: {
  apiFormat: string
  baseUrl?: string
  apiFormats: Array<{ value: string; default_path: string }>
}): string {
  const format = params.apiFormat.trim().toLowerCase()
  const defaultPath = params.apiFormats.find(f => f.value === format)?.default_path || ''
  const basePath = urlPath(params.baseUrl)
  const relative = format in API_ROOT_VERSION || (format.startsWith('openai:') && !!basePath && basePath !== '/')
  return relative ? defaultPath.replace(/^\/v\d+(?:beta\d*)?(?=\/)/i, '') : defaultPath
}
