<template>
  <Dialog
    :model-value="open"
    :title="isEditing ? t('ui.editModelConfiguration') : t('ui.addModel')"
    :description="isEditing ? t('ui.editModelPricing') : t('ui.addAModelImplementationToThisProvider')"
    :icon="isEditing ? SquarePen : Layers"
    size="xl"
    @update:model-value="handleClose"
  >
    <form
      class="space-y-4"
      @submit.prevent="handleSubmit"
    >
      <!-- 添加模式：选择或手动创建本地全局模型 -->
      <div
        v-if="!isEditing"
        class="space-y-3"
      >
        <div class="flex items-center justify-between gap-3">
          <Label for="global-model">{{ t('ui.selectAnExistingModelOrAddOneManually') }}</Label>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            class="h-7 px-2 text-xs"
            @click="manualGlobalModelMode = !manualGlobalModelMode"
          >
            {{ manualGlobalModelMode ? t('ui.selectExistingModel') : t('ui.addManually') }}
          </Button>
        </div>
        <div
          v-if="!manualGlobalModelMode"
          class="space-y-2"
        >
          <Select
            :model-value="form.global_model_id"
            :disabled="loadingGlobalModels"
            @update:model-value="handleGlobalModelSelect"
          >
            <SelectTrigger class="w-full">
              <SelectValue :placeholder="loadingGlobalModels ? t('common.loading') : t('ui.selectAModel')" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem
                v-for="model in availableGlobalModels"
                :key="model.id"
                :value="model.id"
              >
                {{ model.display_name }} ({{ model.name }})
              </SelectItem>
            </SelectContent>
          </Select>
        </div>
        <div
          v-else
          class="rounded-lg border border-border/60 bg-muted/20 p-3 space-y-3"
        >
          <div class="grid grid-cols-2 gap-3">
            <div class="space-y-1.5">
              <Label
                for="manual-global-model-name"
                class="text-xs"
              >{{ t('ui.modelId5f9dbab') }}</Label>
              <Input
                id="manual-global-model-name"
                v-model="form.manual_global_model_name"
                :placeholder="t('ui.eGGpt4oMini')"
                @update:model-value="syncManualProviderName"
              />
            </div>
            <div class="space-y-1.5">
              <Label
                for="manual-global-model-display-name"
                class="text-xs"
              >{{ t('ui.displayName') }}</Label>
              <Input
                id="manual-global-model-display-name"
                v-model="form.manual_global_model_display_name"
                :placeholder="t('ui.defaultsToModelId')"
              />
            </div>
          </div>
          <p class="text-xs text-muted-foreground">
            {{ t('ui.ifTheModelCatalogIsUnavailableEnterAModelId') }}
          </p>
        </div>
        <p
          v-if="availableGlobalModels.length === 0 && !loadingGlobalModels && !manualGlobalModelMode"
          class="text-xs text-muted-foreground"
        >
          {{ t('ui.noLocalGlobalModelsAvailableSwitchToManualEntryTo') }}
        </p>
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
          v-if="selectedGlobalModelSupportsEmbedding"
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

      <!-- 编辑模式：显示模型信息 -->
      <div
        v-else
        class="rounded-lg border bg-muted/30 p-4"
      >
        <div class="flex items-start justify-between">
          <div>
            <p class="font-semibold text-lg">
              {{ editingModel?.global_model_display_name || editingModel?.provider_model_name }}
            </p>
            <p class="text-sm text-muted-foreground font-mono">
              {{ editingModel?.provider_model_name }}
            </p>
            <Badge
              v-if="editingModelSupportsEmbedding"
              variant="secondary"
              class="mt-2 text-xs"
            >
              Embedding
            </Badge>
          </div>
        </div>
      </div>

      <div class="rounded-lg border border-border/60 bg-muted/20 px-3 py-2">
        <div class="flex items-start gap-2">
          <Checkbox
            :checked="isImageGenerationEnabled"
            class="mt-0.5"
            @update:checked="setImageGenerationEnabled"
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
      </div>

      <!-- 价格配置 -->
      <ModelBillingSection
        ref="billingSectionRef"
        :billing-mode="billingMode"
        :tiered-pricing="tieredPricing"
        :price-per-request="form.price_per_request"
        :auto-fill-missing-cache-prices="autoFillMissingCachePrices"
        :show-image-pricing="isImageGenerationEnabled"
        :request-price-placeholder="t('ui.leaveEmptyToUseGlobalModelDefaults')"
        :request-price-hint="t('ui.chargeAFixedAmountPerApiRequestInheritsGlobalModel')"
        @update:billing-mode="handleBillingModeChange"
        @update:tiered-pricing="tieredPricing = $event"
        @update:price-per-request="updatePricePerRequest"
      />
    </form>

    <template #footer>
      <Button
        variant="outline"
        @click="handleClose(false)"
      >
        {{ t('common.cancel') }}
      </Button>
      <Button
        :disabled="submitting || (!isEditing && !canSubmitCreate)"
        @click="handleSubmit"
      >
        <Loader2
          v-if="submitting"
          class="w-4 h-4 mr-2 animate-spin"
        />
        {{ isEditing ? t('ui.save') : t('ui.add') }}
      </Button>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { useI18n } from '@/i18n'

