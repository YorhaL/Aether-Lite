<template>
  <div
    v-if="modelValue.kind === 'group'"
    class="rounded-md border p-2"
    :class="nested ? 'bg-muted/30 border-dashed' : 'bg-muted/10 border-border'"
  >
    <div class="flex items-center gap-1.5 mb-2">
      <Button
        v-if="!nested"
        variant="ghost"
        size="icon"
        class="h-6 w-6 shrink-0 text-muted-foreground"
        :title="t('ui.useASingleCondition')"
        @click="emit('update:modelValue', conditionLeaf())"
      >
        <ListFilter class="w-3.5 h-3.5" />
      </Button>
      <Select
        :model-value="modelValue.mode"
        @update:model-value="(v: string) => editGroup(g => { g.mode = v as ConditionGroupMode })"
      >
        <SelectTrigger class="w-[86px] h-6 text-xs font-medium shrink-0">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem
            v-for="(label, mode) in MODE_LABELS"
            :key="mode"
            :value="mode"
          >
            {{ label }}
          </SelectItem>
        </SelectContent>
      </Select>
      <div class="flex-1" />
      <Button
        variant="ghost"
        size="sm"
        class="h-6 px-1.5 text-xs text-muted-foreground"
        :title="t('ui.addCondition')"
        @click="editGroup(g => g.children.push(conditionLeaf()))"
      >
        <Plus class="w-3 h-3 mr-0.5" /> {{ t('ui.condition') }}
      </Button>
      <Button
        v-if="!nested"
        variant="ghost"
        size="sm"
        class="h-6 px-1.5 text-xs text-muted-foreground"
        @click="editGroup(g => g.children.push(conditionGroup(g.mode === 'all' ? 'any' : 'all')))"
      >
        <Plus class="w-3 h-3 mr-0.5" /> {{ t('ui.subgroup') }}
      </Button>
      <Button
        v-if="removable && nested"
        variant="ghost"
        size="icon"
        class="h-6 w-6 shrink-0 text-muted-foreground hover:text-destructive"
        @click="emit('remove')"
      >
        <X class="w-3 h-3" />
      </Button>
    </div>

    <template
      v-for="(child, index) in modelValue.children"
      :key="index"
    >
      <div
        v-if="index > 0"
        class="flex items-center gap-2 py-0.5 pl-2"
      >
        <span
          class="text-[10px] font-semibold px-1.5 py-0.5 rounded"
          :class="modelValue.mode === 'all' ? 'bg-blue-500/15 text-blue-600 dark:text-blue-400' : 'bg-amber-500/15 text-amber-600 dark:text-amber-400'"
        >
          {{ MODE_LABELS[modelValue.mode] }}
        </span>
        <div class="flex-1 border-t border-dashed border-muted-foreground/20" />
      </div>
      <EndpointConditionEditor
        :model-value="child"
        :path-hint="pathHint"
        nested
        removable
        @update:model-value="(next) => editGroup(g => { g.children[index] = next })"
        @remove="removeChild(index)"
      />
    </template>
  </div>

  <div
    v-else
    class="flex flex-wrap items-center gap-1.5 rounded-md px-2 py-1.5"
    :class="nested ? 'bg-background/60' : 'bg-muted/10 border border-border'"
  >
    <Button
      v-if="!nested"
      variant="ghost"
      size="icon"
      class="h-7 w-7 shrink-0 text-muted-foreground"
      :title="t('ui.useAConditionGroupAndOr')"
      @click="emit('update:modelValue', conditionGroup('all', [{ ...modelValue }]))"
    >
      <ListFilter class="w-3.5 h-3.5" />
    </Button>
    <Select
      :model-value="modelValue.source"
      @update:model-value="(v: string) => editLeaf({ source: v as ConditionSource })"
    >
      <SelectTrigger class="w-[96px] h-7 text-xs shrink-0">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        <SelectItem
          v-for="(label, source) in SOURCE_LABELS"
          :key="source"
          :value="source"
        >
          {{ t(label) }}
        </SelectItem>
      </SelectContent>
    </Select>
    <Input
      :model-value="modelValue.path"
      :placeholder="modelValue.source === 'request_headers' ? t('ui.headerName') : (pathHint || t('ui.fieldPath'))"
      size="sm"
      class="flex-1 min-w-[120px] h-7 text-xs"
      @update:model-value="(v) => editLeaf({ path: v })"
    />
    <Select
      :model-value="modelValue.op"
      @update:model-value="(v: string) => editLeaf({ op: v as BodyRuleConditionOp, ...(needsConditionValue(v as BodyRuleConditionOp) ? {} : { value: '' }) })"
    >
      <SelectTrigger class="w-[110px] h-7 text-xs shrink-0">
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        <SelectItem
          v-for="option in CONDITION_OP_OPTIONS"
          :key="option.value"
          :value="option.value"
        >
          {{ option.label }}
        </SelectItem>
      </SelectContent>
    </Select>
    <Input
      v-if="needsConditionValue(modelValue.op)"
      :model-value="modelValue.value"
      :placeholder="modelValue.op === 'in' ? '[&quot;a&quot;, &quot;b&quot;]' : modelValue.op === 'type_is' ? 'string/number/boolean/...' : t('ui.value')"
      size="sm"
      class="flex-1 min-w-[120px] h-7 text-xs"
      @update:model-value="(v) => editLeaf({ value: v, retainValue: false })"
    />
    <Button
      v-if="removable"
      variant="ghost"
      size="icon"
      class="h-7 w-7 shrink-0 text-muted-foreground hover:text-destructive"
      @click="emit('remove')"
    >
      <X class="w-3 h-3" />
    </Button>
  </div>
</template>

<script setup lang="ts">
import { useI18n, type MessageKey } from '@/i18n'
import { Button, Input, Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui'
import { ListFilter, Plus, X } from 'lucide-vue-next'
import type { BodyRuleConditionOp } from '@/api/endpoints'
import {
  CONDITION_OP_OPTIONS, conditionGroup, conditionLeaf, needsConditionValue,
  type ConditionGroup, type ConditionGroupMode, type ConditionLeaf, type ConditionNode, type ConditionSource,
} from './endpoint-rules'

const { modelValue, pathHint = '', nested = false, removable = false } =
  defineProps<{ modelValue: ConditionNode; pathHint?: string; nested?: boolean; removable?: boolean }>()

const emit = defineEmits<{ 'update:modelValue': [value: ConditionNode]; remove: [] }>()
defineOptions({ name: 'EndpointConditionEditor' })
const { t } = useI18n()
const MODE_LABELS: Record<ConditionGroupMode, string> = { all: 'AND', any: 'OR' }
const SOURCE_LABELS: Record<ConditionSource, MessageKey> = { body: 'ui.requestBody', original: 'ui.originalRequestBody', request_headers: 'ui.requestHeaders' }

function editLeaf(patch: Partial<ConditionLeaf>) {
  emit('update:modelValue', { ...(modelValue as ConditionLeaf), ...patch })
}

function editGroup(mutate: (group: ConditionGroup) => void) {
  const group = modelValue as ConditionGroup
  const next = { ...group, children: [...group.children] }
  mutate(next)
  emit('update:modelValue', next)
}

function removeChild(index: number) {
  const group = modelValue as ConditionGroup
  // An emptied top-level group removes the whole condition; nested groups keep one blank leaf.
  if (group.children.length === 1 && !nested) emit('remove')
  else editGroup(g => { g.children.splice(index, 1); if (!g.children.length) g.children.push(conditionLeaf()) })
}
</script>
