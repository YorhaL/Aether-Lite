<template>
  <div
    class="p-4 space-y-3 hover:bg-muted/20 transition-colors cursor-pointer"
    @click="$emit('viewDetail', provider.id)"
  >
    <slot name="scheduling" />
    <!-- 第一行：名称 + 状态 + 操作 -->
    <div class="flex items-start justify-between gap-3">
      <slot name="drag-handle" />
      <div class="flex-1 min-w-0 space-y-0.5">
        <div class="flex items-center gap-1.5">
          <span class="font-medium text-foreground truncate">{{ provider.name }}</span>
          <a
            v-if="safeProviderWebsite"
            :href="safeProviderWebsite"
            target="_blank"
            rel="noopener noreferrer"
            class="text-muted-foreground hover:text-primary transition-colors shrink-0"
            :title="safeProviderWebsite"
            @click.stop
          >
            <ExternalLink class="w-3.5 h-3.5" />
          </a>
          <Badge
            :variant="provider.is_active ? 'success' : 'secondary'"
            class="text-xs shrink-0"
          >
            {{ provider.is_active ? t('ui.enableGlobally') : t('ui.disableGlobally') }}
          </Badge>
        </div>
        <!-- 内联编辑备注 (移动端) -->
        <div
          v-if="editingDescriptionId === provider.id"
          data-desc-editor
          class="flex items-center gap-1 max-w-[180px]"
          @click.stop
        >
          <input
            v-model="localDescriptionValue"
            v-auto-focus
            class="flex-1 min-w-0 text-xs px-1.5 py-0.5 rounded border border-border bg-background text-foreground focus:outline-none focus:ring-1 focus:ring-primary/50"
            :placeholder="t('ui.enterNotes')"
            @keydown="handleDescriptionKeydown"
          >
          <button
            class="shrink-0 p-0.5 rounded hover:bg-muted text-primary"
            :title="t('ui.save')"
            @click="handleSave"
          >
            <Check class="w-3.5 h-3.5" />
          </button>
          <button
            class="shrink-0 p-0.5 rounded hover:bg-muted text-muted-foreground"
            :title="t('common.cancel')"
            @click="handleCancel"
          >
            <X class="w-3.5 h-3.5" />
          </button>
        </div>
        <span
          v-else-if="provider.description"
          class="text-xs text-muted-foreground truncate block max-w-[120px] group/desc cursor-pointer hover:text-foreground/70 transition-colors"
          :title="provider.description"
          @click="handleStartEdit"
        >{{ provider.description }} <Pencil class="w-3 h-3 inline-block opacity-0 group-hover/desc:opacity-50 transition-opacity" /></span>
        <span
          v-else
          class="text-xs text-muted-foreground cursor-pointer hover:text-foreground/70 transition-colors"
          @click="handleStartEdit"
        >{{ t('ui.addNotes') }}</span>
      </div>
      <div
        class="flex items-center gap-0.5 shrink-0"
        @click.stop
      >
        <slot name="group-action" />
        <Button
          variant="ghost"
          size="icon"
          class="h-7 w-7"
          :title="t('ui.viewDetails')"
          @click="$emit('viewDetail', provider.id)"
        >
          <Eye class="h-3.5 w-3.5" />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          class="h-7 w-7"
          :title="t('ui.editProvider')"
          @click="$emit('editProvider', provider)"
        >
          <Edit class="h-3.5 w-3.5" />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          class="h-7 w-7"
          :title="provider.is_active ? t('lite.text19518a28') : t('lite.text47843453')"
          @click="$emit('toggleStatus', provider)"
        >
          <Power class="h-3.5 w-3.5" />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          class="h-7 w-7"
          :title="t('ui.deleteProvider')"
          @click="$emit('deleteProvider', provider)"
        >
          <Trash2 class="h-3.5 w-3.5" />
        </Button>
      </div>
    </div>

    <!-- 第二行：资源统计 -->
    <div class="flex flex-wrap items-center gap-3 text-xs">
      <span class="text-muted-foreground">
        {{ t('ui.endpoint52fff16') }} {{ provider.active_endpoints }}/{{ provider.total_endpoints }}
      </span>
      <span class="text-muted-foreground">
        {{ getCredentialLabel() }} {{ provider.active_keys }}/{{ provider.total_keys }}
      </span>
      <span class="text-muted-foreground">
        {{ t('ui.model') }} {{ provider.active_models }}/{{ provider.total_models }}
      </span>
    </div>

    <!-- 第三行：端点健康 -->
    <div
      v-if="provider.endpoint_health_details && provider.endpoint_health_details.length > 0"
      class="grid grid-cols-3 gap-x-3 gap-y-2 max-w-[240px]"
    >
      <div
        v-for="endpoint in sortEndpoints(provider.endpoint_health_details)"
        :key="endpoint.api_format"
        class="flex flex-col gap-1.5"
        :title="getEndpointTooltip(endpoint, locale)"
      >
        <!-- 上排：缩写 + 百分比 -->
        <div class="flex items-center justify-between text-[10px] leading-none">
          <span class="font-medium text-muted-foreground/80">
            {{ formatApiFormatShort(endpoint.api_format) }}
          </span>
          <span class="font-medium text-muted-foreground/80">
            {{ getEndpointHealthLabel(endpoint) }}
          </span>
        </div>

        <!-- 下排：进度条 -->
        <div class="h-1.5 w-full bg-border dark:bg-border/80 rounded-full overflow-hidden">
          <div
            class="h-full rounded-full transition-all duration-300"
            :class="getEndpointDotColor(endpoint)"
            :style="{ width: getEndpointHealthBarWidth(endpoint) }"
          />
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { ref, watch } from 'vue'
import {
  Edit,
  Eye,
  Trash2,
  Power,
  ExternalLink,
  Pencil,
  Check,
  X,
} from 'lucide-vue-next'
import Button from '@/components/ui/button.vue'
import Badge from '@/components/ui/badge.vue'
import { type ProviderWithEndpointsSummary, formatApiFormatShort } from '@/api/endpoints'
import { getEndpointHealthLabel, getEndpointHealthBarWidth, sortEndpoints,  getEndpointDotColor, getEndpointTooltip } from '@/features/providers/composables/useEndpointStatus'
import { useI18n } from '@/i18n'
import { safeExternalWebUrl } from '@/utils/navigationSecurity'

