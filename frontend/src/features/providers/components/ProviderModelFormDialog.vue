<template>
  <Dialog
    :model-value="open"
    :title="editingModel ? t('ui.editModelConfiguration') : t('ui.addModel')"
    :description="editingModel ? t('ui.editModelPricing') : t('ui.addAModelImplementationToThisProvider')"
    :icon="editingModel ? SquarePen : Layers"
    size="xl"
    @update:model-value="!submitting && emit('update:open', $event)"
  >
    <form
      class="space-y-4"
      @submit.prevent="handleSubmit"
    >
      <div
        v-if="!editingModel"
        class="space-y-3"
      >
        <div class="flex items-center justify-between gap-3">
          <Label for="global-model">{{ t('ui.selectAnExistingModelOrAddOneManually') }}</Label>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            class="h-7 px-2 text-xs"
            @click="manual = !manual"
          >
            {{ manual ? t('ui.selectExistingModel') : t('ui.addManually') }}
          </Button>
        </div>
        <div
          v-if="manual"
          class="rounded-lg border border-border/60 bg-muted/20 p-3 space-y-3"
        >
          <div class="grid grid-cols-2 gap-3">
            <div
              v-for="field in manualFields"
              :key="field.id"
              class="space-y-1.5"
            >
              <Label
                :for="field.id"
                class="text-xs"
              >{{ field.label }}</Label>
              <Input
                :id="field.id"
                v-model="form[field.key]"
                :placeholder="field.placeholder"
                @update:model-value="field.key === 'manual_name' && syncManualName(String($event ?? ''))"
              />
            </div>
          </div>
          <p class="text-xs text-muted-foreground">
            {{ t('ui.ifTheModelCatalogIsUnavailableEnterAModelId') }}
          </p>
        </div>
        <template v-else>
          <Select
            :model-value="form.global_model_id"
            :disabled="loadingGlobalModels"
            @update:model-value="selectGlobalModel(String($event))"
          >
            <SelectTrigger class="w-full">
              <SelectValue :placeholder="loadingGlobalModels ? t('common.loading') : t('ui.selectAModel')" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem
                v-for="model in globalModels"
                :key="model.id"
                :value="model.id"
              >
                {{ model.display_name }} ({{ model.name }})
              </SelectItem>
            </SelectContent>
          </Select>
          <p
            v-if="globalModels.length === 0 && !loadingGlobalModels"
            class="text-xs text-muted-foreground"
          >
            {{ t('ui.noLocalGlobalModelsAvailableSwitchToManualEntryTo') }}
          </p>
        </template>
        <div class="space-y-1.5">
          <Label
            for="provider-model-name"
            class="text-xs"
          >{{ t('ui.providerModelName') }}</Label>
          <Input
            id="provider-model-name"
            v-model="form.provider_model_name"
            :placeholder="t('ui.modelNameAcceptedByTheProviderEGGpt4o')"
          />
          <p class="text-xs text-muted-foreground">
            {{ t('ui.defaultsToTheSelectedModelIdOverrideForPrivateModels') }}
          </p>
        </div>
        <div
          v-if="modelSupportsEmbedding(selectedGlobalModel)"
          class="rounded-lg border border-border/60 bg-muted/20 px-3 py-2"
        >
          <div class="text-sm font-medium">
            Embedding
          </div>
          <p class="text-xs text-muted-foreground">
            {{ t('ui.thisModelInheritsGlobalEmbeddingMetadataAndIsNotTreated') }}
          </p>
        </div>
      </div>

      <div
        v-else
        class="rounded-lg border bg-muted/30 p-4"
      >
        <p class="font-semibold text-lg">
          {{ editingModel.global_model_display_name || editingModel.provider_model_name }}
        </p>
        <p class="text-sm text-muted-foreground font-mono">
          {{ editingModel.provider_model_name }}
        </p>
        <Badge
          v-if="modelSupportsEmbedding(editingModel)"
          variant="secondary"
          class="mt-2 text-xs"
        >
          Embedding
        </Badge>
      </div>

      <div class="rounded-lg border border-border/60 bg-muted/20 px-3 py-2 flex items-start gap-2">
        <Checkbox
          :checked="imageEnabled"
          class="mt-0.5"
          @update:checked="form.caps.supports_image_generation = $event === true"
        />
        <div class="space-y-1">
          <div class="text-sm font-medium">
            {{ t('ui.imageModel') }}
          </div>
          <p class="text-xs text-muted-foreground">
            {{ t('ui.enableImageOutputBillingAndShowTheSizeQualityPricing') }}
          </p>
        </div>
      </div>

      <ModelBillingSection
        ref="billingSection"
        :billing-mode="billingMode"
        :tiered-pricing="tieredPricing"
        :price-per-request="form.price_per_request"
        :auto-fill-missing-cache-prices="!editingModel && manual"
        :show-image-pricing="imageEnabled"
        :request-price-placeholder="t('ui.leaveEmptyToUseGlobalModelDefaults')"
        :request-price-hint="t('ui.chargeAFixedAmountPerApiRequestInheritsGlobalModel')"
        @update:billing-mode="setBillingMode"
        @update:tiered-pricing="tieredPricing = $event"
        @update:price-per-request="form.price_per_request = parseNumberInput($event, { allowFloat: true })"
      />
    </form>

    <template #footer>
      <Button
        variant="outline"
        @click="!submitting && emit('update:open', false)"
      >
        {{ t('common.cancel') }}
      </Button>
      <Button
        :disabled="submitting || !canSubmit"
        @click="handleSubmit"
      >
        <Loader2
          v-if="submitting"
          class="w-4 h-4 mr-2 animate-spin"
        />
        {{ editingModel ? t('ui.save') : t('ui.add') }}
      </Button>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Layers, Loader2, SquarePen } from 'lucide-vue-next'
