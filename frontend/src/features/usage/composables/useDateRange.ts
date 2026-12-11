import type { PeriodValue, DateRangeParams } from '../types'

const PERIODS: readonly string[] = ['today', 'yesterday', 'last7days', 'last30days', 'last90days']

/** Server-side preset in the viewer's timezone; an unknown period means "no time filter". */
export function getDateRangeFromPeriod(period: PeriodValue): DateRangeParams {
  if (!PERIODS.includes(period)) return {}
  return {
    preset: period,
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    tz_offset_minutes: -new Date().getTimezoneOffset(),
  }
}