const props = defineProps<{
  provider: ProviderWithEndpointsSummary
  editingDescriptionId: string | null
}>()

const emit = defineEmits<{
  'viewDetail': [providerId: string]
  'editProvider': [provider: ProviderWithEndpointsSummary]
  'toggleStatus': [provider: ProviderWithEndpointsSummary]
  'deleteProvider': [provider: ProviderWithEndpointsSummary]
  'startEditDescription': [event: Event, provider: ProviderWithEndpointsSummary]
  'saveDescription': [event: Event, provider: ProviderWithEndpointsSummary, value: string]
  'cancelEditDescription': [event?: Event]
}>()

const { t, locale } = useI18n()

const vAutoFocus = {
  mounted: (el: HTMLElement) => el.focus(),
}

const localDescriptionValue = ref('')

const safeProviderWebsite = computed(() => safeExternalWebUrl(props.provider.website))

watch(
  () => props.editingDescriptionId,
  (newId) => {
    if (newId === props.provider.id) {
      localDescriptionValue.value = props.provider.description || ''
    }
  },
)

function handleStartEdit(event: Event) {
  event.stopPropagation()
  emit('startEditDescription', event, props.provider)
}

function handleSave(event: Event) {
  event.stopPropagation()
  emit('saveDescription', event, props.provider, localDescriptionValue.value)
}

function handleCancel(event?: Event) {
  event?.stopPropagation()
  emit('cancelEditDescription', event)
}

function handleDescriptionKeydown(event: KeyboardEvent) {
  if (event.key === 'Enter') {
    event.preventDefault()
    handleSave(event)
  } else if (event.key === 'Escape') {
    handleCancel(event)
  }
}

function getCredentialLabel(): string {
  return t('lite.text0d1965e1')
}
</script>