import { ref, computed, watch } from 'vue'
import { parseApiError } from '@/utils/errorParser'
import { Loader2, Layers, SquarePen } from 'lucide-vue-next'
import {
  Dialog,
  Button,
  Input,
  Label,
  Select,
  SelectTrigger,
  SelectValue,
  SelectContent,
  SelectItem,
  Badge,
  Checkbox,
} from '@/components/ui'
import { useToast } from '@/composables/useToast'
import { parseNumberInput } from '@/utils/form'
import { createModel, updateModel, getProviderModels } from '@/api/endpoints/models'
import {
  createGlobalModel,
  getGlobalModel,
  listGlobalModels,
  type GlobalModelResponse,
} from '@/api/global-models'
import ModelBillingSection from '@/features/models/components/ModelBillingSection.vue'
import { tieredPricingHasImageOutputPricing } from '@/features/models/utils/tiered-pricing'
import type {
  Model,
  ProviderTieredPricingConfig,
  TieredPricingConfig,
} from '@/api/endpoints'
import {
  buildProviderTieredPricingOverride,
  buildProviderModelCreatePayload,
  buildProviderModelUpdatePayload,
  mergeProviderTieredPricingForEditing,
  modelSupportsEmbedding,
} from './provider-model-form-helpers'

interface Props {
  open: boolean
  providerId: string
  providerName?: string
  editingModel?: Model | null
}

const props = withDefaults(defineProps<Props>(), {
  providerName: '',
  editingModel: null
})

const emit = defineEmits<{
  'update:open': [value: boolean]
  'saved': []
}>()

const { t } = useI18n()

const { error: showError, success: showSuccess } = useToast()

const billingSectionRef = ref<InstanceType<typeof ModelBillingSection> | null>(null)

const isEditing = computed(() => !!props.editingModel)

const selectedGlobalModel = computed(() => {
  return availableGlobalModels.value.find(model => model.id === form.value.global_model_id) || null
})

const selectedGlobalModelSupportsEmbedding = computed(() => modelSupportsEmbedding(selectedGlobalModel.value))
const selectedGlobalModelSupportsImageGeneration = computed(() => modelSupportsImageGeneration(selectedGlobalModel.value))
const editingModelSupportsEmbedding = computed(() => {
  return props.editingModel?.effective_supports_embedding === true
    || modelSupportsEmbedding(props.editingModel)
})
const editingModelSupportsImageGeneration = computed(() => {
  return props.editingModel?.effective_supports_image_generation === true
    || modelSupportsImageGeneration(props.editingModel)
})

const isImageGenerationEnabled = computed(() => {
  if (imageGenerationExplicitOverride.value !== null) {
    return imageGenerationExplicitOverride.value
  }
  if (form.value.supports_image_generation !== undefined) {
    return form.value.supports_image_generation === true
  }
  const supportsImageGeneration = isEditing.value
    ? editingModelSupportsImageGeneration.value
    : selectedGlobalModelSupportsImageGeneration.value
  return supportsImageGeneration || tieredPricingHasImageOutputPricing(tieredPricing.value)
})

// 表单状态
const submitting = ref(false)
const loadingGlobalModels = ref(false)
const availableGlobalModels = ref<GlobalModelResponse[]>([])
const manualGlobalModelMode = ref(false)
const billingMode = ref('token')

