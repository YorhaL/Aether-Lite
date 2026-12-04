<template>
  <CardSection
    :title="t('lite.textd36ec292')"
    :description="t('lite.text27b3791b')"
  >
    <template #actions>
      <Button
        size="sm"
        :disabled="loading || !hasChanges"
        @click="$emit('save')"
      >
        {{ loading ? t('ui.saving') : t('ui.save') }}
      </Button>
    </template>

    <div class="grid grid-cols-1 gap-6 md:grid-cols-3">
      <div
        v-for="field in SYSTEM_ADMISSION_POLICY_FIELDS"
        :key="field.key"
      >
        <Label
          :for="`system-admission-${field.key}`"
          class="block text-sm font-medium"
        >
          {{ t(field.labelKey) }} ({{ t(field.unitKey) }})
        </Label>
        <Input
          :id="`system-admission-${field.key}`"
          :model-value="config[field.key]"
          type="number"
          min="0"
          :max="field.max"
          :step="field.step"
          placeholder="0"
          class="mt-1"
          @update:model-value="updateField(field, $event)"
        />
        <p class="mt-1 text-xs text-muted-foreground">
          {{ t('lite.textf648b698') }}
        </p>
      </div>
    </div>
  </CardSection>
</template>

<script setup lang="ts">
import { useI18n } from "@/i18n"
defineProps<{
  config: SystemAdmissionPolicyConfig
  loading: boolean
  hasChanges: boolean
}>()

const emit = defineEmits<{
  save: []
  'update:configValue': [key: SystemAdmissionPolicyConfigKey, value: number]
}>()

const { t } = useI18n()

import { CardSection } from '@/components/layout'
import Button from '@/components/ui/button.vue'
import Input from '@/components/ui/input.vue'
import Label from '@/components/ui/label.vue'
import {
  normalizeSystemAdmissionPolicyValue,
  SYSTEM_ADMISSION_POLICY_FIELDS,
  type SystemAdmissionPolicyConfig,
  type SystemAdmissionPolicyConfigKey,
  type SystemAdmissionPolicyField,
} from './admissionPolicyConfig'

function updateField(field: SystemAdmissionPolicyField, rawValue: unknown) {
  emit('update:configValue', field.key, normalizeSystemAdmissionPolicyValue(field, rawValue))
}
</script>
