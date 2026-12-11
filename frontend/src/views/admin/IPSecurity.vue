<template>
  <div class="space-y-6 pb-8">
    <div class="grid grid-cols-1 md:grid-cols-2 gap-4">
      <Card
        v-for="stat in statCards"
        :key="stat.key"
      >
        <div class="p-6 flex items-center justify-between">
          <div>
            <p class="text-sm font-medium text-muted-foreground">
              {{ stat.label }}
            </p>
            <h3 class="text-2xl font-bold mt-2">
              {{ stat.value }}
            </h3>
          </div>
          <div
            class="h-12 w-12 rounded-full flex items-center justify-center"
            :class="stat.iconBg"
          >
            <component
              :is="stat.icon"
              class="h-6 w-6"
              :class="stat.iconClass"
            />
          </div>
        </div>
      </Card>
    </div>

    <ResponsiveTableLayout
      :title="t('ui.ipBlacklist')"
      :description="t('ui.manageBlockedIpAddresses')"
      :loading="loadingBlacklist"
      :empty="Boolean(blacklistListError) || blacklistData.items.length === 0"
      breakpoint="sm"
      desktop-class="px-6 pb-6"
      mobile-class="px-6 pb-6 divide-y divide-border/40"
    >
      <template #actions>
        <Button
          variant="ghost"
          size="icon"
          class="h-8 w-8"
          :title="t('ui.addBlacklistEntry')"
          @click="showAddBlacklistDialog = true"
        >
          <Plus class="w-3.5 h-3.5" />
        </Button>
        <RefreshButton
          :loading="loadingBlacklist"
          @click="loadBlacklist"
        />
      </template>

      <template #before-content>
        <div
          v-if="!loadingBlacklist && (!blacklistStats.available || (!blacklistListError && blacklistData.items.length > 0))"
          class="px-6 pt-6 space-y-4"
        >
          <div
            v-if="!blacklistStats.available"
            class="rounded-lg border border-destructive/20 bg-destructive/5 px-4 py-3 text-sm text-muted-foreground flex items-start gap-3"
          >
            <AlertCircle class="mt-0.5 h-4 w-4 shrink-0 text-destructive" />
            <div>
              <p class="font-medium text-foreground">
                {{ t('ui.blacklistStatusIsUnavailableTheListMayBeOutdated') }}
              </p>
              <p class="mt-1 text-xs">
                {{ blacklistStats.error }}
              </p>
            </div>
          </div>
          <div
            v-if="!blacklistListError && blacklistData.items.length > 0"
            class="text-sm text-muted-foreground pb-2"
          >
            {{ t('ui.currently') }} <span class="font-semibold text-foreground">{{ blacklistTotal }}</span> {{ t('ui.ipAddressesAreBlacklisted') }}
          </div>
        </div>
      </template>

      <template #empty>
        <div class="p-6 text-center py-8 text-muted-foreground">
          <template v-if="blacklistListError">
            <AlertCircle class="w-12 h-12 mx-auto mb-2 opacity-50" />
            <p>{{ t('ui.unableToLoadBlacklistList') }}</p>
            <p class="text-xs mt-1">
              {{ blacklistListError }}
            </p>
          </template>
          <template v-else>
            <ShieldX class="w-12 h-12 mx-auto mb-2 opacity-50" />
            <p>{{ t('ui.noBlacklistedIps') }}</p>
          </template>
        </div>
      </template>

      <template #desktop>
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{{ t('ui.ipAddress') }}</TableHead>
              <TableHead>{{ t('ui.reasonf029d9c') }}</TableHead>
              <TableHead>{{ t('ui.timeRemaining') }}</TableHead>
              <TableHead class="text-right">
                {{ t('ui.actionsed31fbb') }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="entry in blacklistData.items"
              :key="entry.ip_address"
            >
              <TableCell class="font-mono text-sm">
                {{ entry.ip_address }}
              </TableCell>
              <TableCell class="max-w-[28rem] truncate">
                {{ entry.reason }}
              </TableCell>
              <TableCell class="whitespace-nowrap">
                {{ formatBlacklistTTL(entry.ttl_seconds) }}
              </TableCell>
              <TableCell class="text-right">
                <Button
                  variant="ghost"
                  size="sm"
                  class="h-8 px-3"
                  @click="handleRemoveIp('blacklist', entry.ip_address)"
                >
                  <Trash2 class="w-4 h-4 mr-1.5" /> {{ t('ui.remove') }}
                </Button>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </template>

      <template #mobile>
        <div
          v-for="entry in blacklistData.items"
          :key="entry.ip_address"
          class="p-4 flex items-start justify-between gap-3"
        >
          <div class="min-w-0 space-y-1">
            <div class="font-mono text-sm break-all">
              {{ entry.ip_address }}
            </div>
            <div class="text-xs text-muted-foreground leading-5 break-words">
              {{ entry.reason }}
            </div>
            <div class="text-xs text-muted-foreground">
              {{ formatBlacklistTTL(entry.ttl_seconds) }}
            </div>
          </div>
          <Button
            variant="ghost"
            size="sm"
            class="h-8 px-3 shrink-0"
            @click="handleRemoveIp('blacklist', entry.ip_address)"
          >
            <Trash2 class="w-4 h-4" />
          </Button>
        </div>
      </template>
    </ResponsiveTableLayout>

    <ResponsiveTableLayout
      :title="t('ui.ipWhitelist')"
      :description="t('ui.manageTrustedIpAddressesCidrSupported')"
      :loading="loadingWhitelist"
      :empty="whitelistData.whitelist.length === 0"
      breakpoint="sm"
      mobile-class="divide-y divide-border/40"
    >
      <template #actions>
        <Button
          variant="ghost"
          size="icon"
          class="h-8 w-8"
          :title="t('ui.addWhitelistEntry')"
          @click="showAddWhitelistDialog = true"
        >
          <Plus class="w-3.5 h-3.5" />
        </Button>
        <RefreshButton
          :loading="loadingWhitelist"
          @click="loadWhitelist"
        />
      </template>

      <template #empty>
        <div class="text-center py-12 text-muted-foreground">
          <ShieldCheck class="w-12 h-12 mx-auto mb-2 opacity-50" />
          <p>{{ t('ui.noWhitelistedIps') }}</p>
        </div>
      </template>

      <template #desktop>
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{{ t('ui.ipAddressCidr') }}</TableHead>
              <TableHead class="text-right">
                {{ t('ui.actionsed31fbb') }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow
              v-for="ip in whitelistData.whitelist"
              :key="ip"
            >
              <TableCell class="font-mono text-sm">
                {{ ip }}
              </TableCell>
              <TableCell class="text-right">
                <Button
                  variant="ghost"
                  size="sm"
                  class="h-8 px-3"
                  @click="handleRemoveIp('whitelist', ip)"
                >
                  <Trash2 class="w-4 h-4 mr-1.5" /> {{ t('ui.remove') }}
                </Button>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </template>

      <template #mobile>
        <div
          v-for="ip in whitelistData.whitelist"
          :key="ip"
          class="p-4 flex items-center justify-between gap-3"
        >
          <span class="font-mono text-sm truncate">{{ ip }}</span>
          <Button
            variant="ghost"
            size="sm"
            class="h-8 px-3 shrink-0"
            @click="handleRemoveIp('whitelist', ip)"
          >
            <Trash2 class="w-4 h-4" />
          </Button>
        </div>
      </template>
    </ResponsiveTableLayout>

    <Dialog v-model:open="showAddBlacklistDialog">
      <DialogContent class="sm:max-w-md !p-0 overflow-hidden">
        <DialogHeader class="!px-4 !py-3">
          <DialogTitle class="!text-base">
            {{ t('ui.blacklistAnIpAddress') }}
          </DialogTitle>
          <DialogDescription class="!mt-1">
            {{ t('ui.blacklistedIpAddressesCannotAccessAnyEndpoint') }}
          </DialogDescription>
        </DialogHeader>
        <div class="space-y-3 px-4 py-4">
          <div class="space-y-1.5">
            <label class="text-sm font-medium">{{ t('ui.ipAddress') }}</label>
            <Input
              v-model="blacklistForm.ip_address"
              :placeholder="t('ui.forExample1921681100')"
              class="font-mono"
            />
          </div>
          <div class="space-y-1.5">
            <label class="text-sm font-medium">{{ t('ui.reasonf029d9c') }}</label>
            <Input
              v-model="blacklistForm.reason"
              :placeholder="t('ui.reasonForBlacklisting')"
              maxlength="200"
            />
          </div>
          <div class="space-y-1.5">
            <label class="text-sm font-medium">{{ t('ui.expirationOptional') }}</label>
            <Input
              v-model.number="blacklistForm.ttl"
              type="number"
              :placeholder="t('ui.durationInSecondsLeaveEmptyForNoExpiration')"
              min="1"
            />
            <p class="text-xs text-muted-foreground">
              {{ t('ui.leaveEmptyForAPermanentBanOrEnterSecondsFor') }}
            </p>
          </div>
        </div>
        <DialogFooter class="!px-4 !py-3">
          <Button
            variant="ghost"
            @click="showAddBlacklistDialog = false"
          >
            {{ t('common.cancel') }}
          </Button>
          <Button
            variant="destructive"
            :disabled="!blacklistForm.ip_address || !blacklistForm.reason"
            @click="handleAddToBlacklist"
          >
            {{ t('ui.addToBlacklist') }}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    <Dialog v-model:open="showAddWhitelistDialog">
      <DialogContent class="sm:max-w-md !p-0 overflow-hidden">
        <DialogHeader class="!px-4 !py-3">
          <DialogTitle class="!text-base">
            {{ t('ui.whitelistAnIpAddress') }}
          </DialogTitle>
          <DialogDescription class="!mt-1">
            {{ t('ui.whitelistedIpAddressesAreExemptFromRateLimits') }}
          </DialogDescription>
        </DialogHeader>
        <div class="space-y-3 px-4 py-4">
          <div class="space-y-1.5">
            <label class="text-sm font-medium">{{ t('ui.ipAddressOrCidr') }}</label>
            <Input
              v-model="whitelistForm.ip_address"
              :placeholder="t('ui.forExample1921681024Or192168')"
              class="font-mono"
            />
            <p class="text-xs text-muted-foreground leading-5">
              {{ t('ui.supportsIndividualIpAddressesAndCidrRanges') }}
            </p>
          </div>
        </div>
        <DialogFooter class="!px-4 !py-3">
          <Button
            variant="ghost"
            @click="showAddWhitelistDialog = false"
          >
            {{ t('common.cancel') }}
          </Button>
          <Button
            :disabled="!whitelistForm.ip_address"
            @click="handleAddToWhitelist"
          >
            {{ t('ui.addToWhitelist') }}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted } from 'vue'
import { Plus, Trash2, ShieldX, ShieldCheck, AlertCircle } from 'lucide-vue-next'
import { useI18n, type MessageKey } from '@/i18n'
import {
  Card,
  Button,
  Input,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
  RefreshButton,
} from '@/components/ui'
import ResponsiveTableLayout from '@/components/common/ResponsiveTableLayout.vue'
import { blacklistApi, whitelistApi, type BlacklistStats, type BlacklistResponse, type WhitelistResponse } from '@/api/security'
import { useToast } from '@/composables/useToast'
import { useConfirm } from '@/composables/useConfirm'
import { parseApiError } from '@/utils/errorParser'

const { t } = useI18n()
const { success, error } = useToast()
const { confirmDanger } = useConfirm()

const loadingBlacklist = ref(false)
const blacklistStats = ref<BlacklistStats>({ available: false, total: 0 })
const blacklistData = ref<BlacklistResponse>({ items: [], total: 0 })
const blacklistListError = ref<string | null>(null)
const showAddBlacklistDialog = ref(false)
const blacklistForm = ref({ ip_address: '', reason: '', ttl: undefined as number | undefined })

const loadingWhitelist = ref(false)
const whitelistData = ref<WhitelistResponse>({ whitelist: [], total: 0 })
const showAddWhitelistDialog = ref(false)
const whitelistForm = ref({ ip_address: '' })

const blacklistTotal = computed(() => blacklistData.value.total || blacklistStats.value.total || 0)

const statCards = computed(() => [
  {
    key: 'blacklist',
    label: t('ui.blacklistedIpCount'),
    value: blacklistTotal.value,
    icon: ShieldX,
    iconBg: 'bg-destructive/10',
    iconClass: 'text-destructive',
  },
  {
    key: 'whitelist',
    label: t('ui.whitelistedIpCount'),
    value: whitelistData.value.total || 0,
    icon: ShieldCheck,
    iconBg: 'bg-primary/10',
    iconClass: 'text-primary',
  },
])

async function loadBlacklist() {
  loadingBlacklist.value = true
  blacklistListError.value = null
  try {
    const [statsResult, listResult] = await Promise.allSettled([
      blacklistApi.getStats(),
      blacklistApi.getList(),
    ])
    blacklistStats.value = statsResult.status === 'fulfilled'
      ? statsResult.value
      : { available: false, total: 0, error: parseApiError(statsResult.reason, t('ui.unableToLoadBlacklistStatistics')) }

    if (listResult.status === 'fulfilled') {
      blacklistData.value = listResult.value
    } else {
      blacklistData.value = { items: [], total: 0 }
      blacklistListError.value = parseApiError(listResult.reason, t('ui.unableToLoadBlacklistList'))
    }
  } catch (err: unknown) {
    error(parseApiError(err, t('ui.unableToLoadBlacklistData')))
  } finally {
    loadingBlacklist.value = false
  }
}

async function loadWhitelist() {
  loadingWhitelist.value = true
  try {
    whitelistData.value = await whitelistApi.getList()
  } catch (err: unknown) {
    error(parseApiError(err, t('ui.unableToLoadWhitelistList')))
  } finally {
    loadingWhitelist.value = false
  }
}

async function handleAddToBlacklist() {
  try {
    await blacklistApi.add({ ...blacklistForm.value })
    success(t('ui.ipValueAddedToBlacklist', { value: blacklistForm.value.ip_address }))
    showAddBlacklistDialog.value = false
    blacklistForm.value = { ip_address: '', reason: '', ttl: undefined }
    await loadBlacklist()
  } catch (err: unknown) {
    error(parseApiError(err, t('ui.unableToAddIpToBlacklist')))
  }
}

async function handleAddToWhitelist() {
  try {
    await whitelistApi.add({ ip_address: whitelistForm.value.ip_address })
    success(t('ui.ipValueAddedToWhitelist', { value: whitelistForm.value.ip_address }))
    showAddWhitelistDialog.value = false
    whitelistForm.value = { ip_address: '' }
    await loadWhitelist()
  } catch (err: unknown) {
    error(parseApiError(err, t('ui.unableToAddIpToWhitelist')))
  }
}

async function handleRemoveIp(kind: 'blacklist' | 'whitelist', ip: string) {
  const isBlack = kind === 'blacklist'
  const label = isBlack ? '黑名单' : '白名单'
  const confirmed = await confirmDanger(`确定要从${label}移除 ${ip} 吗？\n\n此操作无法撤销。`, `移除${label}`)
  if (!confirmed) return

  try {
    if (isBlack) {
      await blacklistApi.remove(ip)
      success(`IP ${ip} 已从黑名单移除`)
      await loadBlacklist()
    } else {
      await whitelistApi.remove(ip)
      success(`IP ${ip} 已从白名单移除`)
      await loadWhitelist()
    }
  } catch (err: unknown) {
    error(parseApiError(
      err,
      isBlack ? t('ui.unableToRemoveTheIpAddressFromTheBlacklist') : t('ui.unableToRemoveTheIpAddressFromTheWhitelist')
    ))
  }
}

function formatBlacklistTTL(ttlSeconds?: number | null) {
  if (ttlSeconds == null) return t('ui.permanent')
  if (ttlSeconds <= 0) return t('ui.aboutToExpire')
  const units: Array<{ seconds: number; key: MessageKey }> = [
    { seconds: 86400, key: 'ui.valueD' },
    { seconds: 3600, key: 'ui.valueH' },
    { seconds: 60, key: 'ui.valueMin' },
  ]
  for (const unit of units) {
    const value = Math.floor(ttlSeconds / unit.seconds)
    if (value > 0) return t(unit.key, { value })
  }
  return t('ui.valueS', { value: ttlSeconds })
}

onMounted(() => {
  void loadBlacklist()
  void loadWhitelist()
})
</script>