// 阶梯计费配置
const tieredPricing = ref<TieredPricingConfig | null>(null)
// 跟踪用户是否修改了阶梯配置（用于判断是否提交）
const tieredPricingModified = ref(false)
// 保存原始配置用于比较
const originalTieredPricing = ref<string>('')
const originalEditorTieredPricing = ref<TieredPricingConfig | null>(null)
const originalProviderTieredPricing = ref<ProviderTieredPricingConfig | null>(null)
const pricePerRequestModified = ref(false)
const originalPricePerRequest = ref<number | undefined>(undefined)

const DEFAULT_MANUAL_GLOBAL_MODEL_PRICING: TieredPricingConfig = {
  tiers: [{ up_to: null, input_price_per_1m: 0, output_price_per_1m: 0 }],
}

const createDefaultForm = () => ({
  global_model_id: '',
  provider_model_name: '',
  manual_global_model_name: '',
  manual_global_model_display_name: '',
  price_per_request: undefined as number | undefined,
  supports_vision: undefined as boolean | undefined,
  supports_function_calling: undefined as boolean | undefined,
  supports_streaming: undefined as boolean | undefined,
  supports_extended_thinking: undefined as boolean | undefined,
  supports_image_generation: undefined as boolean | undefined,
  is_active: true,
})

const form = ref(createDefaultForm())
const imageGenerationExplicitOverride = ref<boolean | null>(null)
const autoFillMissingCachePrices = computed(() => !isEditing.value && manualGlobalModelMode.value)

function clonePricing<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T
}

function setPricingSnapshot(
  pricing: TieredPricingConfig | null,
  providerPricing: ProviderTieredPricingConfig | null,
  pricePerRequest: number | undefined,
) {
  tieredPricing.value = pricing ? clonePricing(pricing) : null
  originalEditorTieredPricing.value = tieredPricing.value ? clonePricing(tieredPricing.value) : null
  originalProviderTieredPricing.value = providerPricing
  originalTieredPricing.value = JSON.stringify(tieredPricing.value)
  tieredPricingModified.value = false
  form.value.price_per_request = pricePerRequest
  originalPricePerRequest.value = pricePerRequest
  pricePerRequestModified.value = false
  selectInitialBillingMode()
}

const canSubmitCreate = computed(() => {
  if (isEditing.value) return true
  if (!form.value.provider_model_name.trim()) return false
  if (manualGlobalModelMode.value) return !!form.value.manual_global_model_name.trim()
  return !!form.value.global_model_id
})

// 监听 open 变化
watch(() => props.open, async (newOpen) => {
  if (!newOpen) return
  resetForm()
  if (!props.editingModel) {
    await loadAvailableGlobalModels()
    return
  }
  const m = props.editingModel
  form.value = {
    ...createDefaultForm(),
    global_model_id: m.global_model_id || '',
    provider_model_name: m.provider_model_name || '',
    price_per_request: m.effective_price_per_request ?? m.price_per_request ?? undefined,
    supports_vision: m.supports_vision ?? undefined,
    supports_function_calling: m.supports_function_calling ?? undefined,
    supports_streaming: m.supports_streaming ?? undefined,
    supports_extended_thinking: m.supports_extended_thinking ?? undefined,
    supports_image_generation: m.supports_image_generation ?? undefined,
    is_active: m.is_active,
  }
  const providerPricing = m.tiered_pricing ? clonePricing(m.tiered_pricing) : null
  let globalDefaultPricing = providerPricing ? null : m.effective_tiered_pricing
  if (providerPricing && m.global_model_id) {
    try {
      globalDefaultPricing = (await getGlobalModel(m.global_model_id)).default_tiered_pricing
    } catch (err: unknown) {
      if (!providerPricing.tiers?.length) {
        showError(parseApiError(err, t('ui.failedToLoadGlobalModelDefaultPricing')), t('ui.error'))
      }
    }
  }
  const fallbackEffectivePricing: TieredPricingConfig | null = m.effective_tiered_pricing?.tiers?.length
    ? { ...m.effective_tiered_pricing, tiers: m.effective_tiered_pricing.tiers }
    : null
  const pricing = mergeProviderTieredPricingForEditing(globalDefaultPricing, providerPricing)
    || fallbackEffectivePricing
  setPricingSnapshot(pricing, providerPricing, form.value.price_per_request)
})

// 添加模式：选择全局模型时显示其阶梯计费配置（仅供预览）
watch(() => form.value.global_model_id, (newId) => {
  if (isEditing.value || !newId) return
  const selectedModel = availableGlobalModels.value.find(m => m.id === newId)
  if (selectedModel && !form.value.provider_model_name.trim()) {
    form.value.provider_model_name = selectedModel.name
  }
  setPricingSnapshot(
    selectedModel?.default_tiered_pricing ?? null,
    null,
    selectedModel?.default_price_per_request ?? undefined,
  )
})

