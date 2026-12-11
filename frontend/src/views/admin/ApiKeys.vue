<template>
  <div class="space-y-6 pb-8">
    <ResponsiveTableLayout
      :title="t('ui.standaloneBalanceApiKeys')"
      :loading="loading"
      :empty="filteredApiKeys.length === 0 && !hasActiveFilters"
      breakpoint="xl"
      desktop-class="overflow-x-auto scrollbar-thin"
      mobile-class="bg-muted/[0.14] p-3 sm:p-4 space-y-3.5"
    >
      <template #actions>
        <div class="relative">
          <Search class="absolute left-2.5 top-1/2 -translate-y-1/2 h-3.5 w-3.5 text-muted-foreground z-10 pointer-events-none" />
          <Input
            v-model="searchQuery"
            type="text"
            :placeholder="t('ui.searchc304ad3')"
            class="h-8 w-28 sm:w-40 pl-8 pr-2 text-xs"
          />
        </div>

        <div class="hidden sm:block xl:hidden h-4 w-px bg-border" />

        <div class="xl:hidden">
          <Select v-model="filterStatus">
            <SelectTrigger class="w-20 sm:w-28 h-8 text-xs border-border/60">
              <SelectValue :placeholder="t('ui.allStatuses')" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem
                v-for="status in statusFilters"
                :key="status.value"
                :value="status.value"
              >
                {{ status.label }}
              </SelectItem>
            </SelectContent>
          </Select>
        </div>

        <div class="xl:hidden">
          <Select v-model="filterBalance">
            <SelectTrigger class="w-20 sm:w-28 h-8 text-xs border-border/60">
              <SelectValue :placeholder="t('ui.allTypes')" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem
                v-for="balance in balanceFilters"
                :key="balance.value"
                :value="balance.value"
              >
                {{ balance.label }}
              </SelectItem>
            </SelectContent>
          </Select>
        </div>

        <div class="hidden sm:block h-4 w-px bg-border" />

        <Button
          variant="ghost"
          size="icon"
          class="h-8 w-8"
          :title="t('ui.createStandaloneKey')"
          @click="openCreateDialog"
        >
          <Plus class="w-3.5 h-3.5" />
        </Button>

        <RefreshButton
          :loading="loading"
          @click="refreshApiKeys"
        />
      </template>

      <template #loading>
        <LoadingState
          :message="t('common.loading')"
          size="lg"
        />
      </template>

      <template #empty>
        <div class="py-12">
          <EmptyState
            :type="hasActiveFilters ? 'filter' : 'empty'"
            :icon="hasActiveFilters ? undefined : Key"
            :title="hasActiveFilters ? t('ui.noMatchingKeys7d94d1b') : t('ui.noStandaloneBalanceKeys')"
            :description="hasActiveFilters ? t('ui.tryAdjustingFilters') : t('ui.createAStandaloneBalanceKeyToGetStarted')"
            :action-text="hasActiveFilters ? '清除筛选' : undefined"
            action-variant="outline"
            action-size="sm"
            size="sm"
            @action="clearFilters"
          />
        </div>
      </template>

      <template #desktop>
        <Table class="min-w-[980px]">
          <TableHeader>
            <TableRow class="border-b border-border/60 hover:bg-transparent">
              <TableHead class="min-w-[180px]">
                {{ t('ui.keyDetails') }}
              </TableHead>
              <SortableTableHead
                class="min-w-[138px]"
                column-key="balance"
                :sortable="false"
                :filter-active="filterBalance !== 'all'"
                :filter-title="t('ui.filterBalanceType')"
                filter-content-class="w-40 p-1 rounded-2xl border-border bg-card text-foreground shadow-2xl backdrop-blur-xl"
              >
                {{ t('ui.wallet') }}
                <template #filter="{ close }">
                  <TableFilterMenu
                    v-model="filterBalance"
                    :options="balanceFilters"
                    @select="close"
                  />
                </template>
              </SortableTableHead>
              <TableHead class="min-w-[165px]">
                {{ t('ui.usageLimits') }}
              </TableHead>
              <TableHead class="min-w-[122px]">
                {{ t('ui.createdAt') }}
              </TableHead>
              <TableHead class="min-w-[88px]">
                {{ t('ui.validity') }}
              </TableHead>
              <TableHead class="min-w-[122px]">
                {{ t('ui.lastUsed39a9046') }}
              </TableHead>
              <SortableTableHead
                class="min-w-[74px]"
                column-key="status"
                :sortable="false"
                :filter-active="filterStatus !== 'all'"
                :filter-title="t('ui.filterStatus')"
                filter-content-class="w-40 p-1 rounded-2xl border-border bg-card text-foreground shadow-2xl backdrop-blur-xl"
              >
                {{ t('ui.status6320b4a') }}
                <template #filter="{ close }">
                  <TableFilterMenu
                    v-model="filterStatus"
                    :options="statusFilters"
                    @select="close"
                  />
                </template>
              </SortableTableHead>
              <TableHead class="min-w-[156px] text-center">
                {{ t('ui.actionsed31fbb') }}
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            <TableRow v-if="filteredApiKeys.length === 0">
              <TableCell
                :colspan="8"
                class="py-12"
              >
                <EmptyState
                  type="filter"
                  :title="t('ui.noMatchingKeys7d94d1b')"
                  :description="t('ui.tryAdjustingFilters')"
                  action-text="清除筛选"
                  action-variant="outline"
                  action-size="sm"
                  size="sm"
                  @action="clearFilters"
                />
              </TableCell>
            </TableRow>
            <TableRow
              v-for="apiKey in filteredApiKeys"
              :key="apiKey.id"
              class="border-b border-border/40 hover:bg-muted/30 transition-colors"
            >
              <TableCell class="py-3.5">
                <div class="max-w-[210px] space-y-1">
                  <div
                    class="text-sm font-medium text-foreground truncate"
                    :title="apiKey.name || t('ui.untitledKey')"
                  >
                    {{ apiKey.name || t('ui.untitledKey') }}
                  </div>
                  <div class="flex items-center gap-1.5">
                    <code class="text-xs font-mono text-muted-foreground whitespace-nowrap">
                      {{ apiKey.key_display || '****' }}
                    </code>
                    <Button
                      variant="ghost"
                      size="icon"
                      class="h-6 w-6 shrink-0"
                      :title="t('ui.copyFullKey')"
                      @click="copyKeyPrefix(apiKey)"
                    >
                      <Copy class="h-3 w-3" />
                    </Button>
                  </div>
                </div>
              </TableCell>
              <TableCell class="py-3.5">
                <div class="space-y-1.5 whitespace-nowrap">
                  <div class="flex items-center gap-1.5 text-[11px] text-muted-foreground">
                    <span class="w-11 shrink-0">{{ t('ui.balance17f82df') }}</span>
                    <Badge
                      v-if="isApiKeyUnlimited(apiKey)"
                      variant="secondary"
                      class="h-5 px-1.5 py-0 text-[10px] font-medium"
                    >
                      {{ t('ui.unlimitedQuota') }}
                    </Badge>
                    <span
                      v-else
                      class="text-xs font-semibold tabular-nums"
                      :class="isNegativeWalletAmount(getApiKeyWalletTotalBalance(apiKey)) ? 'text-rose-600 dark:text-rose-400' : 'text-foreground'"
                    >
                      {{ formatWalletAmount(getApiKeyWalletTotalBalance(apiKey), '-') }}
                    </span>
                  </div>
                  <div class="flex items-center gap-1.5 text-[11px] text-muted-foreground">
                    <span class="w-11 shrink-0">{{ t('ui.consumed7e0201d') }}</span>
                    <span class="text-xs font-medium tabular-nums text-foreground">${{ getApiKeyWalletConsumed(apiKey).toFixed(2) }}</span>
                  </div>
                </div>
              </TableCell>
              <TableCell class="py-3.5">
                <div class="space-y-1 text-xs whitespace-nowrap tabular-nums">
                  <div class="flex items-center gap-1.5 text-muted-foreground">
                    <span class="w-12 shrink-0">{{ t('ui.requests82c54b3') }}</span>
                    <span class="font-medium text-foreground">{{ (apiKey.total_requests || 0).toLocaleString() }}</span>
                  </div>
                  <div class="flex items-center gap-1.5 text-muted-foreground">
                    <span class="w-12 shrink-0">Tokens:</span>
                    <span class="font-medium text-foreground">{{ formatApiKeyTotalTokens(apiKey) }}</span>
                  </div>
                  <div class="flex items-center gap-1.5 text-muted-foreground">
                    <span class="w-12 shrink-0">{{ t('ui.rateLimit') }}</span>
                    <Badge
                      v-if="isRateLimitInherited(apiKey.rate_limit) || isRateLimitUnlimited(apiKey.rate_limit)"
                      variant="secondary"
                      class="h-5 px-1.5 py-0 text-[10px] font-medium"
                    >
                      {{ formatRateLimitInheritable(apiKey.rate_limit) }}
                    </Badge>
                    <span
                      v-else
                      class="font-medium text-foreground"
                    >{{ formatRateLimitInheritable(apiKey.rate_limit) }}</span>
                  </div>
                  <div class="flex items-center gap-1.5 text-muted-foreground">
                    <span class="w-12 shrink-0">{{ t('ui.concurrencye213a23') }}</span>
                    <Badge
                      v-if="isConcurrentLimitDefaultOrUnlimited(apiKey.concurrent_limit)"
                      variant="secondary"
                      class="h-5 px-1.5 py-0 text-[10px] font-medium"
                    >
                      {{ formatConcurrentLimitInheritable(apiKey.concurrent_limit) }}
                    </Badge>
                    <span
                      v-else
                      class="font-medium text-foreground"
                    >{{ formatConcurrentLimitInheritable(apiKey.concurrent_limit) }}</span>
                  </div>
                </div>
              </TableCell>
              <TableCell class="py-3.5 whitespace-nowrap tabular-nums text-xs text-foreground">
                {{ formatDateTime(apiKey.created_at) }}
              </TableCell>
              <TableCell class="py-3.5 whitespace-nowrap tabular-nums text-xs">
                <div
                  v-if="apiKey.expires_at"
                  class="space-y-0.5"
                >
                  <div class="text-foreground">
                    {{ formatDateTime(apiKey.expires_at) }}
                  </div>
                  <div class="text-muted-foreground">
                    {{ getRelativeTime(apiKey.expires_at) }}
                  </div>
                </div>
                <div
                  v-else
                  class="text-muted-foreground"
                >
                  {{ t('ui.neverExpires') }}
                </div>
              </TableCell>
              <TableCell class="py-3.5 whitespace-nowrap tabular-nums text-xs">
                <span
                  v-if="apiKey.last_used_at"
                  class="text-foreground"
                >{{ formatDateTime(apiKey.last_used_at) }}</span>
                <span
                  v-else
                  class="text-muted-foreground"
                >{{ t('ui.noRecords') }}</span>
              </TableCell>
              <TableCell class="py-3.5">
                <div class="flex flex-col items-start gap-1.5">
                  <Badge
                    :variant="apiKey.is_active ? 'success' : 'destructive'"
                    class="h-5 px-1.5 py-0 text-[10px] font-medium"
                  >
                    {{ apiKey.is_active ? t('ui.activee85e590') : t('ui.disable') }}
                  </Badge>
                  <Badge
                    v-if="getApiKeyWallet(apiKey.id)"
                    :variant="walletStatusBadge(getApiKeyWalletStatus(apiKey.id))"
                    class="h-5 px-1.5 py-0 text-[10px] font-medium"
                  >
                    {{ walletStatusLabel(getApiKeyWalletStatus(apiKey.id)) }}
                  </Badge>
                </div>
              </TableCell>
              <TableCell class="py-3.5">
                <KeyActionButtons
                  class="justify-center"
                  compact
                  muted-tone
                  :is-active="apiKey.is_active"
                  show-install
                  show-wallet
                  @install="openInstallDialog(apiKey)"
                  @edit="editApiKey(apiKey)"
                  @wallet="openAddBalanceDialog(apiKey)"
                  @toggle="toggleApiKey(apiKey)"
                  @delete="deleteApiKey(apiKey)"
                />
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </template>

      <template #mobile>
        <div
          v-if="filteredApiKeys.length === 0"
          class="py-8"
        >
          <EmptyState
            type="filter"
            :title="t('ui.noMatchingKeys7d94d1b')"
            :description="t('ui.tryAdjustingFilters')"
            action-text="清除筛选"
            action-variant="outline"
            action-size="sm"
            size="sm"
            @action="clearFilters"
          />
        </div>
        <div
          v-for="apiKey in filteredApiKeys"
          :key="apiKey.id"
          class="rounded-lg border border-border/60 bg-card p-3 space-y-3"
        >
          <div class="min-w-0 space-y-2">
            <div class="flex items-center gap-2">
              <code class="inline-flex max-w-[190px] sm:max-w-[240px] truncate rounded-lg bg-muted px-3 py-1.5 text-[11px] font-mono font-semibold text-foreground/90">
                {{ apiKey.key_display || '****' }}
              </code>
              <Button
                variant="ghost"
                size="icon"
                class="h-7 w-7 flex-shrink-0 hover:bg-muted"
                :title="t('ui.copyFullKey')"
                @click="copyKeyPrefix(apiKey)"
              >
                <Copy class="h-3.5 w-3.5" />
              </Button>
            </div>
            <div
              class="truncate text-sm font-medium text-foreground"
              :class="{ 'text-muted-foreground': !apiKey.name }"
              :title="apiKey.name || t('ui.untitledKey')"
            >
              {{ apiKey.name || t('ui.untitledKey') }}
            </div>
          </div>

          <div class="flex flex-wrap items-center gap-1.5">
            <Badge
              :variant="apiKey.is_active ? 'success' : 'destructive'"
              class="h-5 px-1.5 py-0 text-[10px] font-medium"
            >
              {{ apiKey.is_active ? t('ui.activee85e590') : t('ui.disable') }}
            </Badge>
            <Badge
              v-if="getApiKeyWallet(apiKey.id)"
              :variant="walletStatusBadge(getApiKeyWalletStatus(apiKey.id))"
              class="h-5 px-1.5 py-0 text-[10px] font-medium"
            >
              {{ walletStatusLabel(getApiKeyWalletStatus(apiKey.id)) }}
            </Badge>
            <Badge
              variant="secondary"
              class="h-5 px-1.5 py-0 text-[10px] font-medium"
            >
              {{ formatRateLimitInheritable(apiKey.rate_limit) }}
            </Badge>
            <Badge
              variant="secondary"
              class="h-5 px-1.5 py-0 text-[10px] font-medium"
            >
              {{ formatConcurrentLimitInheritable(apiKey.concurrent_limit) }}
            </Badge>
            <Badge
              v-if="apiKey.auto_delete_on_expiry"
              variant="secondary"
              class="h-5 px-1.5 py-0 text-[10px] font-medium"
            >
              {{ t('ui.deleteAutomaticallyOnExpiration') }}
            </Badge>
          </div>

          <div class="rounded-lg border border-border/60 bg-muted/30 p-3 flex items-start justify-between gap-3">
            <div class="space-y-1">
              <p class="text-[11px] text-muted-foreground">
                {{ t('ui.balance17f82df') }}
              </p>
              <Badge
                v-if="isApiKeyUnlimited(apiKey)"
                variant="secondary"
                class="h-5 px-1.5 py-0 text-[10px] font-medium"
              >
                {{ t('ui.unlimitedQuota') }}
              </Badge>
              <p
                v-else
                class="text-sm font-medium tabular-nums leading-none"
                :class="isNegativeWalletAmount(getApiKeyWalletTotalBalance(apiKey)) ? 'text-rose-600' : 'text-foreground'"
              >
                {{ formatWalletAmount(getApiKeyWalletTotalBalance(apiKey), '-') }}
              </p>
            </div>
            <div class="text-right">
              <p class="text-[11px] text-muted-foreground">
                {{ t('ui.consumed7e0201d') }}
              </p>
              <p class="text-sm font-medium tabular-nums text-foreground">
                ${{ getApiKeyWalletConsumed(apiKey).toFixed(2) }}
              </p>
            </div>
          </div>

          <div class="grid grid-cols-2 gap-2.5 text-xs">
            <div class="rounded-lg border border-border/50 bg-background/70 p-2.5">
              <div class="mb-1 text-muted-foreground">
                {{ t('ui.requestCount') }}
              </div>
              <div class="font-medium text-foreground">
                {{ (apiKey.total_requests || 0).toLocaleString() }}
              </div>
            </div>
            <div class="rounded-lg border border-border/50 bg-background/70 p-2.5">
              <div class="mb-1 text-muted-foreground">
                Tokens
              </div>
              <div class="font-medium text-foreground">
                {{ formatApiKeyTotalTokens(apiKey) }}
              </div>
            </div>
            <div class="col-span-2 rounded-lg border border-border/50 bg-background/70 p-2.5">
              <div class="mb-1 text-muted-foreground">
                {{ t('ui.validity') }}
              </div>
              <div class="font-medium text-foreground">
                {{ apiKey.expires_at ? formatDateTime(apiKey.expires_at) : t('ui.neverExpires') }}
              </div>
              <div
                v-if="apiKey.expires_at"
                class="text-[11px] text-muted-foreground"
              >
                {{ getRelativeTime(apiKey.expires_at) }}
              </div>
            </div>
          </div>

          <div class="rounded-lg bg-muted/35 p-2.5 text-[11px] text-muted-foreground space-y-1">
            <div class="flex items-center justify-between gap-2">
              <span>{{ t('ui.create') }}</span>
              <span class="font-medium text-foreground">{{ formatDateTime(apiKey.created_at) }}</span>
            </div>
            <div class="flex items-center justify-between gap-2">
              <span>{{ t('ui.lastUsed39a9046') }}</span>
              <span
                v-if="apiKey.last_used_at"
                class="font-medium text-foreground"
              >{{ formatDateTime(apiKey.last_used_at) }}</span>
              <span v-else>{{ t('ui.noRecords') }}</span>
            </div>
            <div
              v-if="apiKey.expires_at"
              class="flex items-center justify-between gap-2"
            >
              <span>{{ t('ui.afterExpiration') }}</span>
              <span>{{ apiKey.auto_delete_on_expiry ? t('ui.deleteAutomatically') : t('ui.disableOnly') }}</span>
            </div>
          </div>

          <KeyActionButtons
            layout="grid"
            :is-active="apiKey.is_active"
            show-install
            show-wallet
            @install="openInstallDialog(apiKey)"
            @edit="editApiKey(apiKey)"
            @wallet="openAddBalanceDialog(apiKey)"
            @toggle="toggleApiKey(apiKey)"
            @delete="deleteApiKey(apiKey)"
          />
        </div>
      </template>

      <template #pagination>
        <Pagination
          v-if="!loading && apiKeys.length > 0"
          :current="currentPage"
          :total="total"
          :page-size="limit"
          :show-page-size-selector="false"
          @update:current="handlePageChange"
        />
      </template>
    </ResponsiveTableLayout>

    <StandaloneKeyFormDialog
      ref="keyFormDialogRef"
      :open="showKeyFormDialog"
      :api-key="editingKeyData"
      @close="closeKeyFormDialog"
      @submit="handleKeyFormSubmit"
    />

    <CreatedSecretDialog
      v-model="showNewKeyDialog"
      :title="t('ui.createdSuccessfully')"
      :description="t('ui.keepItSafeAndDoNotShareIt')"
      label="API Key"
      :secret-value="newKeyValue"
      :confirm-text="t('ui.confirmfac2a67')"
      @confirm="closeNewKeyDialog"
    />

    <ApiKeyInstallDialog
      v-model:open="showInstallDialog"
      :api-key="selectedInstallApiKey"
      :create-session="adminApi.createApiKeyInstallSession"
    />

    <WalletOpsDrawer
      :open="showWalletActionDrawer"
      :wallet="walletActionTarget?.wallet || null"
      :owner-name="walletActionTarget?.apiKey.name || walletActionTarget?.apiKey.key_display || '未命名 Key'"
      :owner-subtitle="walletActionTarget?.apiKey.key_display || walletActionTarget?.apiKey.username || ''"
      context-label="独立密钥钱包"
      @close="closeWalletActionDrawer"
      @changed="handleWalletDrawerChanged"
    />
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted } from 'vue'
import { useI18n } from '@/i18n'
import { useToast } from '@/composables/useToast'
import { useConfirm } from '@/composables/useConfirm'
import { useClipboard } from '@/composables/useClipboard'
import { adminApi, type AdminApiKey, type CreateStandaloneApiKeyRequest } from '@/api/admin'
import type { AdminWallet } from '@/api/admin-wallets'
import { walletStatusBadge, walletStatusLabel } from '@/features/wallet/utils/walletDisplay'
import WalletOpsDrawer from '@/features/wallet/components/WalletOpsDrawer.vue'
import { EmptyState, LoadingState } from '@/components/common'
import ResponsiveTableLayout from '@/components/common/ResponsiveTableLayout.vue'
import {
  Button,
  Badge,
  Input,
  Table,
  TableHeader,
  TableBody,
  TableRow,
  TableHead,
  SortableTableHead,
  TableFilterMenu,
  TableCell,
  Pagination,
  RefreshButton,
  Select,
  SelectTrigger,
  SelectValue,
  SelectContent,
  SelectItem,
} from '@/components/ui'
import { Plus, Key, Copy, Search } from 'lucide-vue-next'
import StandaloneKeyFormDialog, { type StandaloneKeyFormData } from '@/features/api-keys/components/StandaloneKeyFormDialog.vue'
import ApiKeyInstallDialog from '@/features/api-keys/components/ApiKeyInstallDialog.vue'
import CreatedSecretDialog from '@/features/api-keys/components/CreatedSecretDialog.vue'
import KeyActionButtons from '@/features/api-keys/components/KeyActionButtons.vue'
import { parseApiError } from '@/utils/errorParser'
import { formatTokens, formatRateLimitInheritable, isRateLimitInherited, isRateLimitUnlimited, formatDateTime } from '@/utils/format'
import { log } from '@/utils/logger'

