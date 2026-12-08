<template>
  <div :class="mobile ? 'rounded-xl border border-border/60 bg-muted/40 p-3.5' : 'space-y-1.5 whitespace-nowrap'">
    <div :class="mobile ? 'flex items-start justify-between gap-3' : 'space-y-1.5'">
      <div class="space-y-1">
        <p :class="mobile ? 'text-[11px] text-muted-foreground' : 'flex items-center gap-1.5 text-[11px] text-muted-foreground'">
          <span class="shrink-0">{{ t('ui.totalAvailable5b44200') }}</span>
          <Badge
            v-if="row.isUnlimited"
            variant="secondary"
            class="h-5 px-1.5 py-0 text-[10px] font-medium"
          >
            {{ t('ui.unlimitedQuota') }}
          </Badge>
          <span
            v-else
            class="font-semibold tabular-nums"
            :class="[
              mobile ? 'text-base leading-none' : 'text-xs',
              row.isNegativeBalance ? 'text-rose-600 dark:text-rose-400' : 'text-foreground',
            ]"
          >
            {{ row.totalBalanceLabel }}
          </span>
        </p>
      </div>
      <div :class="mobile ? 'text-right' : 'flex items-center gap-1.5 text-[11px] text-muted-foreground'">
        <p :class="mobile ? 'text-[11px] text-muted-foreground' : 'shrink-0'">
          {{ t('ui.consumed7e0201d') }}
        </p>
        <p :class="mobile ? 'text-sm font-medium tabular-nums text-foreground' : 'text-xs font-medium tabular-nums text-foreground'">
          {{ row.consumedLabel }}
        </p>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import Badge from '@/components/ui/badge.vue'
import { useI18n } from '@/i18n'
import type { UserManagementRow } from './user-management-types'

withDefaults(defineProps<{
  row: UserManagementRow
  mobile?: boolean
}>(), {
  mobile: false,
})

const { t } = useI18n()
</script>