// 监听阶梯配置变化，标记为已修改
watch(tieredPricing, (newValue) => {
  if (originalTieredPricing.value) {
    tieredPricingModified.value = JSON.stringify(newValue) !== originalTieredPricing.value
  }
}, { deep: true })

// 重置表单
function resetForm() {
  imageGenerationExplicitOverride.value = null
  form.value = createDefaultForm()
  tieredPricing.value = null
  tieredPricingModified.value = false
  originalTieredPricing.value = ''
  originalEditorTieredPricing.value = null
  originalProviderTieredPricing.value = null
  pricePerRequestModified.value = false
  originalPricePerRequest.value = undefined
  availableGlobalModels.value = []
  manualGlobalModelMode.value = false
  billingMode.value = 'token'
}

function updatePricePerRequest(value: string | number) {
  form.value.price_per_request = parseNumberInput(value, { allowFloat: true })
  pricePerRequestModified.value = form.value.price_per_request !== originalPricePerRequest.value
}

function handleBillingModeChange(mode: string) {
  billingMode.value = mode
  if (mode === 'image' && !isImageGenerationEnabled.value) {
    setImageGenerationEnabled(true)
  }
}

function selectInitialBillingMode() {
  if (isImageGenerationEnabled.value) {
    billingMode.value = 'image'
  } else if (form.value.price_per_request !== undefined) {
    billingMode.value = 'request'
  } else {
    billingMode.value = 'token'
  }
}

function handleGlobalModelSelect(value: string) {
  imageGenerationExplicitOverride.value = null
  form.value.supports_image_generation = undefined
  form.value.global_model_id = value
  const selectedModel = availableGlobalModels.value.find(model => model.id === value)
  form.value.provider_model_name = selectedModel?.name || form.value.provider_model_name
}

function modelSupportsImageGeneration(model: {
  supported_capabilities?: string[] | null
  supports_image_generation?: boolean | null
  effective_supports_image_generation?: boolean | null
  default_tiered_pricing?: TieredPricingConfig | null
  tiered_pricing?: ProviderTieredPricingConfig | null
  effective_tiered_pricing?: ProviderTieredPricingConfig | null
  config?: Record<string, unknown> | null
} | null | undefined): boolean {
  if (!model) return false
  if (model.effective_supports_image_generation === true) return true
  if (model.supports_image_generation === true) return true
  const config = model.config || {}
  return model.supported_capabilities?.includes('image_generation') === true
    || config.image_generation === true
    || config.model_type === 'image'
    || (Array.isArray(config.api_formats) && config.api_formats.some((format) => String(format).endsWith(':image')))
    || tieredPricingHasImageOutputPricing(model.default_tiered_pricing)
    || tieredPricingHasImageOutputPricing(model.tiered_pricing)
    || tieredPricingHasImageOutputPricing(model.effective_tiered_pricing)
}

function setImageGenerationEnabled(value: boolean | 'indeterminate') {
  const enabled = value === true
  imageGenerationExplicitOverride.value = enabled
  form.value.supports_image_generation = enabled
}

function syncManualProviderName(value: string | number) {
  const modelName = String(value || '').trim()
  if (!form.value.provider_model_name.trim()) {
    form.value.provider_model_name = modelName
  }
  if (!form.value.manual_global_model_display_name.trim()) {
    form.value.manual_global_model_display_name = modelName
  }
}

async function createManualGlobalModel(finalTieredPricing: TieredPricingConfig | null): Promise<GlobalModelResponse> {
  const modelName = form.value.manual_global_model_name.trim()
  const displayName = form.value.manual_global_model_display_name.trim() || modelName
  const supportedCapabilities = [
    form.value.supports_vision === true ? 'vision' : null,
    form.value.supports_function_calling === true ? 'function_calling' : null,
    form.value.supports_streaming === true ? 'streaming' : null,
    form.value.supports_extended_thinking === true ? 'extended_thinking' : null,
    form.value.supports_image_generation === true ? 'image_generation' : null,
  ].filter((capability): capability is string => capability !== null)

  return createGlobalModel({
    name: modelName,
    display_name: displayName,
    default_price_per_request: form.value.price_per_request,
    default_tiered_pricing: finalTieredPricing || DEFAULT_MANUAL_GLOBAL_MODEL_PRICING,
    supported_capabilities: supportedCapabilities.length ? supportedCapabilities : undefined,
    is_active: true,
  })
}

