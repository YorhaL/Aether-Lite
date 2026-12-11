<template>
  <TableRow
    class="border-b border-border/30 hover:bg-muted/20 transition-colors cursor-pointer"
    @mousedown="$emit('mousedown', $event)"
    @click="$emit('rowClick', $event, provider.id)"
  >
    <TableCell
      v-if="$slots['drag-handle']"
      class="w-9 px-2 py-3.5"
      @click.stop
    >
      <slot name="drag-handle" />
    </TableCell>
    <TableCell
      v-if="$slots.priority"
      class="w-px whitespace-nowrap px-2 py-3.5 text-center"
      @click.stop
      @mousedown.stop
      @pointerdown.stop
    >
      <div class="flex justify-center">
        <slot name="priority" />
      </div>
    </TableCell>
    <TableCell class="px-2.5 py-3">
      <ProviderIdentityCell
        :provider="provider"
        :editing="editingDescriptionId === provider.id"
        @start-edit="$emit('startEditDescription', $event, provider)"
        @save="(event, value) => $emit('saveDescription', event, provider, value)"
        @cancel="$emit('cancelEditDescription', $event)"
      />
    </TableCell>
    <TableCell class="px-2.5 py-3 text-center whitespace-nowrap">
      <div class="inline-grid grid-cols-[1.75rem_1.5rem_1.5rem] gap-x-0.5 gap-y-0.5 text-xs text-left">
        <span class="text-muted-foreground/70">{{ t('ui.endpoints') }}</span>
        <span class="font-medium text-foreground/90 tabular-nums text-right">{{ provider.active_endpoints }}</span>
        <span class="text-muted-foreground/50 tabular-nums">/{{ provider.total_endpoints }}</span>

        <span class="text-muted-foreground/70">{{ `${t('lite.text0d1965e1')}:` }}</span>
        <span class="font-medium text-foreground/90 tabular-nums text-right">{{ provider.active_keys }}</span>
        <span class="text-muted-foreground/50 tabular-nums">/{{ provider.total_keys }}</span>

        <span class="text-muted-foreground/70">{{ t('ui.models306a305') }}</span>
        <span class="font-medium text-foreground/90 tabular-nums text-right">{{ provider.active_models }}</span>
        <span class="text-muted-foreground/50 tabular-nums">/{{ provider.total_models }}</span>
      </div>
    </TableCell>
    <TableCell class="px-2.5 py-3 align-middle">
      <ProviderEndpointHealthGrid
        :endpoints="provider.endpoint_health_details"
        show-empty
      />
    </TableCell>
    <TableCell class="px-2 py-3 text-center">
      <div class="flex flex-col items-center gap-1">
        <slot name="scheduling" />
        <Badge
          :variant="provider.is_active ? 'success' : 'secondary'"
          class="h-5 px-1.5 py-0 text-[10px] font-medium"
        >
          {{ provider.is_active ? t('ui.enableGlobally') : t('ui.disableGlobally') }}
        </Badge>
      </div>
    </TableCell>
    <TableCell
      class="px-2 py-3"
      @click.stop
    >
      <ProviderRowActions
        :provider="provider"
        muted
        @view-detail="$emit('viewDetail', $event)"
        @edit-provider="$emit('editProvider', $event)"
        @toggle-status="$emit('toggleStatus', $event)"
        @delete-provider="$emit('deleteProvider', $event)"
      >
        <template #group-action>
          <slot name="group-action" />
        </template>
      </ProviderRowActions>
    </TableCell>
  </TableRow>
</template>

<script setup lang="ts">
import Badge from '@/components/ui/badge.vue'
import TableRow from '@/components/ui/table-row.vue'
import TableCell from '@/components/ui/table-cell.vue'
import type { ProviderWithEndpointsSummary } from '@/api/endpoints'
import { useI18n } from '@/i18n'
import ProviderIdentityCell from './ProviderIdentityCell.vue'
import ProviderEndpointHealthGrid from './ProviderEndpointHealthGrid.vue'
import ProviderRowActions from './ProviderRowActions.vue'

defineProps<{
  provider: ProviderWithEndpointsSummary
  editingDescriptionId: string | null
}>()

defineEmits<{
  'mousedown': [event: MouseEvent]
  'rowClick': [event: MouseEvent, providerId: string]
  'viewDetail': [providerId: string]
  'editProvider': [provider: ProviderWithEndpointsSummary]
  'toggleStatus': [provider: ProviderWithEndpointsSummary]
  'deleteProvider': [provider: ProviderWithEndpointsSummary]
  'startEditDescription': [event: Event, provider: ProviderWithEndpointsSummary]
  'saveDescription': [event: Event, provider: ProviderWithEndpointsSummary, value: string]
  'cancelEditDescription': [event?: Event]
}>()

const { t } = useI18n()
</script>
