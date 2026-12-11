<template>
  <Dialog
    :model-value="modelValue"
    :title="isEditMode ? t('ui.editProvider') : t('guide.nav.concepts.addProvider')"
    :description="isEditMode ? t('ui.updateProviderConfigurationApiEndpointsAndKeysAreManagedSeparately') : t('ui.createANewProviderConfigurationYouCanAddApiEndpoints')"
    :icon="isEditMode ? SquarePen : Server"
    size="xl"
    @update:model-value="handleDialogUpdate"
  >
    <form
      class="space-y-5"
      @submit.prevent="handleSubmit"
    >
      <p
        v-if="!isEditMode && routingGroupId"
        class="rounded-lg bg-muted/40 px-3 py-2 text-sm text-muted-foreground"
      >
        {{ t('ui.theNewProviderIsEnabledOnlyIn') }}{{ routingGroupName || t('ui.theCurrentPolicyGroup') }}{{ t('ui.andIsDisabledByDefaultInOtherPolicyGroups') }}
      </p>
      <div class="space-y-3">
        <h3 class="text-sm font-medium border-b pb-2">
          {{ t('ui.basicInformation') }}
        </h3>
        <div
          v-for="field in [
            { key: 'name', label: t('ui.name'), placeholder: t('ui.exampleOpenaiPrimaryAccount') },
            { key: 'website', label: t('lite.textf507c96f'), placeholder: t('lite.text20121f56') },
          ] as const"
          :key="field.key"
          class="space-y-1.5"
        >
          <Label :for="field.key">{{ field.label }}</Label>
          <Input
            :id="field.key"
            v-model="form[field.key]"
            :placeholder="field.placeholder"
          />
        </div>
      </div>

      <div class="space-y-3">
        <h3 class="text-sm font-medium border-b pb-2">
          {{ t('lite.text1d96f08f') }}
        </h3>
        <div class="grid grid-cols-1 sm:grid-cols-2 gap-4">
          <div
            v-for="field in numberFields"
            :key="field.key"
            class="space-y-1.5"
          >
            <Label>
              {{ field.label }}
              <span
                v-if="field.unit"
                class="text-xs text-muted-foreground"
              >{{ t('ui.seconds') }}</span>
            </Label>
            <Input
              :model-value="form[field.key] ?? ''"
              type="number"
              :min="field.min"
              :max="field.max"
              step="1"
              :placeholder="field.placeholder"
              @update:model-value="form[field.key] = parseNumberInput($event)"
            />
          </div>
        </div>
        <div class="flex items-center justify-between gap-4 rounded-lg border p-3">
          <div class="space-y-1">
            <Label for="responses-websocket-enabled">
              {{ t('lite.textf0fdc634') }}
            </Label>
            <p class="text-xs text-muted-foreground">
              {{ t('lite.text255c8422') }}
            </p>
          </div>
          <Switch
            id="responses-websocket-enabled"
            v-model="form.responses_websocket_enabled"
          />
        </div>
      </div>
    </form>

    <template #footer>
      <Button
        type="button"
        variant="outline"
        :disabled="loading"
        @click="handleCancel"
      >
        {{ t('common.cancel') }}
      </Button>
      <Button
        :disabled="loading || !form.name"
        @click="handleSubmit"
      >
        {{ loading ? t(isEditMode ? 'ui.saving' : 'ui.creating') : t(isEditMode ? 'ui.save' : 'ui.create') }}
      </Button>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { computed, ref } from 'vue'
import { Server, SquarePen } from 'lucide-vue-next'
import { Button, Dialog, Input, Label, Switch } from '@/components/ui'
import { useToast } from '@/composables/useToast'
import { useFormDialog } from '@/composables/useFormDialog'
import { useI18n } from '@/i18n'
import { createProvider, updateProvider, type ProviderWithEndpointsSummary } from '@/api/endpoints'
import { parseApiError } from '@/utils/errorParser'
import { parseNumberInput } from '@/utils/form'

const props = defineProps<{
  modelValue: boolean
  provider?: ProviderWithEndpointsSummary | null
  routingGroupId?: string
  routingGroupName?: string
}>()
const emit = defineEmits<{
  'update:modelValue': [value: boolean]
  'providerCreated': []
  'providerUpdated': [provider: ProviderWithEndpointsSummary]
}>()

const { t } = useI18n()
const { success, error: showError } = useToast()
const loading = ref(false)

type NumberKey = 'max_retries' | 'stream_first_byte_timeout' | 'request_timeout'
const numberFields = computed<{ key: NumberKey; label: string; min: number; max: number; placeholder: string; unit?: boolean }[]>(() => [
  { key: 'max_retries', label: t('lite.text11b03b3f'), min: 0, max: 999, placeholder: t('lite.text375b7441') },
  { key: 'stream_first_byte_timeout', label: t('ui.streamingFirstByteTimeouta94bd47'), min: 1, max: 300, placeholder: '30', unit: true },
  { key: 'request_timeout', label: t('ui.nonStreamingRequestTimeoutc0f0f63'), min: 1, max: 1200, placeholder: '300', unit: true },
])

const blankForm = (provider?: ProviderWithEndpointsSummary | null) => ({
  name: provider?.name ?? '',
  website: provider?.website || '',
  max_retries: provider?.max_retries ?? undefined as number | undefined,
  stream_first_byte_timeout: provider?.stream_first_byte_timeout ?? undefined as number | undefined,
  request_timeout: provider?.request_timeout ?? undefined as number | undefined,
  responses_websocket_enabled: provider?.responses_websocket_enabled === true,
})
const form = ref(blankForm())

const { isEditMode, handleDialogUpdate, handleCancel } = useFormDialog({
  isOpen: () => props.modelValue,
  entity: () => props.provider,
  isLoading: loading,
  onClose: () => emit('update:modelValue', false),
  loadData: () => { form.value = blankForm(props.provider) },
  resetForm: () => { form.value = blankForm() },
})

async function handleSubmit() {
  loading.value = true
  const { provider } = props
  const payload = {
    name: form.value.name,
    description: provider?.description || undefined,
    website: form.value.website || undefined,
    is_active: provider?.is_active ?? true,
    max_retries: form.value.max_retries,
    // null clears the override and falls back to the global timeout.
    stream_first_byte_timeout: form.value.stream_first_byte_timeout ?? null,
    request_timeout: form.value.request_timeout ?? null,
    responses_websocket_enabled: form.value.responses_websocket_enabled,
  }
  try {
    if (isEditMode.value && provider) {
      const updated = await updateProvider(provider.id, { ...payload, provider_priority: provider.provider_priority || 999 })
      success(t('ui.providerUpdated'))
      emit('providerUpdated', updated)
    } else {
      // The backend places new providers first within the routing group.
      await createProvider({ ...payload, routing_group_id: props.routingGroupId })
      success(t('ui.providerCreatedYouCanAddEndpointsAndKeysAndAdjust'), t('ui.createdSuccessfully'))
      emit('providerCreated')
    }
    emit('update:modelValue', false)
  } catch (error) {
    const action = isEditMode.value ? t('ui.update') : t('ui.create')
    showError(parseApiError(error, t('ui.failedToValueProvider', { value: action })), t('ui.failedToValue', { value: action }))
  } finally {
    loading.value = false
  }
}
</script>
