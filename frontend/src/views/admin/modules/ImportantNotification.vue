<template>
  <PageContainer>
    <PageHeader
      :title="t('lite.text82616771')"
      :description="t('lite.text08b4fe6e')"
    />

    <div class="mt-6 space-y-6">
      <CardSection
        :title="t('lite.text12486423')"
        :description="t('lite.text519280e8')"
      >
        <template #actions>
          <Button
            size="sm"
            :disabled="saving"
            @click="saveConfig"
          >
            {{ saving ? t('ui.saving') : t('ui.save') }}
          </Button>
        </template>

        <div class="space-y-6">
          <div class="flex items-center justify-between gap-4">
            <div>
              <Label class="text-sm font-medium"> {{ t('lite.textca088b4b') }} </Label>
              <p class="mt-1 text-xs text-muted-foreground">
                {{ canEnableService ? t('ui.emailDeliveryReady') : t('ui.completeEmailConfigFirst') }}
              </p>
            </div>
            <Switch
              v-model="config.enabled"
              :disabled="!canEnableService"
            />
          </div>

          <div class="border-t border-border/60 pt-5">
            <section class="space-y-4">
              <div class="flex items-center justify-between gap-3">
                <div>
                  <div class="flex items-center gap-2">
                    <Label class="text-sm font-medium"> {{ t('lite.text19d12783') }} </Label>
                    <Badge :variant="emailReady ? 'success' : 'outline'">
                      {{ emailReady ? t('ui.available4d99c97') : t('ui.notReady') }}
                    </Badge>
                  </div>
                  <p class="mt-1 text-xs text-muted-foreground">
                    {{ t('lite.textaf0428f6') }} <RouterLink
                      to="/admin/email"
                      class="text-primary hover:underline"
                    >
                      {{ t('lite.text19d12783') }}
                    </RouterLink> {{ t('lite.text1d40bfbe') }}
                  </p>
                </div>
                <Switch
                  v-model="config.email_enabled"
                  :disabled="!smtpConfigured"
                />
              </div>

              <div>
                <Label
                  for="notification-service-recipients"
                  class="block text-sm font-medium"
                > {{ t('lite.text3e05bf03') }} </Label>
                <Textarea
                  id="notification-service-recipients"
                  v-model="config.email_recipients"
                  rows="4"
                  placeholder="ops@example.com&#10;admin@example.com"
                  class="mt-1"
                />
              </div>
            </section>
          </div>
        </div>
      </CardSection>

      <CardSection
        :title="t('lite.textbef91dd8')"
        :description="t('lite.text0faeeee2')"
      >
        <template #actions>
          <Button
            size="sm"
            variant="outline"
            @click="addItem"
          >
            <Plus class="mr-1.5 h-4 w-4" /> {{ t('lite.textddeae004') }}
          </Button>
        </template>

        <div class="space-y-4">
          <div
            v-for="(item, index) in config.items"
            :key="item.local_id"
            class="rounded-lg border border-border/70 p-4"
          >
            <div class="flex flex-wrap items-start justify-between gap-3">
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-2">
                  <Label class="text-sm font-semibold">
                    {{ item.name || item.key || t('ui.unnamedNotificationItem') }}
                  </Label>
                  <Badge
                    v-if="item.system"
                    variant="outline"
                  >
                    {{ t('lite.text09ceea76') }}
                  </Badge>
                  <Badge :variant="isItemReady(item) ? 'success' : 'outline'">
                    {{ isItemReady(item) ? t('ui.deliverable') : t('ui.notReady') }}
                  </Badge>
                </div>
                <p class="mt-1 truncate text-xs text-muted-foreground">
                  {{ item.key }}
                </p>
              </div>
              <div class="flex items-center gap-2">
                <Switch v-model="item.enabled" />
                <Button
                  v-if="!item.system"
                  size="icon"
                  variant="ghost"
                  @click="removeItem(index)"
                >
                  <Trash2 class="h-4 w-4" />
                </Button>
              </div>
            </div>

            <div class="mt-4 grid gap-4 lg:grid-cols-2">
              <div>
                <Label class="block text-xs font-medium"> {{ t('lite.textf0ef3eb8') }} </Label>
                <Input
                  v-model="item.key"
                  class="mt-1"
                  :disabled="item.system"
                  placeholder="custom_event"
                />
              </div>
              <div>
                <Label class="block text-xs font-medium"> {{ t('lite.text1be7ae4f') }} </Label>
                <Input
                  v-model="item.name"
                  class="mt-1"
                  :placeholder="t('lite.text1bdb954b')"
                />
              </div>
              <div>
                <Label class="block text-xs font-medium"> {{ t('lite.textaf56f98e') }} </Label>
                <Select v-model="item.channel">
                  <SelectTrigger class="mt-1">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="global">
                      {{ t('lite.textdcaf3e57') }}
                    </SelectItem>
                    <SelectItem value="email">
                      {{ t('lite.text1c8e4641') }}
                    </SelectItem>
                  </SelectContent>
                </Select>
              </div>
              <div class="flex items-center justify-between rounded-lg border border-border/70 px-4 py-3">
                <div>
                  <Label class="text-xs font-medium"> {{ t('lite.text10632791') }} </Label>
                  <p class="mt-1 text-xs text-muted-foreground">
                    {{ t('lite.text0673e9fa') }}
                  </p>
                </div>
                <Switch
                  v-model="item.user_email_enabled"
                  :disabled="!smtpConfigured"
                />
              </div>
            </div>

            <div class="mt-4 grid gap-4">
              <div>
                <Label class="block text-xs font-medium"> {{ t('lite.text016b05de') }} </Label>
                <Input
                  v-model="item.title_template"
                  class="mt-1"
                  placeholder="{title}"
                />
              </div>
              <div class="grid gap-4 lg:grid-cols-2">
                <div>
                  <Label class="block text-xs font-medium"> {{ t('lite.text58222ba3') }} </Label>
                  <Textarea
                    v-model="item.markdown_template"
                    rows="5"
                    class="mt-1 font-mono text-sm"
                    placeholder="{body}"
                  />
                </div>
                <div>
                  <Label class="block text-xs font-medium"> {{ t('lite.textf3e5cbd4') }} </Label>
                  <Textarea
                    v-model="item.text_template"
                    rows="5"
                    class="mt-1 font-mono text-sm"
                    placeholder="{text_body}"
                  />
                </div>
              </div>
            </div>
          </div>
        </div>
      </CardSection>

      <CardSection
        :title="t('lite.text76ef8625')"
        :description="t('lite.text23d33711')"
      >
        <div class="grid gap-3 sm:grid-cols-[minmax(0,1fr)_180px_auto]">
          <Select v-model="testItemKey">
            <SelectTrigger>
              <SelectValue :placeholder="t('lite.textf4e5a73c')" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem
                v-for="item in config.items"
                :key="item.local_id"
                :value="item.key"
              >
                {{ item.name || item.key }}
              </SelectItem>
            </SelectContent>
          </Select>
          <Select v-model="testChannel">
            <SelectTrigger>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="global">
                {{ t('lite.textaaa7ac7f') }}
              </SelectItem>
              <SelectItem value="email">
                {{ t('lite.text1c8e4641') }}
              </SelectItem>
            </SelectContent>
          </Select>
          <Button
            variant="outline"
            :disabled="testing || !testItemKey"
            @click="handleTest"
          >
            <Send class="mr-1.5 h-4 w-4" />
            {{ testing ? t('ui.sending') : t('ui.sendTest') }}
          </Button>
        </div>

        <div
          v-if="lastTestResult.length > 0"
          class="mt-4 space-y-2"
        >
          <div
            v-for="item in lastTestResult"
            :key="item.channel"
            class="flex items-center justify-between gap-4 rounded-md border border-border px-3 py-2 text-sm"
          >
            <span>{{ formatChannel(item.channel) }}</span>
            <span :class="item.success ? 'text-green-600 dark:text-green-400' : 'text-destructive'">
              {{ item.message }}
            </span>
          </div>
        </div>
      </CardSection>
    </div>
  </PageContainer>
