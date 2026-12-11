<template>
  <div
    class="flex items-center gap-0.5"
    :class="alignClass"
    @click.stop
  >
    <slot name="group-action" />
    <Button
      variant="ghost"
      size="icon"
      :class="btnClass"
      :title="t('ui.viewDetails')"
      @click="$emit('viewDetail', provider.id)"
    >
      <Eye class="h-3.5 w-3.5" />
    </Button>
    <Button
      variant="ghost"
      size="icon"
      :class="btnClass"
      :title="t('ui.editProvider')"
      @click="$emit('editProvider', provider)"
    >
      <Edit class="h-3.5 w-3.5" />
    </Button>
    <Button
      variant="ghost"
      size="icon"
      :class="btnClass"
      :title="provider.is_active ? t('lite.text19518a28') : t('lite.text47843453')"
      @click="$emit('toggleStatus', provider)"
    >
      <Power class="h-3.5 w-3.5" />
    </Button>
    <Button
      variant="ghost"
      size="icon"
      :class="deleteBtnClass"
      :title="t('ui.deleteProvider')"
      @click="$emit('deleteProvider', provider)"
    >
      <Trash2 class="h-3.5 w-3.5" />
    </Button>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { Edit, Eye, Power, Trash2 } from 'lucide-vue-next'
import Button from '@/components/ui/button.vue'
import type { ProviderWithEndpointsSummary } from '@/api/endpoints'
import { useI18n } from '@/i18n'

const props = withDefaults(defineProps<{
  provider: ProviderWithEndpointsSummary
  muted?: boolean
}>(), {
  muted: false,
})

defineEmits<{
  viewDetail: [providerId: string]
  editProvider: [provider: ProviderWithEndpointsSummary]
  toggleStatus: [provider: ProviderWithEndpointsSummary]
  deleteProvider: [provider: ProviderWithEndpointsSummary]
}>()

const { t } = useI18n()

const alignClass = computed(() => (props.muted ? 'justify-center' : 'shrink-0'))
const btnClass = computed(() => (props.muted ? 'h-7 w-7 text-muted-foreground/70 hover:text-foreground' : 'h-7 w-7'))
const deleteBtnClass = computed(() => (props.muted ? 'h-7 w-7 text-muted-foreground/70 hover:text-destructive' : 'h-7 w-7'))
</script>
