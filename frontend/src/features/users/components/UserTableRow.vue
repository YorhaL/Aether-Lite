<template>
  <TableRow class="border-b border-border/40 transition-colors hover:bg-muted/30">
    <TableCell class="w-10 px-3 py-3.5">
      <Checkbox
        :checked="selected"
        :disabled="selectionDisabled"
        @update:checked="(checked) => $emit('toggle-selected', checked === true)"
      />
    </TableCell>
    <TableCell class="py-3.5">
      <UserIdentityCell :row="row" />
    </TableCell>
    <TableCell class="py-3.5">
      <UserWalletSummary :row="row" />
    </TableCell>
    <TableCell class="py-3.5">
      <div class="space-y-1 text-xs whitespace-nowrap tabular-nums">
        <div class="flex items-center gap-1.5 text-muted-foreground">
          <span class="w-12 shrink-0">{{ t('ui.requests82c54b3') }}</span>
          <span class="font-medium text-foreground">{{ row.requestCountLabel }}</span>
        </div>
        <div class="flex items-center gap-1.5 text-muted-foreground">
          <span class="w-12 shrink-0">Tokens:</span>
          <span class="font-medium text-foreground">{{ row.tokensLabel }}</span>
        </div>
      </div>
    </TableCell>
    <TableCell class="py-3.5">
      <div class="space-y-1 text-xs whitespace-nowrap tabular-nums">
        <div
          class="flex items-center gap-1.5 text-muted-foreground"
          :title="row.rateLimitSource"
        >
          <span class="w-12 shrink-0">RPM:</span>
          <div class="min-w-0">
            <Badge
              v-if="row.rateLimitAsBadge"
              variant="secondary"
              class="h-5 px-1.5 py-0 text-[10px] font-medium"
            >
              {{ row.rateLimitLabel }}
            </Badge>
            <span
              v-else
              class="font-medium text-foreground"
            >
              {{ row.rateLimitLabel }}
            </span>
          </div>
        </div>
        <div
          class="flex items-center gap-1.5 text-muted-foreground"
          :title="row.dailyUsageLimitSource"
        >
          <span class="w-12 shrink-0">{{ t('lite.text4f876cc5') }}</span>
          <div class="min-w-0">
            <Badge
              v-if="row.dailyUsageLimitAsBadge"
              variant="secondary"
              class="h-5 px-1.5 py-0 text-[10px] font-medium"
            >
              {{ row.dailyUsageLimitLabel }}
            </Badge>
            <span
              v-else
              class="font-medium text-foreground"
            >
              {{ row.dailyUsageLimitLabel }}
            </span>
          </div>
        </div>
        <div
          class="flex items-center gap-1.5 text-muted-foreground"
          :title="row.concurrentLimitSource"
        >
          <span class="w-12 shrink-0">{{ t('lite.text09d869d1') }}:</span>
          <div class="min-w-0">
            <Badge
              v-if="row.concurrentLimitAsBadge"
              variant="secondary"
              class="h-5 px-1.5 py-0 text-[10px] font-medium"
            >
              {{ row.concurrentLimitLabel }}
            </Badge>
            <span
              v-else
              class="font-medium text-foreground"
            >
              {{ row.concurrentLimitLabel }}
            </span>
          </div>
        </div>
      </div>
    </TableCell>
    <TableCell class="py-3.5 whitespace-nowrap tabular-nums text-xs text-muted-foreground">
      {{ row.createdAtLabel }}
    </TableCell>
    <TableCell class="py-3.5">
      <UserStatusBadges :row="row" />
    </TableCell>
    <TableCell class="py-3.5">
      <UserActionButtons
        :can-operate-admin="canOperateAdmin"
        :is-active="row.user.is_active"
        @edit="$emit('edit')"
        @wallet="$emit('wallet')"
        @api-keys="$emit('api-keys')"
        @sessions="$emit('sessions')"
        @toggle-status="$emit('toggle-status')"
        @delete="$emit('delete')"
      />
    </TableCell>
  </TableRow>
</template>

<script setup lang="ts">
import Badge from '@/components/ui/badge.vue'
import Checkbox from '@/components/ui/checkbox.vue'
import TableCell from '@/components/ui/table-cell.vue'
import TableRow from '@/components/ui/table-row.vue'
import { useI18n } from '@/i18n'
import UserActionButtons from './UserActionButtons.vue'
import UserIdentityCell from './UserIdentityCell.vue'
import UserStatusBadges from './UserStatusBadges.vue'
import UserWalletSummary from './UserWalletSummary.vue'
import type { UserManagementRow } from './user-management-types'

defineProps<{
  row: UserManagementRow
  selected: boolean
  selectionDisabled: boolean
  canOperateAdmin: boolean
}>()

defineEmits<{
  'toggle-selected': [checked: boolean]
  edit: []
  wallet: []
  'api-keys': []
  sessions: []
  'toggle-status': []
  delete: []
}>()

const { t } = useI18n()
</script>
