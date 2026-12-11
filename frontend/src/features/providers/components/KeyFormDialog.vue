<template>
  <Dialog
    :model-value="open"
    :title="isEditMode ? t('ui.editKey') : t('guide.nav.concepts.addKey')"
    :description="isEditMode ? t('ui.modifyApiKeyConfiguration') : t('ui.addANewApiKeyForTheProvider')"
    :icon="isEditMode ? SquarePen : Key"
    size="xl"
    @update:model-value="handleDialogUpdate"
  >
    <form
      class="space-y-3"
      autocomplete="off"
      @submit.prevent="handleSave"
    >
      <div class="grid grid-cols-2 gap-3">
        <div>
          <Label :for="`key-name-${nonce}`">{{ t('ui.keyName18ae866') }}</Label>
          <Input
            :id="`key-name-${nonce}`"
            v-model="form.name"
            :name="`key-name-field-${nonce}`"
            required
            :placeholder="t('ui.examplePrimaryKeyBackupKey1')"
            maxlength="100"
            v-bind="NO_AUTOFILL"
          />
        </div>
        <div>
          <Label :for="`auth-type-${nonce}`">{{ t('lite.text80eff2f3') }}</Label>
          <Select v-model="form.auth_type">
            <SelectTrigger :id="`auth-type-${nonce}`">
              <SelectValue :placeholder="t('ui.selectAuthType')" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem
                v-for="(label, value) in AUTH_TYPES"
                :key="value"
                :value="value"
              >
                {{ label }}
              </SelectItem>
            </SelectContent>
          </Select>
        </div>
        <div class="col-span-2">
          <Label :for="`api-key-${nonce}`">
            {{ form.auth_type === 'bearer' ? AUTH_TYPES.bearer : t('nav.apiKeys') }}
          </Label>
          <Input
            :id="`api-key-${nonce}`"
            v-model="form.api_key"
            :name="`api-key-field-${nonce}`"
            masked
            :required="false"
            :placeholder="editingKey ? editingKey.api_key_masked : form.auth_type === 'bearer' ? 'token-...' : 'sk-...'"
          />
          <p
            v-if="editingKey"
            class="text-xs text-muted-foreground mt-1"
          >
            {{ t('ui.leaveEmptyToKeepUnchanged4527d95') }}
          </p>
        </div>
      </div>

      <div>
        <Label for="note">{{ t('ui.notes') }}</Label>
        <Input
          id="note"
          v-model="form.note"
          :placeholder="t('ui.optionalNotes')"
        />
      </div>

      <div v-if="selectableFormats.length > 0">
        <div class="flex items-center gap-1 mb-1.5">
          <Label>{{ t('ui.supportedApiFormats409848f') }}</Label>
          <HelpHint
            :label="t('ui.supportedApiFormats409848f')"
            :text="t('lite.text530b5416')"
          />
        </div>
        <div class="flex flex-col gap-1.5">
          <div
            v-for="format in selectableFormats"
            :key="format"
            class="flex items-center gap-1.5 rounded-md border px-2 py-1.5 transition-colors cursor-pointer"
            :class="form.api_formats.includes(format) ? 'bg-primary/5 border-primary/30' : 'bg-muted/30 border-border hover:border-muted-foreground/30'"
            @click="toggleFormat(format)"
          >
            <span
              class="w-4 h-4 rounded border flex items-center justify-center text-xs shrink-0"
              :class="form.api_formats.includes(format) ? 'bg-primary border-primary text-primary-foreground' : 'border-muted-foreground/30'"
            >{{ form.api_formats.includes(format) ? '✓' : '' }}</span>
            <span
              class="text-sm"
              :class="form.api_formats.includes(format) ? 'text-primary' : 'text-muted-foreground'"
            >{{ formatApiFormat(format) }}</span>
          </div>
        </div>
      </div>

      <div class="grid grid-cols-4 gap-3">
        <div
          v-for="field in NUMBER_FIELDS"
          :key="field.key"
        >
          <Label
            :for="field.key"
            class="text-xs"
          >{{ t(field.label) }}</Label>
          <Input
            :id="field.key"
            :model-value="form[field.key] ?? ''"
            type="number"
            :min="field.min"
            :max="field.max"
            :placeholder="field.placeholder && t(field.placeholder)"
            class="h-8"
            @update:model-value="setNumber(field, $event)"
          />
          <p class="text-xs text-muted-foreground mt-0.5">
            {{ t(field.hint) }}
          </p>
        </div>
      </div>

      <div class="space-y-3 py-2 px-3 rounded-md border border-border/60 bg-muted/30">
        <div class="flex items-center justify-between">
          <div class="space-y-0.5">
            <Label class="text-sm font-medium">{{ t('ui.autoFetchUpstreamModels') }}</Label>
            <p class="text-xs text-muted-foreground">
              {{ t('ui.periodicallyUpdateUpstreamModelsForUseWithModelMapping') }}
            </p>
            <p
              v-if="autoFetchWarning"
              class="text-xs text-amber-600 dark:text-amber-400"
            >
              {{ autoFetchWarning }}
            </p>
          </div>
          <Switch v-model="form.auto_fetch_models" />
        </div>
        <div
          v-if="form.auto_fetch_models"
          class="space-y-2 pt-2 border-t border-border/40"
        >
          <div class="grid grid-cols-2 gap-3">
            <div
              v-for="rule in PATTERN_FIELDS"
              :key="rule.key"
            >
              <Label class="text-xs">{{ t(rule.label) }}</Label>
              <Input
                v-model="form[rule.key]"
                :placeholder="rule.key === 'include' ? t('ui.gptClaudeLeaveEmptyToIncludeAll') : '*-preview, *-beta'"
                class="h-8 text-sm"
              />
            </div>
          </div>
          <p class="text-xs text-muted-foreground">
            {{ t('ui.commaSeparatedSupportsAndWildcardsCaseInsensitive') }}
          </p>
        </div>
      </div>
    </form>

    <template #footer>
      <Button
        variant="outline"
        @click="handleCancel"
      >
        {{ t('common.cancel') }}
      </Button>
      <Button
        :disabled="saving || !form.name.trim() || form.api_formats.length === 0"
        @click="handleSave"
      >
        {{ saving ? (isEditMode ? t('ui.saving') : t('ui.adding')) : (isEditMode ? t('ui.save') : t('ui.add')) }}
      </Button>
    </template>
  </Dialog>