import { useI18n } from '@/i18n'
import { parseApiError } from '@/utils/errorParser'
import { Badge, Button, Checkbox, Dialog, Input, Label, Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui'
import { useToast } from '@/composables/useToast'
import { parseNumberInput } from '@/utils/form'
import { createModel, getProviderModels, updateModel } from '@/api/endpoints/models'
import { createGlobalModel, getGlobalModel, listGlobalModels, type GlobalModelResponse } from '@/api/global-models'
import ModelBillingSection from '@/features/models/components/ModelBillingSection.vue'
import { tieredPricingHasImageOutputPricing } from '@/features/models/utils/tiered-pricing'
import type { Model, ProviderTieredPricingConfig, TieredPricingConfig } from '@/api/endpoints'
import {
  buildProviderTieredPricingOverride, mergeProviderTieredPricingForEditing, modelSupportsEmbedding, modelSupportsImageGeneration,
} from './provider-model-form-helpers'

const props = withDefaults(defineProps<{
  open: boolean
  providerId: string
  providerName?: string
  editingModel?: Model | null
}>(), { providerName: '', editingModel: null })

const emit = defineEmits<{ 'update:open': [value: boolean]; saved: [] }>()

const { t } = useI18n()
const { error: showError, success: showSuccess } = useToast()

const CAPABILITIES = ['vision', 'function_calling', 'streaming', 'extended_thinking', 'image_generation'] as const
type Caps = Partial<Record<`supports_${typeof CAPABILITIES[number]}`, boolean>>

const billingSection = ref<InstanceType<typeof ModelBillingSection> | null>(null)
const submitting = ref(false)
const loadingGlobalModels = ref(false)
const globalModels = ref<GlobalModelResponse[]>([])
const manual = ref(false)
const billingMode = ref('token')
const blankForm = () => ({
  global_model_id: '', provider_model_name: '', manual_name: '', manual_display_name: '',
  price_per_request: undefined as number | undefined, is_active: true, caps: {} as Caps,
})
const form = ref(blankForm())
const tieredPricing = ref<TieredPricingConfig | null>(null)
/** Pricing as loaded, so only edited values become Provider overrides. */
const snapshot = ref<{ json: string; editor: TieredPricingConfig | null; provider: ProviderTieredPricingConfig | null; price?: number } | null>(null)

const manualFields = computed(() => [
  { id: 'manual-global-model-name', key: 'manual_name', label: t('ui.modelId5f9dbab'), placeholder: t('ui.eGGpt4oMini') },
  { id: 'manual-global-model-display-name', key: 'manual_display_name', label: t('ui.displayName'), placeholder: t('ui.defaultsToModelId') },
] as const)
const selectedGlobalModel = computed(() => globalModels.value.find(model => model.id === form.value.global_model_id) ?? null)
// Capability flags are passed through untouched; only image generation is editable here.
const imageEnabled = computed(() => form.value.caps.supports_image_generation
  ?? (modelSupportsImageGeneration(props.editingModel ?? selectedGlobalModel.value) || tieredPricingHasImageOutputPricing(tieredPricing.value)))
const pricingModified = computed(() => !!snapshot.value && JSON.stringify(tieredPricing.value) !== snapshot.value.json)
const priceModified = computed(() => form.value.price_per_request !== snapshot.value?.price)
const canSubmit = computed(() => !!props.editingModel || (!!form.value.provider_model_name.trim()
  && (manual.value ? !!form.value.manual_name.trim() : !!form.value.global_model_id)))

function setSnapshot(pricing: TieredPricingConfig | null, provider: ProviderTieredPricingConfig | null, price: number | undefined) {
  tieredPricing.value = pricing && JSON.parse(JSON.stringify(pricing))
  snapshot.value = { json: JSON.stringify(tieredPricing.value), editor: pricing && JSON.parse(JSON.stringify(pricing)), provider, price }
  form.value.price_per_request = price
  billingMode.value = imageEnabled.value ? 'image' : price !== undefined ? 'request' : 'token'
}

function setBillingMode(mode: string) {
  billingMode.value = mode
  if (mode === 'image') form.value.caps.supports_image_generation = true
}

function selectGlobalModel(id: string) {
  const model = globalModels.value.find(item => item.id === id)
  form.value.caps = {}
  form.value.global_model_id = id
  form.value.provider_model_name = model?.name || form.value.provider_model_name
  setSnapshot(model?.default_tiered_pricing ?? null, null, model?.default_price_per_request ?? undefined)
}

function syncManualName(name: string) {
  if (!form.value.provider_model_name.trim()) form.value.provider_model_name = name.trim()
  if (!form.value.manual_display_name.trim()) form.value.manual_display_name = name.trim()
}

watch(() => props.open, async (open) => {
  if (!open) return
  form.value = blankForm()
  tieredPricing.value = null
  snapshot.value = null
  globalModels.value = []
  manual.value = false
  billingMode.value = 'token'
  const model = props.editingModel
  if (!model) return loadGlobalModels()
  form.value.global_model_id = model.global_model_id || ''
  form.value.provider_model_name = model.provider_model_name || ''
  form.value.caps = Object.fromEntries(CAPABILITIES.map(cap => [`supports_${cap}`, model[`supports_${cap}`] ?? undefined]))
  form.value.is_active = model.is_active
  const providerPricing = model.tiered_pricing ? JSON.parse(JSON.stringify(model.tiered_pricing)) as ProviderTieredPricingConfig : null
  let globalDefault = providerPricing ? null : model.effective_tiered_pricing
  if (providerPricing && model.global_model_id) {
    try {
      globalDefault = (await getGlobalModel(model.global_model_id)).default_tiered_pricing
    } catch (err: unknown) {
      if (!providerPricing.tiers?.length) showError(parseApiError(err, t('ui.failedToLoadGlobalModelDefaultPricing')), t('ui.error'))
    }
  }
  const fallback = model.effective_tiered_pricing?.tiers?.length ? model.effective_tiered_pricing as TieredPricingConfig : null
  setSnapshot(
    mergeProviderTieredPricingForEditing(globalDefault, providerPricing) || fallback,
    providerPricing,
    model.effective_price_per_request ?? model.price_per_request ?? undefined,
  )
})

/** Lists active global models not yet linked to this provider. */
async function loadGlobalModels() {
  loadingGlobalModels.value = true
  try {
    const [{ models }, linked] = await Promise.all([listGlobalModels({ limit: 1000, is_active: true }), getProviderModels(props.providerId)])
    const linkedIds = new Set(linked.map(model => model.global_model_id))
    globalModels.value = (models || []).filter(model => !linkedIds.has(model.id))
  } catch (err: unknown) {
    showError(parseApiError(err, t('ui.failedToLoadModelList')), t('ui.error'))
  } finally {
    loadingGlobalModels.value = false
  }
}

async function handleSubmit() {
  if (submitting.value) return
  if (!canSubmit.value) {
    return showError(manual.value ? t('ui.enterTheModelIdAndProviderModelName') : t('ui.selectAModelAndEnterItsProviderModelName'), t('ui.error'))
  }
  const pricingError = billingSection.value?.getValidationError()
  if (pricingError) return showError(pricingError, t('ui.invalidPricingConfiguration'))

  submitting.value = true
  try {
    const finalPricing = billingSection.value?.getFinalPricing() ?? tieredPricing.value
    const override = pricingModified.value
      ? buildProviderTieredPricingOverride(finalPricing, snapshot.value?.editor ?? null, snapshot.value?.provider)
      : null
    const shared = { ...form.value.caps, is_active: form.value.is_active }
    if (props.editingModel) {
      await updateModel(props.providerId, props.editingModel.id, {
        ...(pricingModified.value ? { tiered_pricing: override } : {}),
        ...(priceModified.value ? { price_per_request: form.value.price_per_request ?? null } : {}),
        ...shared,
      })
      showSuccess(t('ui.modelConfigurationUpdated'))
    } else {
      const globalModel = manual.value ? await createManualGlobalModel(finalPricing) : selectedGlobalModel.value
      if (!globalModel) return showError(t('ui.selectAModelOrSwitchToManualEntryAndEnter'), t('ui.error'))
      // A manually created global model already carries the entered pricing, so nothing is overridden.
      await createModel(props.providerId, {
        global_model_id: globalModel.id,
        provider_model_name: form.value.provider_model_name.trim(),
        tiered_pricing: !manual.value && pricingModified.value && override ? override : undefined,
        price_per_request: !manual.value && priceModified.value ? form.value.price_per_request : undefined,
        ...shared,
      })
      showSuccess(t('ui.modelAdded'))
    }
    emit('update:open', false)
    emit('saved')
  } catch (err: unknown) {
    showError(parseApiError(err, props.editingModel ? t('update.error.updateFailed') : t('ui.failedToAdd')), t('ui.error'))
  } finally {
    submitting.value = false
  }
}

function createManualGlobalModel(pricing: TieredPricingConfig | null) {
  const name = form.value.manual_name.trim()
  const capabilities = CAPABILITIES.filter(cap => form.value.caps[`supports_${cap}`] === true)
  return createGlobalModel({
    name,
    display_name: form.value.manual_display_name.trim() || name,
    default_price_per_request: form.value.price_per_request,
    default_tiered_pricing: pricing || { tiers: [{ up_to: null, input_price_per_1m: 0, output_price_per_1m: 0 }] },
    supported_capabilities: capabilities.length ? [...capabilities] : undefined,
    is_active: true,
  })
}
</script>
