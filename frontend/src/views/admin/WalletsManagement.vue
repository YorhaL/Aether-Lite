<template>
  <div class="space-y-6 pb-8">
    <Card class="overflow-hidden">
      <div class="flex flex-col gap-3 border-b border-border/60 px-5 py-4 lg:flex-row lg:items-center lg:justify-between">
        <div>
          <h3 class="text-base font-semibold">
            {{ t('lite.text3fd0810a') }}
          </h3>
          <p class="mt-1 text-xs text-muted-foreground">
            {{ t('lite.text02146bee') }}
          </p>
        </div>
        <RefreshButton
          :loading="loading"
          @click="loadWallets"
        />
      </div>

      <div class="space-y-4 p-5">
        <div class="flex flex-wrap items-center gap-2">
          <Select v-model="ownerTypeFilter">
            <SelectTrigger class="w-[160px]">
              <SelectValue :placeholder="t('lite.text61119502')" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">
                {{ t('lite.text5320c54a') }}
              </SelectItem>
              <SelectItem value="user">
                {{ t('lite.text9ba763ea') }}
              </SelectItem>
              <SelectItem value="api_key">
                {{ t('lite.text1ed3cfd9') }}
              </SelectItem>
            </SelectContent>
          </Select>

          <Select v-model="statusFilter">
            <SelectTrigger class="w-[150px]">
              <SelectValue :placeholder="t('lite.text62e951a6')" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">
                {{ t('lite.text1a4c26d9') }}
              </SelectItem>
              <SelectItem value="active">
                {{ t('lite.textf78d037a') }}
              </SelectItem>
              <SelectItem value="suspended">
                {{ t('lite.textf3075006') }}
              </SelectItem>
              <SelectItem value="closed">
                {{ t('lite.textf628761b') }}
              </SelectItem>
            </SelectContent>
          </Select>
        </div>

        <div class="overflow-hidden rounded-2xl border border-border/60 bg-background">
          <div class="overflow-x-auto scrollbar-thin">
            <Table class="min-w-[700px]">
              <TableHeader>
                <TableRow>
                  <TableHead class="min-w-[200px]">
                    {{ t('lite.texteee0f5ae') }}
                  </TableHead>
                  <TableHead class="min-w-[88px]">
                    {{ t('lite.texte4e46c72') }}
                  </TableHead>
                  <TableHead class="min-w-[110px]">
                    {{ t('lite.text32c1807e') }}
                  </TableHead>
                  <TableHead class="min-w-[110px]">
                    {{ t('lite.text075a9943') }}
                  </TableHead>
                  <TableHead class="min-w-[80px]">
                    {{ t('lite.text62e951a6') }}
                  </TableHead>
                  <TableHead class="min-w-[100px] text-right">
                    {{ t('lite.textf3ea6d34') }}
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                <TableRow
                  v-for="wallet in wallets"
                  :key="wallet.id"
                >
                  <TableCell>
                    <div class="font-medium truncate max-w-[240px]">
                      {{ wallet.owner_name || '-' }}
                    </div>
                    <div class="mt-0.5 font-mono text-[11px] text-muted-foreground truncate max-w-[240px]">
                      {{ wallet.id }}
                    </div>
                  </TableCell>
                  <TableCell class="whitespace-nowrap">
                    {{ wallet.owner_type === 'api_key' ? '独立密钥' : '用户' }}
                  </TableCell>
                  <TableCell class="whitespace-nowrap font-medium tabular-nums">
                    {{ wallet.unlimited ? '无限制' : formatWalletCurrency(wallet.balance) }}
                  </TableCell>
                  <TableCell class="whitespace-nowrap tabular-nums text-muted-foreground">
                    {{ formatWalletCurrency(wallet.total_consumed) }}
                  </TableCell>
                  <TableCell class="whitespace-nowrap">
                    <Badge
                      :variant="walletStatusBadge(wallet.status)"
                      class="h-5 px-1.5 py-0 text-[10px] font-medium"
                    >
                      {{ walletStatusLabel(wallet.status) }}
                    </Badge>
                  </TableCell>
                  <TableCell class="whitespace-nowrap text-right">
                    <Button
                      size="sm"
                      variant="outline"
                      class="h-8 whitespace-nowrap"
                      :disabled="loadingDetailId === wallet.id"
                      @click="openWallet(wallet)"
                    >
                      {{ loadingDetailId === wallet.id ? '加载中...' : '调整额度' }}
                    </Button>
                  </TableCell>
                </TableRow>
                <TableRow v-if="!loading && wallets.length === 0">
                  <TableCell
                    colspan="6"
                    class="py-12"
                  >
                    <EmptyState
                      :title="t('lite.text44969510')"
                      :description="t('lite.text7390fa01')"
                    />
                  </TableCell>
                </TableRow>
              </TableBody>
            </Table>
          </div>
        </div>

        <Pagination
          :current="page"
          :total="total"
          :page-size="pageSize"
          @update:current="handlePageChange"
          @update:page-size="handlePageSizeChange"
        />
      </div>
    </Card>

    <WalletOpsDrawer
      :open="Boolean(selectedWallet)"
      :wallet="selectedWallet"
      :owner-name="selectedWallet?.owner_name || ''"
      :owner-subtitle="selectedWallet?.owner_type === 'api_key' ? '独立密钥' : '用户'"
      context-label="额度详情"
      @close="selectedWallet = null"
      @changed="handleWalletChanged"
    />
  </div>
