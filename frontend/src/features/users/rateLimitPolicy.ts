import type { MessageKey } from '@/i18n/messages'
import type { User } from '@/api/users'

type UserRateLimitPolicyInput = Pick<User, 'rate_limit' | 'effective_policy'>
type Translate = (key: MessageKey) => string

export function resolveUserEffectiveRateLimit(
  user: UserRateLimitPolicyInput,
): number | null | undefined {
  const policy = user.effective_policy?.rate_limit
  return policy ? policy.value : user.rate_limit
}

export function formatUserEffectiveRateLimitSource(
  user: UserRateLimitPolicyInput,
  translate: Translate,
  locale: string,
): string {
  const policy = user.effective_policy?.rate_limit
  if (!policy) return ''
  if (policy.source === 'group' && policy.group_name) {
    return `${translate('lite.text2453f200')}${policy.group_name}`
  }
  if (policy.source === 'combined') {
    const groupNames = Array.isArray(policy.group_names)
      ? policy.group_names.join(locale === 'en-US' ? ', ' : '、')
      : ''
    return groupNames
      ? `${translate('lite.textfcc68a1c')}${groupNames}`
      : translate('lite.text5e5aac84')
  }
  if (policy.source === 'user') {
    return translate('lite.text130ad278')
  }
  return translate('lite.text52298037')
}