</template>

<script setup lang="ts">
import { useI18n } from "@/i18n"
const { t } = useI18n()

import { computed, onMounted, ref } from 'vue'
import { RouterLink } from 'vue-router'
import { Plus, Send, Trash2 } from 'lucide-vue-next'
import {
  Badge,
  Button,
  Input,
  Label,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Switch,
  Textarea,
} from '@/components/ui'
import { PageHeader, PageContainer, CardSection } from '@/components/layout'
import { adminApi } from '@/api/admin'
import { useToast } from '@/composables/useToast'
import { parseApiError } from '@/utils/errorParser'
import { log } from '@/utils/logger'

type DeliveryChannel = 'global' | 'email'

interface NotificationItem {
  local_id: string
  key: string
  name: string
  enabled: boolean
  channel: DeliveryChannel
  title_template: string
  markdown_template: string
  text_template: string
  user_email_enabled: boolean
  system: boolean
}

interface NotificationConfig {
  enabled: boolean
  email_enabled: boolean
  email_recipients: string
  default_channel: Exclude<DeliveryChannel, 'global'>
  items: NotificationItem[]
}

const CONFIG_KEYS = {
  enabled: 'module.important_notification.enabled',
  email_enabled: 'module.important_notification.email_enabled',
  email_recipients: 'module.important_notification.email_recipients',
  default_channel: 'module.important_notification.default_channel',
  items: 'module.important_notification.items',
} as const

