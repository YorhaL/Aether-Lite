<template>
  <div
    class="p-4 space-y-3 hover:bg-muted/20 transition-colors cursor-pointer"
    @click="$emit('viewDetail', provider.id)"
  >
    <slot name="scheduling" />
    <div class="flex items-start justify-between gap-3">
      <slot name="drag-handle" />
      <ProviderIdentityCell
        :provider="provider"
        :editing="editingDescriptionId === provider.id"
        compact
        @start-edit="$emit('startEditDescription', $event, provider)"
        @save="(event, value) => $emit('saveDescription', event, provider, value)"
        @cancel="$emit('cancelEditDescription', $event)"
      >
        <template #after-name>
          <Badge
            :variant="provider.is_active ? 'success' : 'secondary'"
            class="text-xs shrink-0"
          >
            {{ provider.is_active ? t('ui.enableGlobally') : t('ui.disableGlobally') }}
          </Badge>
        </template>
      </ProviderIdentityCell>
      <ProviderRowActions
        :provider="provider"
        @view-detail="$emit('viewDetail', $event)"
        @edit-provider="$emit('editProvider', $event)"
        @toggle-status="$emit('toggleStatus', $event)"
        @delete-provider="$emit('deleteProvider', $event)"
      >
        <template #group-action>
          <slot name="group-action" />
        </template>
      </ProviderRowActions>
    </div>

    <div class="flex flex-wrap items-center gap-3 text-xs">
      <span class="text-muted-foreground">
        {{ t('ui.endpoint52fff16') }} {{ provider.active_endpoints }}/{{ provider.total_endpoints }}
      </span>
      <span class="text-muted-foreground">
        {{ t('lite.text0d1965e1') }} {{ provider.active_keys }}/{{ provider.total_keys }}
      </span>
      <span class="text-muted-foreground">
        {{ t('ui.model') }} {{ provider.active_models }}/{{ provider.total_models }}
      </span>
    </div>

    <ProviderEndpointHealthGrid
      :endpoints="provider.endpoint_health_details"
      compact
    />
  </div>
</template>

<script setup lang="ts">
import Badge from '@/components/ui/badge.vue'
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