const { t } = useI18n()
const { success, error } = useToast()
const { confirmDanger } = useConfirm()
const { copyToClipboard } = useClipboard()

const apiKeys = ref<AdminApiKey[]>([])
const apiKeyWalletMap = ref<Record<string, AdminWallet>>({})
const loading = ref(false)
const total = ref(0)
const currentPage = ref(1)
const limit = ref(100)
const showNewKeyDialog = ref(false)
const showInstallDialog = ref(false)
const newKeyValue = ref('')
const selectedInstallApiKey = ref<AdminApiKey | null>(null)

const showKeyFormDialog = ref(false)
const editingKeyData = ref<StandaloneKeyFormData | null>(null)
const keyFormDialogRef = ref<InstanceType<typeof StandaloneKeyFormDialog>>()

const searchQuery = ref('')
const filterStatus = ref<'all' | 'active' | 'inactive'>('all')
const filterBalance = ref<'all' | 'limited' | 'unlimited'>('all')

const statusFilters = [
  { value: 'all' as const, get label() { return t('ui.allStatuses') } },
  { value: 'active' as const, get label() { return t('ui.activee85e590') } },
  { value: 'inactive' as const, get label() { return t('ui.disable') } },
]
const balanceFilters = [
  { value: 'all' as const, get label() { return t('ui.allTypes') } },
  { value: 'limited' as const, get label() { return t('ui.quota') } },
  { value: 'unlimited' as const, get label() { return t('ui.unlimited8651f50') } },
]