</template>

<script setup lang="ts">
import { ref, computed, watch } from 'vue'
import { Key, SquarePen } from 'lucide-vue-next'
import { Dialog, Button, Input, Label, Switch, Select, SelectTrigger, SelectValue, SelectContent, SelectItem } from '@/components/ui'
import HelpHint from '@/components/common/HelpHint.vue'
import { useToast } from '@/composables/useToast'
import { useFormDialog } from '@/composables/useFormDialog'
import { useI18n, type MessageKey } from '@/i18n'
import { parseApiError } from '@/utils/errorParser'
import { parseNumberInput, parseNullableNumberInput } from '@/utils/form'
import { addProviderKey, updateProviderKey, sortApiFormats, type EndpointAPIKey, type ProviderEndpoint } from '@/api/endpoints'
import { formatApiFormat, normalizeApiFormatAlias } from '@/api/endpoints/types/api-format'

const props = defineProps<{
  open: boolean
  endpoint: ProviderEndpoint | null
  editingKey: EndpointAPIKey | null
  providerId: string | null
  availableApiFormats: string[]
}>()

const emit = defineEmits<{ close: [], saved: [key: EndpointAPIKey] }>()

const { t, locale } = useI18n()
const { success, error: showError } = useToast()

type NumberKey = 'internal_priority' | 'rpm_limit' | 'concurrent_limit' | 'cache_ttl_minutes' | 'max_probe_interval_minutes'
interface NumberField { key: NumberKey, label: MessageKey, hint: MessageKey, min: number, max?: number, placeholder?: MessageKey, fallback?: number }

/** `fallback` marks required numbers; without it an empty input means null (adaptive / unlimited). */
const NUMBER_FIELDS: NumberField[] = [
  { key: 'internal_priority', label: 'ui.priority565d646', hint: 'ui.lowerValuesHaveHigherPriority', min: 0, fallback: 10 },
  { key: 'rpm_limit', label: 'ui.rpmLimit50b7143', hint: 'ui.leaveEmptyForAdaptive', min: 1, max: 10000, placeholder: 'ui.adaptive' },
  { key: 'concurrent_limit', label: 'ui.concurrentRequestLimit', hint: 'ui.leaveEmptyOrEnter0ForNoLimit', min: 0, placeholder: 'ui.noRestriction' },
  { key: 'cache_ttl_minutes', label: 'ui.cacheTtld8a1617', hint: 'ui.minutes0Disables', min: 0, max: 60, fallback: 5 },
  { key: 'max_probe_interval_minutes', label: 'ui.circuitProbe', hint: 'ui.minutes032', min: 0, max: 32, fallback: 32 },
]

/** Keeps browsers and password managers from autofilling the key name. */
const NO_AUTOFILL = {
  autocomplete: 'off', autocapitalize: 'none', autocorrect: 'off', spellcheck: 'false',
  'data-form-type': 'other', 'data-lpignore': 'true', 'data-1p-ignore': 'true',
}
const AUTH_TYPES = { api_key: 'API Key', bearer: 'Bearer Token' } as const
const PATTERN_FIELDS = [
  { key: 'include', label: 'ui.includeRules' },
  { key: 'exclude', label: 'ui.excludeRules' },
] as const

const newNonce = () => Math.random().toString(36).slice(2, 10)
const nonce = ref(newNonce())
const saving = ref(false)