// 加载可用的全局模型（排除已添加的）
async function loadAvailableGlobalModels() {
  loadingGlobalModels.value = true
  try {
    const [globalModelsResponse, existingModels] = await Promise.all([
      listGlobalModels({ limit: 1000, is_active: true }),
      getProviderModels(props.providerId)
    ])
    const allGlobalModels = globalModelsResponse.models || []

    // 获取当前 provider 已添加的模型的 global_model_id 列表
    const existingGlobalModelIds = new Set(
      existingModels.map((m: Model) => m.global_model_id)
    )

    // 过滤掉已添加的模型
    availableGlobalModels.value = allGlobalModels.filter(
      (gm: GlobalModelResponse) => !existingGlobalModelIds.has(gm.id)
    )
  } catch (err: unknown) {
    showError(parseApiError(err, t('ui.failedToLoadModelList')), t('ui.error'))
  } finally {
    loadingGlobalModels.value = false
  }
}

// 关闭对话框
function handleClose(value: boolean) {
  if (!submitting.value) {
    emit('update:open', value)
  }
}

// 提交表单
async function handleSubmit() {
  if (submitting.value) return
  if (!isEditing.value && !canSubmitCreate.value) {
    showError(manualGlobalModelMode.value ? t('ui.enterTheModelIdAndProviderModelName') : t('ui.selectAModelAndEnterItsProviderModelName'), t('ui.error'))
    return
  }

  const pricingValidationError = billingSectionRef.value?.getValidationError()
  if (pricingValidationError) {
    showError(pricingValidationError, t('ui.invalidPricingConfiguration'))
    return
  }

  submitting.value = true
  try {
    // 获取包含自动计算缓存价格的最终数据
    const finalTieredPricing = billingSectionRef.value?.getFinalPricing() ?? tieredPricing.value
    const providerTieredPricingOverride = tieredPricingModified.value
      ? buildProviderTieredPricingOverride(
          finalTieredPricing,
          originalEditorTieredPricing.value,
          originalProviderTieredPricing.value,
        )
      : null
    const sharedCapabilities = {
      supportsVision: form.value.supports_vision,
      supportsFunctionCalling: form.value.supports_function_calling,
      supportsStreaming: form.value.supports_streaming,
      supportsExtendedThinking: form.value.supports_extended_thinking,
      supportsImageGeneration: form.value.supports_image_generation,
      isActive: form.value.is_active,
    }

    if (isEditing.value && props.editingModel) {
      await updateModel(props.providerId, props.editingModel.id, buildProviderModelUpdatePayload({
        finalTieredPricing: providerTieredPricingOverride,
        tieredPricingModified: tieredPricingModified.value,
        pricePerRequest: form.value.price_per_request,
        pricePerRequestModified: pricePerRequestModified.value,
        ...sharedCapabilities,
      }))
      showSuccess(t('ui.modelConfigurationUpdated'))
    } else {
      const selectedModel = manualGlobalModelMode.value
        ? await createManualGlobalModel(finalTieredPricing)
        : availableGlobalModels.value.find(m => m.id === form.value.global_model_id)
      if (!selectedModel) {
        showError(t('ui.selectAModelOrSwitchToManualEntryAndEnter'), t('ui.error'))
        return
      }
      await createModel(props.providerId, buildProviderModelCreatePayload({
        globalModelId: selectedModel.id,
        providerModelName: form.value.provider_model_name.trim(),
        finalTieredPricing: providerTieredPricingOverride,
        tieredPricingModified: manualGlobalModelMode.value ? false : tieredPricingModified.value,
        pricePerRequest: manualGlobalModelMode.value ? undefined : form.value.price_per_request,
        pricePerRequestModified: manualGlobalModelMode.value ? false : pricePerRequestModified.value,
        ...sharedCapabilities,
      }))
      showSuccess(t('ui.modelAdded'))
    }
    emit('update:open', false)
    emit('saved')
  } catch (err: unknown) {
    showError(parseApiError(err, isEditing.value ? t('update.error.updateFailed') : t('ui.failedToAdd')), t('ui.error'))
  } finally {
    submitting.value = false
  }
}

</script>