const hasActiveFilters = computed(() =>
  searchQuery.value !== '' || filterStatus.value !== 'all' || filterBalance.value !== 'all'
)
const skip = computed(() => (currentPage.value - 1) * limit.value)

function clearFilters() {
  searchQuery.value = ''
  filterStatus.value = 'all'
  filterBalance.value = 'all'
}

const filteredApiKeys = computed(() => {
  const keywords = searchQuery.value.toLowerCase().split(/\s+/).filter(Boolean)
  return apiKeys.value.filter((key) => {
    if (keywords.length > 0) {
      const searchable = `${key.name || ''} ${key.key_display || ''} ${key.username || ''} ${key.user_email || ''}`.toLowerCase()
      if (!keywords.every(kw => searchable.includes(kw))) return false
    }
    if (filterStatus.value === 'active' && !key.is_active) return false
    if (filterStatus.value === 'inactive' && key.is_active) return false
    if (filterBalance.value === 'limited' && isApiKeyUnlimited(key)) return false
    if (filterBalance.value === 'unlimited' && !isApiKeyUnlimited(key)) return false
    return true
  })
})

const showWalletActionDrawer = ref(false)
const walletActionTarget = ref<{ apiKey: AdminApiKey; wallet: AdminWallet } | null>(null)

onMounted(refreshApiKeys)

