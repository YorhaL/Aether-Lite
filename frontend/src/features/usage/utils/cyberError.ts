const TEXT_MARKERS = ['possible cybersecurity risk', 'trusted access for cyber', 'chatgpt.com/cyber']
const CLASSIFIER_FIELDS = ['code', 'type', 'category', 'reason']
const NESTED_FIELDS = [
  'error', 'errors', 'message', 'error_message', 'detail', 'body', 'response_body', 'upstream_error', 'failure_summary',
]
// Deliberately narrower than a substring check so ordinary cybersecurity content is not badged.
const CLASSIFIER_PATTERN = /^(?:cyber|cyber_policy|(?:cyber|cybersecurity)_(?:policy|safety|risk)(?:_(?:violation|error|refusal|blocked))?)$/
const SERIALIZED_CLASSIFIER_PATTERN = /["'](?:code|type|category|reason)["']\s*:\s*["'](?:cyber|cyber[-_ ]policy|cyber[-_ ]safety|cybersecurity[-_ ](?:policy|risk))["']/i

function detect(value: unknown, seen: WeakSet<object>): boolean {
  if (typeof value === 'string') {
    const text = value.trim().toLowerCase()
    return !!text && (TEXT_MARKERS.some(marker => text.includes(marker)) || SERIALIZED_CLASSIFIER_PATTERN.test(text))
  }
  if (value === null || typeof value !== 'object' || seen.has(value)) return false
  seen.add(value)
  if (Array.isArray(value)) return value.some(item => detect(item, seen))
  const record = value as Record<string, unknown>
  return CLASSIFIER_FIELDS.some((field) => {
    const classifier = record[field]
    return typeof classifier === 'string' && CLASSIFIER_PATTERN.test(classifier.trim().toLowerCase().replace(/[\s-]+/g, '_'))
  }) || NESTED_FIELDS.some(field => detect(record[field], seen))
}

/**
 * Detects the provider's Cyber Policy refusal without treating generic HTTP 400,
 * invalid_request, or ordinary uses of the word "cyber" as policy failures.
 */
export function isCyberPolicyError(value: unknown): boolean {
  return detect(value, new WeakSet<object>())
}