function blankForm(key: EndpointAPIKey | null = null) {
  return {
    name: key?.name ?? '',
    api_key: '',
    auth_type: (key?.auth_type?.trim().toLowerCase() === 'bearer' ? 'bearer' : 'api_key') as 'api_key' | 'bearer',
    api_formats: key ? sanitizeFormats(key.api_formats || []) : defaultFormats(),
    rate_multipliers: { ...(key?.rate_multipliers || {}) } as Record<string, number>,
    // null = adaptive / unlimited; undefined = keep the server value
    rpm_limit: key?.rpm_limit ?? undefined as number | null | undefined,
    concurrent_limit: key?.concurrent_limit ?? undefined as number | null | undefined,
    internal_priority: key?.internal_priority ?? 10,
    cache_ttl_minutes: key?.cache_ttl_minutes ?? 5,
    max_probe_interval_minutes: key?.max_probe_interval_minutes ?? 32,
    note: key?.note || '',
    auto_fetch_models: key?.auto_fetch_models ?? false,
    include: (key?.model_include_patterns || []).join(', '),
    exclude: (key?.model_exclude_patterns || []).join(', '),
  }
}

const selectableFormats = computed(() => sortApiFormats(props.availableApiFormats))
const form = ref(blankForm())

function sanitizeFormats(formats: string[]): string[] {
  const normalize = (format: string) => normalizeApiFormatAlias(format).trim().toLowerCase()
  const allowed = new Set(sortApiFormats(props.availableApiFormats).map(normalize))
  return formats.filter(format => allowed.has(normalize(format)))
}

function defaultFormats(): string[] {
  const fromEndpoint = props.endpoint ? sanitizeFormats([props.endpoint.api_format]) : []
  const first = sortApiFormats(props.availableApiFormats)[0]
  return fromEndpoint.length > 0 ? fromEndpoint : first ? [first] : []
}

function setNumber(field: NumberField, value: string | number) {
  const range = { min: field.min, max: field.max }
  const values = form.value as Record<NumberKey, number | null | undefined>
  values[field.key] = field.fallback === undefined
    ? parseNullableNumberInput(value, range)
    : parseNumberInput(value, range) ?? field.fallback
}

function toggleFormat(format: string) {
  const formats = form.value.api_formats
  form.value.api_formats = formats.includes(format) ? formats.filter(f => f !== format) : [...formats, format]
}

const autoFetchWarning = computed(() => {
  const models = props.editingKey?.allowed_models
  if (props.editingKey?.auto_fetch_models || !form.value.auto_fetch_models || !models?.length) return ''
  const en = locale.value === 'en-US'
  const list = models.map(model => (en ? `"${model}"` : `“${model}”`)).join(en ? ', ' : '、')
  return t('providers.migration.thisKeyCurrentlyAllowsTheseef7e31', { value: list })
})

watch([() => props.availableApiFormats, () => props.open], () => {
  if (!props.open) return
  form.value.api_formats = sanitizeFormats(form.value.api_formats)
  if (!props.editingKey && form.value.api_formats.length === 0) form.value.api_formats = defaultFormats()
}, { deep: true, immediate: true })

const { isEditMode, handleDialogUpdate, handleCancel } = useFormDialog({
  isOpen: () => props.open,
  entity: () => props.editingKey,
  isLoading: saving,
  onClose: () => emit('close'),
  loadData: () => resetForm(props.editingKey),
  resetForm: () => resetForm(),
})

function resetForm(key: EndpointAPIKey | null = null) {
  nonce.value = newNonce()
  form.value = blankForm(key)
}

/** Comma-separated patterns, trimmed and de-duplicated; [] clears existing rules on the server. */
const parsePatterns = (text: string) => [...new Set(text.split(',').map(part => part.trim()).filter(Boolean))]

async function handleSave() {
  if (!props.providerId) {
    showError(t('ui.cannotSaveMissingProviderInformation'), t('ui.error'))
    return
  }
  const f = form.value
  f.api_formats = sanitizeFormats(f.api_formats)
  if (f.api_formats.length === 0) {
    showError(t('ui.selectAtLeastOneApiFormat'), t('auth.register.verifyFailed'))
    return
  }

  const { include, exclude, api_key: _secret, rate_multipliers, ...fields } = f
  // keep multipliers only for the formats still selected
  const multipliers = Object.entries(rate_multipliers).filter(([format]) => f.api_formats.includes(format))
  const payload = {
    ...fields,
    rate_multipliers: multipliers.length > 0 ? Object.fromEntries(multipliers) : null,
    model_include_patterns: parsePatterns(include),
    model_exclude_patterns: parsePatterns(exclude),
  }

  saving.value = true
  try {
    const editing = props.editingKey
    if (editing) {
      const updated = await updateProviderKey(editing.id, {
        ...payload,
        // turning auto-fetch off drops the fetched allow-list
        allowed_models: editing.auto_fetch_models && !f.auto_fetch_models ? null : undefined,
        ...(f.api_key.trim() ? { api_key: f.api_key } : {}),
      })
      emit('saved', updated)
      success(t('lite.textd5680cc4'), t('lite.text51991a5d'))
      emit('close')
    } else {
      const created = await addProviderKey(props.providerId, { ...payload, api_key: f.api_key })
      success(t('ui.keyAdded'), t('ui.success'))
      emit('saved', created)
      // stay open for adding the next key
      nonce.value = newNonce()
      f.name = ''
      f.api_key = ''
    }
  } catch (err: unknown) {
    showError(parseApiError(err, t('ui.failedToSaveKey')), t('ui.error'))
  } finally {
    saving.value = false
  }
}
</script>
