<template>
  <div class="space-y-6 pb-8">
    <div
      v-if="loading"
      class="py-16"
    >
      <LoadingState :message="t('lite.text110804d6')" />
    </div>

    <template v-else>
      <div class="flex items-center justify-between">
        <div>
          <h2 class="text-xl font-semibold">
            {{ t('lite.text3fa9a9d3') }}
          </h2>
          <p class="mt-1 text-sm text-muted-foreground">
            {{ t('lite.textc8b533e7') }}
          </p>
        </div>
        <RefreshButton
          :loading="loading"
          @click="loadBalance"
        />
      </div>

      <Card class="max-w-xl p-6">
        <div class="text-xs uppercase tracking-wider text-muted-foreground">
          {{ t('lite.text42ee6819') }}
        </div>
        <div class="mt-3 text-4xl font-bold tabular-nums">
          {{ wallet?.unlimited ? t('lite.text7258118a') : formatCurrency(wallet?.balance ?? 0) }}
        </div>
        <div class="mt-3 flex items-center gap-2 text-sm text-muted-foreground">
          <span>{{ t('lite.text62e951a6') }}</span>
          <Badge :variant="walletStatusBadge(wallet?.status)">
            {{ walletStatusLabel(wallet?.status) }}
          </Badge>
        </div>
        <p
          v-if="loadError"
          class="mt-4 text-sm text-destructive"
        >
          {{ loadError }}
        </p>
      </Card>
    </template>
  </div>
</template>

<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { Badge, Card, RefreshButton } from '@/components/ui'
import { LoadingState } from '@/components/common'
import { walletApi, type WalletSummary } from '@/api/wallet'
import { useI18n } from '@/i18n'
import { parseApiError } from '@/utils/errorParser'
import { formatWalletCurrency as formatCurrency, walletStatusBadge, walletStatusLabel } from '@/features/wallet/utils/walletDisplay'

const { t } = useI18n()
const wallet = ref<WalletSummary | null>(null)
const loading = ref(true)
const loadError = ref('')

async function loadBalance() {
  loading.value = true
  loadError.value = ''
  try {
    wallet.value = await walletApi.mine()
  } catch (error: unknown) {
    loadError.value = parseApiError(error, '加载额度失败')
  } finally {
    loading.value = false
  }
}

onMounted(loadBalance)
</script>