const DEFAULT_ITEMS: NotificationItem[] = [
  {
    local_id: 'user_balance_low',
    key: 'user_balance_low',
    name: '用户余额不足',
    enabled: true,
    channel: 'email',
    title_template: '余额不足提醒',
    markdown_template: '你的账户余额已低于提醒阈值，请及时处理。',
    text_template: '你的账户余额已低于提醒阈值，请及时处理。',
    user_email_enabled: true,
    system: true,
  },
]

const { success, error } = useToast()

const saving = ref(false)
const testing = ref(false)
const smtpConfigured = ref(false)
const testItemKey = ref('user_balance_low')
const testChannel = ref<DeliveryChannel>('global')
const lastTestResult = ref<Array<{ channel: string; success: boolean; message: string }>>([])

const config = ref<NotificationConfig>({
  enabled: false,
  email_enabled: false,
  email_recipients: '',
  default_channel: 'email',
  items: cloneDefaultItems(),
})

const emailReady = computed(() => {
  return config.value.email_enabled && smtpConfigured.value && config.value.email_recipients.trim() !== ''
})

const canEnableService = computed(() => {
  if (deliveryReady(config.value.default_channel)) return true
  return config.value.items.some(item => item.enabled && isItemReady(item))
})

onMounted(() => {
  loadConfig()
})

async function loadConfig() {
  try {
    const configs = await adminApi.getAllSystemConfigs({ cacheTtlMs: 30_000 })
    const configsByKey = new Map(configs.map(config => [config.key, config]))
    const enabled = configsByKey.get(CONFIG_KEYS.enabled)
    const emailEnabled = configsByKey.get(CONFIG_KEYS.email_enabled)
    const recipients = configsByKey.get(CONFIG_KEYS.email_recipients)
    const defaultChannel = configsByKey.get(CONFIG_KEYS.default_channel)
    const items = configsByKey.get(CONFIG_KEYS.items)
    const smtpHost = configsByKey.get('smtp_host')
    const smtpFromEmail = configsByKey.get('smtp_from_email')

    config.value.enabled = enabled?.value === true
    config.value.email_enabled = emailEnabled?.value === true
    config.value.email_recipients = normalizeRecipients(recipients?.value)
    config.value.default_channel = normalizeDefaultChannel(defaultChannel?.value)
    config.value.items = normalizeItems(items?.value)
    smtpConfigured.value = isNonEmptyString(smtpHost?.value) && isNonEmptyString(smtpFromEmail?.value)
    if (!config.value.items.some(item => item.key === testItemKey.value)) {
      testItemKey.value = config.value.items[0]?.key || ''
    }
  } catch (err) {
    error(parseApiError(err, t('ui.failedToLoadNotificationConfig')))
    log.error('加载通知服务配置失败:', err)
  }
}

async function saveConfig() {
  saving.value = true
  try {
    if (!canEnableService.value) {
      config.value.enabled = false
    }
    await Promise.all([
      adminApi.updateSystemConfig(CONFIG_KEYS.email_enabled, config.value.email_enabled, '通知服务邮件推送开关'),
      adminApi.updateSystemConfig(CONFIG_KEYS.email_recipients, config.value.email_recipients, '通知服务管理员收件人'),
      adminApi.updateSystemConfig(CONFIG_KEYS.default_channel, config.value.default_channel, '通知服务全局推送服务'),
      adminApi.updateSystemConfig(CONFIG_KEYS.items, serializeItems(), '通知服务通知项和模板'),
    ])
    await adminApi.updateSystemConfig(CONFIG_KEYS.enabled, config.value.enabled, '通知服务总开关')
    success(t('ui.notificationConfigSaved'))
  } catch (err) {
    error(parseApiError(err, t('ui.failedToSaveNotificationConfig')))
    log.error('保存通知服务配置失败:', err)
  } finally {
    saving.value = false
  }
}