function buildApiKeyWalletMap(items: AdminApiKey[]): Record<string, AdminWallet> {
  const map: Record<string, AdminWallet> = {}
  for (const apiKey of items) {
    if (!apiKey.wallet?.id) continue
    map[apiKey.id] = {
      ...apiKey.wallet,
      id: apiKey.wallet.id,
      user_id: null,
      api_key_id: apiKey.id,
      owner_type: 'api_key',
      owner_name: apiKey.name || apiKey.key_display || null,
      created_at: apiKey.created_at || apiKey.wallet.updated_at || '',
      updated_at: apiKey.wallet.updated_at || apiKey.created_at || '',
    }
  }
  return map
}

async function refreshApiKeys() {
  loading.value = true
  try {
    const response = await adminApi.getAllApiKeys({ skip: skip.value, limit: limit.value })
    const standaloneKeys = response.api_keys.filter(key => key.is_standalone === true)
    if (standaloneKeys.length !== response.api_keys.length) {
      log.warn('独立 Key 页面收到了非 standalone 记录，已在前端过滤', {
        received: response.api_keys.length,
        kept: standaloneKeys.length,
      })
    }
    apiKeys.value = standaloneKeys
    total.value = response.total
    apiKeyWalletMap.value = buildApiKeyWalletMap(standaloneKeys)
  } catch (err: unknown) {
    log.error('加载独立Keys失败:', err)
    error(parseApiError(err, t('ui.failedToLoadStandaloneKeys')))
  } finally {
    loading.value = false
  }
}

