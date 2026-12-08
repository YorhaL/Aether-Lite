import { describe, expect, it } from 'vitest'
import type { LocationQuery, RouteLocationNormalizedLoaded } from 'vue-router'

import { buildBreadcrumbs, buildNavigation } from '@/layouts/main-layout/navigation'
import type { MessageKey } from '@/i18n'

const translate = (key: MessageKey) => `tx:${key}`

function route(path: string, name?: string, meta: Record<string, unknown> = {}, query: LocationQuery = {}): RouteLocationNormalizedLoaded {
  return {
    path,
    fullPath: path,
    query,
    hash: '',
    name,
    params: {},
    matched: [],
    meta,
    redirectedFrom: undefined,
  } as RouteLocationNormalizedLoaded
}

describe('main layout navigation builder', () => {
  it('builds the lite user navigation with management tokens in resources', () => {
    const navigation = buildNavigation({
      canAccessAdmin: false,
      t: translate,
    })

    expect(navigation.map(group => group.title)).toEqual([
      'tx:nav.group.overview',
      'tx:nav.group.resources',
      'tx:nav.group.account',
    ])
    expect(navigation[1]?.items.map(item => item.href)).toEqual([
      '/dashboard/models',
      '/dashboard/api-keys',
      '/dashboard/management-tokens',
    ])
  })

  it('does not expose remote control or legacy module management in Lite navigation', () => {
    for (const canAccessAdmin of [false, true]) {
      const navigation = buildNavigation({ canAccessAdmin, t: translate })
      const hrefs = navigation.flatMap(group => group.items.map(item => item.href))
      expect(hrefs.some(href => href.includes('vscodex'))).toBe(false)
      expect(hrefs).not.toContain('/admin/modules')
      expect(hrefs).not.toContain('/admin/notification-service')
    }
  })

  it('keeps the five overview and analysis destinations in product order', () => {
    const navigation = buildNavigation({ canAccessAdmin: true })
    expect(navigation[0]?.items.map(item => item.href)).toEqual([
      '/admin/dashboard', '/admin/usage', '/admin/operations', '/admin/user-stats', '/admin/cost-analysis',
    ])
  })

  it('offers one provider destination for management and scheduling', () => {
    const navigation = buildNavigation({ canAccessAdmin: true })
    const destinations = navigation.flatMap(group => group.items.map(item => item.href))

    expect(destinations.filter(href => href === '/admin/providers')).toHaveLength(1)
    expect(destinations).not.toContain('/admin/routing')
  })

  it('organizes admin navigation into five concise domain groups with unique icons', () => {
    const navigation = buildNavigation({ canAccessAdmin: true, t: translate })
    expect(navigation.map(group => group.title)).toEqual([
      'tx:nav.group.overview',
      'tx:nav.group.gateway',
      'tx:nav.group.users',
      'tx:nav.group.security',
      'tx:nav.group.system',
    ])
    expect(navigation[1]?.items.map(item => item.href)).toEqual([
      '/admin/providers',
      '/admin/models',
      '/admin/model-directives',
    ])
    expect(navigation[2]?.items.map(item => item.href)).toEqual([
      '/admin/users',
      '/admin/wallets',
      '/admin/keys',
      '/admin/management-tokens',
    ])
    expect(navigation[3]?.items.map(item => item.href)).toEqual([
      '/admin/ip-security',
      '/admin/chat-pii-redaction',
      '/admin/oauth',
    ])
    expect(navigation[4]?.items.map(item => item.href)).toEqual([
      '/admin/health-monitor',
      '/admin/cache-monitoring',
      '/admin/async-tasks',
      '/admin/announcements',
      '/admin/email',
      '/admin/system',
    ])

    const icons = navigation.flatMap(group => group.items.map(item => item.icon))
    expect(new Set(icons).size).toBe(icons.length)
  })

  it('builds translated breadcrumbs for personal settings and security pages', () => {
    const navigation = buildNavigation({
      canAccessAdmin: true,
      t: translate,
    })

    expect(buildBreadcrumbs({
      route: route('/dashboard/settings'),
      navigation,
      isNavActive: () => false,
      t: translate,
    })).toEqual([
      { label: 'tx:nav.group.account' },
      { label: 'tx:breadcrumb.personalSettings' },
    ])

    expect(buildBreadcrumbs({
      route: route('/admin/chat-pii-redaction'),
      navigation,
      isNavActive: href => href === '/admin/chat-pii-redaction',
      t: translate,
    })).toEqual([
      { label: 'tx:nav.group.security' },
      { label: 'tx:nav.chatPiiRedaction' },
    ])
  })

  it.each<LocationQuery>([{}, { group: 'strategy-a' }, { group: 'new' }])(
    'uses the provider directory breadcrumb for every group %o',
    (query) => {
      const navigation = buildNavigation({ canAccessAdmin: true, t: translate })

      expect(buildBreadcrumbs({
        route: route('/admin/providers', 'ProviderManagement', {}, query),
        navigation,
        isNavActive: href => href === '/admin/providers',
        t: translate,
      })).toEqual([
        { label: 'tx:nav.group.gateway' },
        { label: 'tx:nav.providers' },
      ])
    },
  )

  it('uses the same provider directory breadcrumb for the default group', () => {
    const navigation = buildNavigation({ canAccessAdmin: true, t: translate })

    expect(buildBreadcrumbs({
      route: route('/admin/providers', 'ProviderManagement'),
      navigation,
      isNavActive: href => href === '/admin/providers',
      t: translate,
    })).toEqual([
      { label: 'tx:nav.group.gateway' },
      { label: 'tx:nav.providers' },
    ])
  })
})