async function handleTest() {
  testing.value = true
  try {
    const result = await adminApi.testImportantNotification({
      item_key: testItemKey.value,
      channel: testChannel.value === 'global' ? undefined : testChannel.value,
    })
    lastTestResult.value = result.channels || []
    if (result.success) {
      success(result.message || t('ui.testNotificationSent'))
    } else {
      error(result.message || t('ui.failedToSendTestNotification'))
    }
  } catch (err) {
    error(parseApiError(err, t('ui.failedToSendTestNotification')))
    log.error('测试通知服务失败:', err)
  } finally {
    testing.value = false
  }
}

function addItem() {
  const suffix = Date.now().toString(36)
  const key = `custom_${suffix}`
  config.value.items.push({
    local_id: key,
    key,
    name: t('ui.customNotification'),
    enabled: true,
    channel: 'global',
    title_template: '',
    markdown_template: '',
    text_template: '',
    user_email_enabled: false,
    system: false,
  })
  testItemKey.value = key
}

function removeItem(index: number) {
  const [removed] = config.value.items.splice(index, 1)
  if (removed?.key === testItemKey.value) {
    testItemKey.value = config.value.items[0]?.key || ''
  }
}

function isItemReady(item: NotificationItem): boolean {
  if (!item.enabled) return false
  return deliveryReady(resolveItemChannel(item))
}

function deliveryReady(channel: Exclude<DeliveryChannel, 'global'>): boolean {
  return channel === 'email' && emailReady.value
}

function resolveItemChannel(item: NotificationItem): Exclude<DeliveryChannel, 'global'> {
  return item.channel === 'global' ? config.value.default_channel : item.channel
}

function serializeItems() {
  return config.value.items.map(item => ({
    key: normalizeItemKey(item.key),
    name: item.name.trim() || normalizeItemKey(item.key),
    enabled: item.enabled,
    channel: item.channel,
    title_template: item.title_template.trim(),
    markdown_template: item.markdown_template.trim(),
    text_template: item.text_template.trim(),
    user_email_enabled: item.user_email_enabled,
    system: item.system,
  }))
}

function normalizeItems(value: unknown): NotificationItem[] {
  if (!Array.isArray(value)) return cloneDefaultItems()
  const items = value
    .map((item, index) => normalizeItem(item, index))
    .filter((item): item is NotificationItem => item !== null)
  return items.length > 0 ? items : cloneDefaultItems()
}

function normalizeItem(value: unknown, index: number): NotificationItem | null {
  if (!value || typeof value !== 'object') return null
  const raw = value as Record<string, unknown>
  const key = normalizeItemKey(raw.key)
  if (!key) return null
  return {
    local_id: `${key}_${index}`,
    key,
    name: typeof raw.name === 'string' && raw.name.trim() ? raw.name.trim() : key,
    enabled: raw.enabled !== false,
    channel: normalizeItemChannel(raw.channel),
    title_template: typeof raw.title_template === 'string' ? raw.title_template : '',
    markdown_template: typeof raw.markdown_template === 'string' ? raw.markdown_template : '',
    text_template: typeof raw.text_template === 'string' ? raw.text_template : '',
    user_email_enabled: raw.user_email_enabled === true,
    system: raw.system === true,
  }
}

function normalizeItemKey(value: unknown): string {
  if (typeof value !== 'string') return ''
  return value.trim().replace(/[^A-Za-z0-9_.:-]/g, '_').slice(0, 64)
}

function normalizeItemChannel(value: unknown): DeliveryChannel {
  if (value === 'email') return value
  return 'global'
}

function normalizeDefaultChannel(value: unknown): Exclude<DeliveryChannel, 'global'> {
  return value === 'email' ? value : 'email'
}

function cloneDefaultItems(): NotificationItem[] {
  return DEFAULT_ITEMS.map(item => ({ ...item }))
}

function isNonEmptyString(value: unknown): boolean {
  return typeof value === 'string' && value.trim() !== ''
}

function normalizeRecipients(value: unknown): string {
  if (Array.isArray(value)) {
    return value
      .map(item => String(item).trim())
      .filter(Boolean)
      .join('\n')
  }
  return typeof value === 'string' ? value : ''
}

function formatChannel(channel: string): string {
  if (channel === 'email') return t('ui.notificationChannelEmail')
  if (channel === 'user_email') return t('ui.notificationChannelUserEmail')
  if (channel === 'module') return t('ui.notificationChannelModule')
  if (channel === 'item') return t('ui.notificationChannelItem')
  if (channel === 'none') return t('ui.notificationChannelNone')
  return channel
}
</script>