function handlePageChange(page: number) {
  currentPage.value = page
  void refreshApiKeys()
}

function openInstallDialog(apiKey: AdminApiKey) {
  selectedInstallApiKey.value = apiKey
  showInstallDialog.value = true
}

async function toggleApiKey(apiKey: AdminApiKey) {
  try {
    const response = await adminApi.toggleApiKey(apiKey.id)
    const index = apiKeys.value.findIndex(k => k.id === apiKey.id)
    if (index !== -1) apiKeys.value[index].is_active = response.is_active
    success(response.message)
  } catch (err: unknown) {
    log.error('切换密钥状态失败:', err)
    error(parseApiError(err, t('ui.operationFailed')))
  }
}

async function deleteApiKey(apiKey: AdminApiKey) {
  const confirmed = await confirmDanger(
    `确定要删除这个独立余额 Key 吗？\n\n${apiKey.name || apiKey.key_display || '****'}\n\n此操作无法撤销。`,
    t('ui.deleteStandaloneKey')
  )
  if (!confirmed) return
  try {
    const response = await adminApi.deleteApiKey(apiKey.id)
    apiKeys.value = apiKeys.value.filter(k => k.id !== apiKey.id)
    total.value -= 1
    delete apiKeyWalletMap.value[apiKey.id]
    success(response.message)
  } catch (err: unknown) {
    log.error('删除密钥失败:', err)
    error(parseApiError(err, t('ui.deletionFailed')))
  }
}

