<template>
  <div class="sticky top-0 z-10 bg-background border-b px-4 sm:px-6 pt-4 sm:pt-6 pb-3 sm:pb-3">
    <div class="flex items-center justify-between gap-x-3 sm:gap-x-4 flex-wrap">
      <div class="flex items-center gap-2 min-w-0">
        <h2 class="text-lg sm:text-xl font-bold truncate">
          {{ provider.name }}
        </h2>
        <Badge
          :variant="provider.is_active ? 'default' : 'secondary'"
          class="text-xs shrink-0"
        >
          {{ provider.is_active ? t('ui.activee85e590') : t('ui.disable4e6fd0e') }}
        </Badge>
      </div>
      <div class="flex items-center gap-1 shrink-0">
        <span :title="hasFailoverRules ? t('lite.text28b9ccf0') : t('lite.text226a1915')">
          <Button
            variant="ghost"
            size="icon"
            :class="hasFailoverRules ? 'text-orange-500 dark:text-orange-400' : ''"
            @click="$emit('openFailoverRules')"
          >
            <GitBranch class="w-4 h-4" />
          </Button>
        </span>
        <Button
          variant="ghost"
          size="icon"
          :title="t('ui.editProvider')"
          @click="$emit('edit', provider)"
        >
          <Edit class="w-4 h-4" />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          :title="provider.is_active ? t('ui.clickToDisable') : t('ui.clickToEnable')"
          :aria-label="provider.is_active ? t('ui.clickToDisable') : t('ui.clickToEnable')"
          data-testid="provider-toggle-active"
          @click="$emit('toggleStatus', provider)"
        >
          <Power class="w-4 h-4" />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          :title="t('ui.close')"
          @click="$emit('close')"
        >
          <X class="w-4 h-4" />
        </Button>
      </div>
    </div>

    <div
      v-if="safeProviderWebsite"
      class="-mt-0.5"
    >
      <a
        :href="safeProviderWebsite"
        target="_blank"
        rel="noopener noreferrer"
        class="text-xs text-muted-foreground hover:text-primary hover:underline transition-colors truncate block"
        :title="safeProviderWebsite"
      >{{ safeProviderWebsite }}</a>
    </div>

    <div class="flex items-center gap-1.5 flex-wrap mt-3">
      <template v-if="loadingProviderEndpoints && endpoints.length === 0">
        <span class="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
          <Loader2 class="w-3.5 h-3.5 animate-spin" />
          {{ t('ui.loadingEndpoints') }}
        </span>
      </template>
      <template v-else>
        <template
          v-for="endpoint in endpoints"
          :key="endpoint.id"
        >
          <span
            class="text-xs px-2 py-0.5 rounded-md border border-border bg-background hover:bg-accent hover:border-accent-foreground/20 cursor-pointer transition-colors font-medium"
            :class="{ 'opacity-40': !endpoint.is_active }"
            :title="t('ui.editEndpoint')"
            @click="$emit('editEndpoint', endpoint)"
          >{{ formatApiFormat(endpoint.api_format) }}</span>
        </template>
        <span
          v-if="endpoints.length > 0"
          class="text-xs px-2 py-0.5 rounded-md border border-dashed border-border hover:bg-accent hover:border-accent-foreground/20 cursor-pointer transition-colors text-muted-foreground"
          :title="t('ui.editEndpoint')"
          @click="$emit('addEndpoint')"
        >{{ t('ui.edit0518365') }}</span>
        <Button
          v-else
          variant="outline"
          size="sm"
          class="h-7 text-xs"
          @click="$emit('addEndpoint')"
        >
          <Plus class="w-3 h-3 mr-1" />
          {{ t('ui.addApiEndpoint') }}
        </Button>
      </template>
    </div>
  </div>
</template>

<script setup lang="ts">
import { safeExternalWebUrl } from '@/utils/navigationSecurity'
import { computed } from 'vue'
import { Edit, GitBranch, Loader2, Plus, Power, X } from 'lucide-vue-next'
import Button from '@/components/ui/button.vue'
import Badge from '@/components/ui/badge.vue'
import { useI18n } from '@/i18n'
import { formatApiFormat } from '@/api/endpoints/types/api-format'
import type { ProviderEndpoint, ProviderWithEndpointsSummary } from '@/api/endpoints'

const props = defineProps<{
  provider: ProviderWithEndpointsSummary
  endpoints: ProviderEndpoint[]
  loadingProviderEndpoints: boolean
  hasFailoverRules: boolean
}>()

defineEmits<{
  (e: 'openFailoverRules'): void
  (e: 'edit', provider: ProviderWithEndpointsSummary): void
  (e: 'toggleStatus', provider: ProviderWithEndpointsSummary): void
  (e: 'close'): void
  (e: 'editEndpoint', endpoint: ProviderEndpoint): void
  (e: 'addEndpoint'): void
}>()

const { t } = useI18n()

const safeProviderWebsite = computed(() => safeExternalWebUrl(props.provider.website))
</script>