</template>

<script setup lang="ts">
import { useI18n } from "@/i18n"
const { t } = useI18n()

import { onMounted, ref, watch } from 'vue'
import {
  Badge,
  Button,
  Card,
  Pagination,
  RefreshButton,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/components/ui'
import { EmptyState } from '@/components/common'
import { adminWalletApi, type AdminWallet } from '@/api/admin-wallets'
import WalletOpsDrawer from '@/features/wallet/components/WalletOpsDrawer.vue'
import { useToast } from '@/composables/useToast'
import { parseApiError } from '@/utils/errorParser'
import { formatWalletCurrency, walletStatusBadge, walletStatusLabel } from '@/features/wallet/utils/walletDisplay'

const { error: showError } = useToast()
const wallets = ref<AdminWallet[]>([])
const total = ref(0)
const page = ref(1)
const pageSize = ref(20)
const ownerTypeFilter = ref<'all' | 'user' | 'api_key'>('all')
const statusFilter = ref('all')
const loading = ref(false)
const loadingDetailId = ref<string | null>(null)
const selectedWallet = ref<AdminWallet | null>(null)

async function loadWallets() {
  loading.value = true
  try {
    const response = await adminWalletApi.listWallets({
      owner_type: ownerTypeFilter.value === 'all' ? undefined : ownerTypeFilter.value,
      status: statusFilter.value === 'all' ? undefined : statusFilter.value,
      limit: pageSize.value,
      offset: (page.value - 1) * pageSize.value,
    })
    wallets.value = response.items
    total.value = response.total
  } catch (error: unknown) {
    showError(parseApiError(error, '加载额度列表失败'))
  } finally {
    loading.value = false
  }
}

async function openWallet(wallet: AdminWallet) {
  loadingDetailId.value = wallet.id
  try {
    selectedWallet.value = await adminWalletApi.getWalletDetail(wallet.id)
  } catch (error: unknown) {
    showError(parseApiError(error, '加载额度详情失败'))
  } finally {
    loadingDetailId.value = null
  }
}

function handlePageChange(nextPage: number) {
  page.value = nextPage
  void loadWallets()
}

function handlePageSizeChange(size: number) {
  pageSize.value = size
  page.value = 1
  void loadWallets()
}

async function handleWalletChanged() {
  await loadWallets()
  if (selectedWallet.value) {
    selectedWallet.value = await adminWalletApi.getWalletDetail(selectedWallet.value.id)
  }
}

watch([ownerTypeFilter, statusFilter], () => {
  page.value = 1
  void loadWallets()
})

onMounted(loadWallets)
</script>