function formatDateForInput(dateString: string): string | undefined {
  const date = new Date(dateString)
  if (Number.isNaN(date.getTime())) return undefined
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`
}

function parseDateInput(dateString: string): Date | null {
  const [year, month, day] = dateString.split('-').map(part => Number.parseInt(part, 10))
  if (!year || !month || !day) return null
  const date = new Date(year, month - 1, day)
  return Number.isNaN(date.getTime()) ? null : date
}

function serializeExpiryDate(dateString?: string): string | null {
  const date = dateString ? parseDateInput(dateString) : null
  if (!date) return null
  date.setHours(23, 59, 59, 999)
  return date.toISOString()
}

function editApiKey(apiKey: AdminApiKey) {
  const unlimited = isApiKeyUnlimited(apiKey)
  const balance = getApiKeyWalletTotalBalance(apiKey)
  editingKeyData.value = {
    id: apiKey.id,
    name: apiKey.name || '',
    initial_balance_usd: unlimited ? undefined : (balance ?? undefined),
    current_balance_usd: unlimited ? null : balance,
    unlimited_balance: unlimited,
    expires_at: apiKey.expires_at ? formatDateForInput(apiKey.expires_at) : undefined,
    rate_limit: apiKey.rate_limit ?? undefined,
    daily_usage_limit_usd: apiKey.daily_usage_limit_usd ?? undefined,
    concurrent_limit: apiKey.concurrent_limit ?? undefined,
    auto_delete_on_expiry: apiKey.auto_delete_on_expiry || false,
    allowed_providers: apiKey.allowed_providers == null ? null : [...apiKey.allowed_providers],
    allowed_api_formats: apiKey.allowed_api_formats == null ? null : [...apiKey.allowed_api_formats],
    allowed_models: apiKey.allowed_models == null ? null : [...apiKey.allowed_models],
    feature_settings: apiKey.feature_settings ?? null,
  }
  showKeyFormDialog.value = true
}

const getApiKeyWallet = (apiKeyId: string): AdminWallet | null => apiKeyWalletMap.value[apiKeyId] || null
const isApiKeyUnlimited = (apiKey: AdminApiKey): boolean => {
  const wallet = getApiKeyWallet(apiKey.id)
  return wallet?.limit_mode === 'unlimited' || wallet?.unlimited === true
}
const getApiKeyWalletTotalBalance = (apiKey: AdminApiKey): number | null =>
  isApiKeyUnlimited(apiKey) ? null : (getApiKeyWallet(apiKey.id)?.balance ?? 0)
const getApiKeyWalletConsumed = (apiKey: AdminApiKey): number =>
  getApiKeyWallet(apiKey.id)?.total_consumed ?? (apiKey.total_cost_usd || 0)
const getApiKeyWalletStatus = (apiKeyId: string): string | null => getApiKeyWallet(apiKeyId)?.status ?? null
const formatApiKeyTotalTokens = (apiKey: AdminApiKey): string =>
  apiKey.total_tokens == null ? t('ui.notMeasured') : formatTokens(apiKey.total_tokens)
const isConcurrentLimitDefaultOrUnlimited = (concurrentLimit?: number | null): boolean =>
  concurrentLimit == null || concurrentLimit === 0
const formatConcurrentLimitInheritable = (concurrentLimit?: number | null): string =>
  isConcurrentLimitDefaultOrUnlimited(concurrentLimit) ? t('ui.unlimitedConcurrency') : `${concurrentLimit} 并发`
const formatWalletAmount = (value: number | null, nullLabel = '无限制'): string =>
  value == null ? nullLabel : `$${value.toFixed(2)}`
const isNegativeWalletAmount = (value: number | null): boolean => typeof value === 'number' && value < 0

function openAddBalanceDialog(apiKey: AdminApiKey) {
  const wallet = getApiKeyWallet(apiKey.id)
  if (!wallet) {
    error(t('ui.thisKeyWalletHasNotBeenInitializedBalanceOperationsAre'))
    return
  }
  walletActionTarget.value = { apiKey, wallet }
  showWalletActionDrawer.value = true
}

function closeWalletActionDrawer() {
  showWalletActionDrawer.value = false
}

async function handleWalletDrawerChanged() {
  await refreshApiKeys()
  if (!walletActionTarget.value) return
  const keyId = walletActionTarget.value.apiKey.id
  const latestKey = apiKeys.value.find(item => item.id === keyId)
  const latestWallet = getApiKeyWallet(keyId)
  if (latestKey) walletActionTarget.value.apiKey = latestKey
  if (latestWallet) walletActionTarget.value.wallet = latestWallet
}

async function copyKeyPrefix(apiKey: AdminApiKey) {
  try {
    const response = await adminApi.getFullApiKey(apiKey.id)
    if (await copyToClipboard(response.key, false)) {
      success(t('ui.fullKeyCopiedToClipboard'))
    } else {
      error(t('ui.copyFailedPleaseCopyManually'))
    }
  } catch (err) {
    log.error('复制密钥失败:', err)
    error(t('ui.copyFailedPleaseTryAgain'))
  }
}

function closeNewKeyDialog() {
  showNewKeyDialog.value = false
  newKeyValue.value = ''
}

function getRelativeTime(dateString: string): string {
  const diff = new Date(dateString).getTime() - Date.now()
  if (diff < 0) return t('ui.expired')
  const days = Math.floor(diff / (1000 * 60 * 60 * 24))
  if (days > 0) return `${days}天后过期`
  const hours = Math.floor(diff / (1000 * 60 * 60))
  return hours > 0 ? `${hours}小时后过期` : t('ui.aboutToExpire')
}

function openCreateDialog() {
  editingKeyData.value = null
  showKeyFormDialog.value = true
}

function closeKeyFormDialog() {
  showKeyFormDialog.value = false
  editingKeyData.value = null
}

async function handleKeyFormSubmit(data: StandaloneKeyFormData) {
  if (data.expires_at) {
    const selectedDate = parseDateInput(data.expires_at)
    if (!selectedDate) {
      error(t('ui.invalidExpirationDate'))
      return
    }
    selectedDate.setHours(0, 0, 0, 0)
    const today = new Date()
    today.setHours(0, 0, 0, 0)
    if (selectedDate <= today) {
      error(t('ui.expirationDateMustBeAfterToday'))
      return
    }
  }

  keyFormDialogRef.value?.setSaving(true)
  try {
    const basePayload = {
      name: data.name || undefined,
      rate_limit: data.rate_limit ?? null,
      daily_usage_limit_usd: data.daily_usage_limit_usd ?? null,
      concurrent_limit: data.concurrent_limit ?? null,
      expires_at: serializeExpiryDate(data.expires_at),
      auto_delete_on_expiry: data.auto_delete_on_expiry,
      allowed_providers: data.allowed_providers,
      allowed_api_formats: data.allowed_api_formats,
      allowed_models: data.allowed_models,
      ip_rules: data.ip_rules,
      feature_settings: data.feature_settings ?? null,
    }
    if (data.id) {
      const { message: _, ...updated } = await adminApi.updateApiKey(data.id, {
        ...basePayload,
        unlimited_balance: Boolean(data.unlimited_balance),
      })
      const index = apiKeys.value.findIndex(k => k.id === data.id)
      if (index !== -1) {
        apiKeys.value[index] = { ...apiKeys.value[index], ...updated }
        apiKeyWalletMap.value = buildApiKeyWalletMap(apiKeys.value)
      }
      success(t('ui.apiKeyUpdated70523c1'))
    } else {
      const isUnlimited = Boolean(data.unlimited_balance)
      if (!isUnlimited && (!data.initial_balance_usd || data.initial_balance_usd <= 0)) {
        error(t('ui.initialBalanceMustBeGreaterThanZero'))
        return
      }
      const createData: CreateStandaloneApiKeyRequest = {
        ...basePayload,
        initial_balance_usd: isUnlimited ? null : (data.initial_balance_usd as number),
      }
      const response = await adminApi.createStandaloneApiKey(createData)
      newKeyValue.value = response.key
      showNewKeyDialog.value = true
      success(t('ui.standaloneKeyCreated'))
      await refreshApiKeys()
    }
    closeKeyFormDialog()
  } catch (err: unknown) {
    log.error('保存独立Key失败:', err)
    error(parseApiError(err, t('ui.failedToSave')))
  } finally {
    keyFormDialogRef.value?.setSaving(false)
  }
}
</script>
