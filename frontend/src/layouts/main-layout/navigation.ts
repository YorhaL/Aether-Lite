import type { RouteLocationNormalizedLoaded } from 'vue-router'
import {
  Activity,
  BarChart3,
  Box,
  Cog,
  Coins,
  Database,
  Fingerprint,
  FolderTree,
  HeartPulse,
  Home,
  Key,
  KeyRound,
  Layers,
  Mail,
  Megaphone,
  ScrollText,
  Shield,
  ShieldCheck,
  SlidersHorizontal,
  Users,
  Wallet,
  Zap,
} from 'lucide-vue-next'
import type { NavigationGroup } from '@/components/layout/SidebarNav.vue'
import type { MessageKey } from '@/i18n'

type Translate = (key: MessageKey) => string

export interface BreadcrumbItem {
  label: string
  href?: string
}

export function buildNavigation(options: {
  canAccessAdmin: boolean
  t?: Translate
}): NavigationGroup[] {
  const { canAccessAdmin } = options
  const t = options.t ?? ((key: MessageKey) => key)

  if (!canAccessAdmin) {
    return [
      {
        title: t('nav.group.overview'),
        items: [
          { name: t('nav.dashboard'), href: '/dashboard', icon: Home },
          { name: t('nav.healthMonitor'), href: '/dashboard/endpoint-status', icon: HeartPulse },
        ]
      },
      {
        title: t('nav.group.resources'),
        items: [
          { name: t('nav.modelCatalog'), href: '/dashboard/models', icon: Box },
          { name: t('nav.apiKeys'), href: '/dashboard/api-keys', icon: Key },
          { name: t('nav.managementTokens'), href: '/dashboard/management-tokens', icon: KeyRound },
        ]
      },
      {
        title: t('nav.group.account'),
        items: [
          { name: t('nav.walletCenter'), href: '/dashboard/wallet', icon: Wallet },
          { name: t('nav.usageStats'), href: '/dashboard/usage', icon: BarChart3 },
        ]
      }
    ]
  }

  return [
    {
      title: t('nav.group.overview'),
      items: [
        { name: t('nav.dashboard'), href: '/admin/dashboard', icon: Home },
        { name: t('nav.usageRecords'), href: '/admin/usage', icon: ScrollText },
        { name: t('nav.operations'), href: '/admin/operations', icon: Activity },
        { name: t('nav.userStats'), href: '/admin/user-stats', icon: BarChart3 },
        { name: t('nav.costAnalysis'), href: '/admin/cost-analysis', icon: Coins },
      ]
    },
    {
      title: t('nav.group.gateway'),
      items: [
        { name: t('nav.providers'), href: '/admin/providers', icon: FolderTree },
        { name: t('nav.modelManagement'), href: '/admin/models', icon: Layers },
        { name: t('nav.modelDirectives'), href: '/admin/model-directives', icon: SlidersHorizontal },
      ]
    },
    {
      title: t('nav.group.users'),
      items: [
        { name: t('nav.userManagement'), href: '/admin/users', icon: Users },
        { name: t('nav.walletManagement'), href: '/admin/wallets', icon: Wallet },
        { name: t('nav.standaloneKeys'), href: '/admin/keys', icon: Key },
        { name: t('nav.managementTokens'), href: '/admin/management-tokens', icon: KeyRound },
      ]
    },
    {
      title: t('nav.group.security'),
      items: [
        { name: t('nav.ipSecurity'), href: '/admin/ip-security', icon: Shield },
        { name: t('nav.chatPiiRedaction'), href: '/admin/chat-pii-redaction', icon: ShieldCheck },
        { name: t('nav.oauth'), href: '/admin/oauth', icon: Fingerprint },
      ]
    },
    {
      title: t('nav.group.system'),
      items: [
        { name: t('nav.healthMonitor'), href: '/admin/health-monitor', icon: HeartPulse },
        { name: t('nav.cacheMonitoring'), href: '/admin/cache-monitoring', icon: Database },
        { name: t('nav.asyncTasks'), href: '/admin/async-tasks', icon: Zap },
        { name: t('nav.announcements'), href: '/admin/announcements', icon: Megaphone },
        { name: t('nav.emailSettings'), href: '/admin/email', icon: Mail },
        { name: t('nav.systemSettings'), href: '/admin/system', icon: Cog },
      ]
    }
  ]
}

export function buildBreadcrumbs(options: {
  route: RouteLocationNormalizedLoaded
  navigation: NavigationGroup[]
  isNavActive: (href: string) => boolean
  t?: Translate
}): BreadcrumbItem[] {
  const { route, navigation, isNavActive } = options
  const t = options.t ?? ((key: MessageKey) => key)

  if (route.path === '/dashboard/settings') {
    return [
      { label: t('nav.group.account') },
      { label: t('breadcrumb.personalSettings') }
    ]
  }

  for (const group of navigation) {
    const activeItem = group.items.find(item => isNavActive(item.href))
    if (activeItem) {
      return [
        { label: group.title || '' },
        { label: activeItem.name }
      ]
    }
  }

  return [{ label: t('nav.dashboard') }]
}
