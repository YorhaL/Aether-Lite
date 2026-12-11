<template>
  <!-- 请求/响应规则（请求头、请求体和响应头规则） -->
  <Collapsible v-model:open="expanded">
    <div class="flex items-center gap-2">
      <CollapsibleTrigger
        v-if="totalRulesCount > 0"
        as-child
      >
        <button
          type="button"
          class="flex items-center gap-2 py-1.5 px-2 -mx-2 rounded-md hover:bg-muted/50 transition-colors"
        >
          <ChevronRight
            class="w-4 h-4 transition-transform text-muted-foreground"
            :class="{ 'rotate-90': expanded }"
          />
          <span class="text-sm font-medium"> {{ t('lite.text2b7222ec') }} </span>
          <Badge
            variant="secondary"
            class="text-xs"
          >
            {{ totalRulesCount }} {{ t('lite.textbce2ef61') }}
          </Badge>
        </button>
      </CollapsibleTrigger>
      <span
        v-else
        class="text-sm text-muted-foreground py-1.5"
      > {{ t('lite.text2b7222ec') }} </span>
      <div class="flex-1" />
      <div class="flex items-center gap-1 shrink-0">
        <Button
          v-if="totalRulesCount > 0"
          variant="ghost"
          size="sm"
          class="h-7 text-xs px-2"
          :title="t('ui.viewTheOriginalValuesOfSavedRules')"
          @click="$emit('reveal')"
        >
          <Eye class="w-3 h-3 mr-1" />
          {{ t('ui.revealValues') }}
        </Button>
        <Button
          v-if="editor.hasRulePanelChanges(endpoint)"
          variant="ghost"
          size="icon"
          class="h-7 w-7"
          :title="t('lite.textf5d41261')"
          :disabled="saving"
          @click="$emit('save')"
        >
          <Save class="w-3.5 h-3.5" />
        </Button>
        <Button
          variant="ghost"
          size="sm"
          class="h-7 text-xs px-2"
          :title="isJsonMode ? '切回表单视图' : '切到 JSON 视图'"
          @click="editor.toggleEndpointRulesJsonMode(endpoint)"
        >
          <Code2 class="w-3 h-3 mr-1" />
          {{ isJsonMode ? '表单' : 'JSON' }}
        </Button>
        <Button
          v-if="isJsonMode"
          variant="ghost"
          size="sm"
          class="h-7 px-2 text-xs"
          :title="t('lite.textd71193da')"
          @click="editor.formatEndpointRulesJson(endpoint.id)"
        >
          <AlignLeft class="w-3 h-3 mr-1" /> {{ t('lite.text7cc2d4ca') }}
        </Button>
        <template v-else>
          <Button
            v-for="action in ADD_RULE_BUTTONS"
            :key="action.kind"
            variant="ghost"
            size="sm"
            class="h-7 text-xs px-2"
            :title="t(action.titleKey)"
            @click="editor.addEndpointRule(action.kind, endpoint.id)"
          >
            <Plus class="w-3 h-3 mr-1" /> {{ t(action.labelKey) }}
          </Button>
        </template>
      </div>
    </div>

    <CollapsibleContent class="pt-3">
      <div
        v-if="isJsonMode"
        class="space-y-2"
      >
        <Textarea
          :model-value="editor.getEndpointRulesJsonDraft(endpoint)"
          class="min-h-[220px] font-mono text-xs leading-relaxed"
          spellcheck="false"
          placeholder="{ &quot;header_rules&quot;: [], &quot;body_rules&quot;: [], &quot;response_header_rules&quot;: [] }"
          @update:model-value="(value) => editor.updateEndpointRulesJsonDraft(endpoint.id, value)"
        />
        <div
          v-if="editor.endpointRulesJsonError.value[endpoint.id]"
          class="rounded-md border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive"
        >
          {{ editor.endpointRulesJsonError.value[endpoint.id] }}
        </div>
      </div>

      <div
        v-else
        class="space-y-2"
      >
        <div
          v-if="hasSortableRules"
          class="flex items-center gap-1.5 text-xs text-muted-foreground px-2"
        >
          <GripVertical class="w-3.5 h-3.5" />
          <span> {{ t('lite.text39fe16a7') }} </span>
        </div>

        <template
          v-for="section in ruleSections"
          :key="section.kind"
        >
          <!-- 请求体规则说明 -->
          <div
            v-if="section.kind === 'body' && section.rules.length > 0"
            class="flex items-center gap-1 text-xs text-muted-foreground px-2"
          >
            <span><code class="bg-muted px-1 rounded">.</code> {{ t('lite.text02c56837') }} <code class="bg-muted px-1 rounded">[N]</code> {{ t('lite.text65d37a13') }} <code class="bg-muted px-1 rounded">[*]</code> {{ t('lite.text795db0ad') }} </span>
            <div class="flex-1" />
            <Popover
              :open="editor.bodyRuleHelpOpenEndpointId.value === endpoint.id"
              @update:open="(v: boolean) => editor.setBodyRuleHelpOpen(endpoint.id, v)"
            >
              <PopoverTrigger as-child>
                <button
                  type="button"
                  class="shrink-0 h-6 w-6 inline-flex items-center justify-center rounded-md hover:bg-muted/60"
                  :title="t('lite.text6bae6191')"
                  :aria-label="t('lite.text6bae6191')"
                >
                  <HelpCircle class="w-3.5 h-3.5 text-muted-foreground/60" />
                </button>
              </PopoverTrigger>
              <PopoverContent
                side="bottom"
                align="end"
                :side-offset="6"
                class="w-80 p-3 !z-[90]"
              >
                <div class="text-xs space-y-2">
                  <div>
                    <div class="font-medium mb-0.5">
                      {{ t('lite.texte97ce3c4') }}
                    </div>
                    <div class="text-muted-foreground">
                      <code>metadata.user_id</code> {{ t('lite.texta1fb2adf') }} <br>
                      <code>messages[0].content</code> {{ t('lite.textf92b9b1e') }} <br>
                      <code>tools[*].name</code> {{ t('lite.text26df6d32') }} <br>
                      <code>tools[0-4].name</code> {{ t('lite.text9ecdd623') }} <br>
                      <code>config\.v1.key</code> {{ t('lite.text924fba0c') }}
                    </div>
                  </div>
                  <div>
                    <div class="font-medium mb-0.5">
                      {{ t('lite.textc8a9e570') }}
                    </div>
                    <div class="text-muted-foreground">
                      <code>123</code> {{ t('lite.text1edcfdbc') }} <code>"text"</code> {{ t('lite.text6eaa48e7') }} <code>true</code> {{ t('lite.texta091ff14') }} <br>
                      <code>{"k":"v"}</code> {{ t('lite.text5b0503fd') }} <code>[1,2]</code> {{ t('lite.text39f90e1e') }} <code>null</code><br>
                      <code v-pre>{{$original}}</code> {{ t('lite.texta61e90d5') }}
                    </div>
                  </div>
                  <div>
                    <div class="font-medium mb-0.5">
                      {{ t('lite.texte3ba8f5f') }}
                    </div>
                    <div class="text-muted-foreground">
                      <code>eq</code> <code>neq</code> {{ t('lite.text2065fe9c') }} <br>
                      <code>gt</code> <code>lt</code> <code>gte</code> <code>lte</code> {{ t('lite.textbd36fd15') }} <br>
                      <code>starts_with</code> <code>ends_with</code> <code>contains</code> {{ t('lite.text0a0a13a1') }} <br>
                      <code>matches</code> {{ t('lite.text3cc4ad18') }} <br>
                      <code>exists</code> <code>not_exists</code> {{ t('lite.text562ac46f') }} <br>
                      <code>in</code> {{ t('lite.texte92c4c94') }} <code>["a","b"]</code>）<br>
                      <code>type_is</code> {{ t('lite.text9a6c8766') }} <br> {{ t('lite.textb564f7a8') }} <code>$item.xxx</code> {{ t('lite.texte2328681') }} <br> {{ t('lite.text23c60f81') }} <code>请求体</code>/<code>请求头</code> {{ t('lite.textfb20e96c') }} <code>ALL</code>/<code>ANY</code> {{ t('lite.texte853272a') }}
                    </div>
                  </div>
                  <div class="text-muted-foreground">
                    {{ t('lite.textd9c8b83a') }}
                  </div>
                  <div class="text-muted-foreground">
                    {{ t('lite.textaec3c489') }} <code>请求头</code> {{ t('lite.text6c4d46d9') }}
                  </div>
                </div>
              </PopoverContent>
            </Popover>
          </div>

          <template
            v-for="(rule, index) in section.rules"
            :key="`${section.keyPrefix}-${index}`"
          >
            <div
              class="flex items-center gap-1.5 px-2 py-1.5 rounded-md border-l-4 bg-muted/30"
              :class="[
                section.borderClass,
                !rule.enabled ? section.disabledClass : '',
                editor.isRuleDragging(section.kind, endpoint.id, index) ? section.draggingClass : '',
                editor.isRuleDragOver(section.kind, endpoint.id, index) ? section.dragOverClass : '',
              ]"
              @dragover.prevent="editor.handleRuleDragOver(section.kind, endpoint.id, index)"
              @dragleave="editor.handleRuleDragLeave(section.kind, endpoint.id, index)"
              @drop.prevent="editor.handleRuleDrop(section.kind, endpoint.id, index)"
            >
              <button
                type="button"
                class="h-7 w-6 shrink-0 inline-flex items-center justify-center rounded-sm text-muted-foreground/60 hover:text-muted-foreground hover:bg-muted cursor-grab active:cursor-grabbing"
                :title="t('lite.text344bb448')"
                draggable="true"
                @dragstart="(e) => editor.handleRuleDragStart(section.kind, endpoint.id, index, e)"
                @dragend="() => editor.handleRuleDragEnd(section.kind, endpoint.id)"
              >
                <GripVertical class="w-3.5 h-3.5" />
              </button>
              <span
                class="text-[10px] font-semibold shrink-0"
                :class="section.badgeClass"
                :title="t(section.badgeTitleKey)"
              >{{ section.badgeLetter }}</span>
              <Switch
                :model-value="rule.enabled"
                class="shrink-0 scale-75 origin-center"
                :title="rule.enabled ? section.enabledTitle : section.disabledTitle"
                @update:model-value="(v: boolean) => editor.updateRuleEnabled(section.kind, endpoint.id, index, v)"
              />
              <Select
                :model-value="rule.action"
                :open="editor.isSelectOpen(editor.ruleSelectKey(section.kind, endpoint.id, index))"
                @update:model-value="(v: string) => handleRuleActionChange(section.kind, index, v)"
                @update:open="(v) => editor.setSelectOpen(editor.ruleSelectKey(section.kind, endpoint.id, index), v)"
              >
                <SelectTrigger class="w-[88px] h-7 text-xs shrink-0">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent class="max-h-[var(--radix-select-content-available-height)] min-w-[var(--radix-select-trigger-width)]">
                  <SelectItem
                    v-for="opt in section.actionOptions"
                    :key="opt.value"
                    :value="opt.value"
                  >
                    {{ t(opt.labelKey) }}
                  </SelectItem>
                </SelectContent>
              </Select>
              <Button
                variant="ghost"
                size="icon"
                class="h-7 w-7 shrink-0"
                :class="rule.condition ? 'text-primary' : ''"
                :title="t('lite.text87d624be')"
                @click="editor.toggleRuleCondition(section.kind, endpoint.id, index)"
              >
                <Filter class="w-3 h-3" />
              </Button>

              <!-- Header / Response Header inputs -->
              <template v-if="section.kind !== 'body'">
                <template v-if="rule.action === 'set'">
                  <Input
                    :model-value="asHeader(rule).key"
                    :placeholder="section.setKeyPlaceholderKey ? t(section.setKeyPlaceholderKey) : ''"
                    size="sm"
                    class="flex-1 min-w-0 h-7 text-xs"
                    @update:model-value="(v) => editor.updateHeaderRuleField(section.kind, endpoint.id, index, 'key', v)"
                  />
                  <span class="text-muted-foreground text-xs">=</span>
                  <Input
                    :model-value="asHeader(rule).value"
                    :placeholder="t('lite.text321b9558')"
                    size="sm"
                    class="flex-1 min-w-0 h-7 text-xs"
                    @update:model-value="(v) => editor.updateHeaderRuleField(section.kind, endpoint.id, index, 'value', v)"
                  />
                </template>
                <template v-else-if="rule.action === 'drop'">
                  <Input
                    :model-value="asHeader(rule).key"
                    :placeholder="section.dropKeyPlaceholderKey ? t(section.dropKeyPlaceholderKey) : ''"
                    size="sm"
                    class="flex-1 min-w-0 h-7 text-xs"
                    @update:model-value="(v) => editor.updateHeaderRuleField(section.kind, endpoint.id, index, 'key', v)"
                  />
                </template>
                <template v-else-if="rule.action === 'rename'">
                  <Input
                    :model-value="asHeader(rule).from"
                    :placeholder="t('lite.text3837a0be')"
                    size="sm"
                    class="flex-1 min-w-0 h-7 text-xs"
                    @update:model-value="(v) => editor.updateHeaderRuleField(section.kind, endpoint.id, index, 'from', v)"
                  />
                  <span class="text-muted-foreground text-xs">→</span>
                  <Input
                    :model-value="asHeader(rule).to"
                    :placeholder="t('lite.text87e3be69')"
                    size="sm"
                    class="flex-1 min-w-0 h-7 text-xs"
                    @update:model-value="(v) => editor.updateHeaderRuleField(section.kind, endpoint.id, index, 'to', v)"
                  />
                </template>
              </template>

              <!-- Body rule inputs -->
              <template v-else>
                <template v-if="rule.action === 'set' || rule.action === 'append' || rule.action === 'insert'">
                  <Input
                    :model-value="asBody(rule).path"
                    :placeholder="t(rule.action === 'set' ? 'lite.textaa1cf96f' : 'lite.text5ede7c4c')"
                    size="sm"
                    class="min-w-0 h-7 text-xs"
                    :class="rule.action === 'set' ? 'flex-1' : 'flex-[2]'"
                    @update:model-value="(v) => editor.updateBodyRuleField(endpoint.id, index, 'path', v)"
                  />
                  <span
                    v-if="rule.action !== 'insert'"
                    class="text-muted-foreground text-xs"
                  >{{ rule.action === 'set' ? '=' : '+=' }}</span>
                  <Input
                    v-else
                    :model-value="asBody(rule).index"
                    :placeholder="t('lite.text88c34452')"
                    size="sm"
                    class="w-14 h-7 text-xs shrink-0"
                    :title="t('lite.text6b17b501')"
                    @update:model-value="(v) => editor.updateBodyRuleField(endpoint.id, index, 'index', v)"
                  />
                  <Input
                    :model-value="asBody(rule).value"
                    :placeholder="rule.action === 'set' ? '123 / &quot;text&quot; / {{$original}}' : t('lite.textbe47fc86')"
                    size="sm"
                    class="min-w-0 h-7 text-xs"
                    :class="rule.action === 'set' ? 'flex-1' : 'flex-[3]'"
                    @update:model-value="(v) => editor.updateBodyRuleField(endpoint.id, index, 'value', v)"
                  />
                  <CheckCircle
                    class="w-4 h-4 shrink-0"
                    :class="validationIconClass(getBodySetValueValidation(asBody(rule)))"
                    :title="editor.getBodySetValueValidationTip(asBody(rule))"
                  />
                </template>
                <template v-else-if="rule.action === 'drop'">
                  <Input
                    :model-value="asBody(rule).path"
                    :placeholder="t('lite.text0ae8da65')"
                    size="sm"
                    class="flex-1 min-w-0 h-7 text-xs"
                    @update:model-value="(v) => editor.updateBodyRuleField(endpoint.id, index, 'path', v)"
                  />
                </template>
                <template v-else-if="rule.action === 'rename'">
                  <Input
                    :model-value="asBody(rule).from"
                    :placeholder="t('lite.text3c234a4b')"
                    size="sm"
                    class="flex-1 min-w-0 h-7 text-xs"
                    @update:model-value="(v) => editor.updateBodyRuleField(endpoint.id, index, 'from', v)"
                  />
                  <span class="text-muted-foreground text-xs">→</span>
                  <Input
                    :model-value="asBody(rule).to"
                    :placeholder="t('lite.text07116f5f')"
                    size="sm"
                    class="flex-1 min-w-0 h-7 text-xs"
                    @update:model-value="(v) => editor.updateBodyRuleField(endpoint.id, index, 'to', v)"
                  />
                </template>
                <template v-else-if="rule.action === 'regex_replace'">
                  <Input
                    :model-value="asBody(rule).path"
                    :placeholder="t('lite.texta53410a0')"
                    size="sm"
                    class="flex-[2] min-w-0 h-7 text-xs"
                    @update:model-value="(v) => editor.updateBodyRuleField(endpoint.id, index, 'path', v)"
                  />
                  <Input
                    :model-value="asBody(rule).pattern"
                    :placeholder="t('lite.textfd769f85')"
                    size="sm"
                    class="flex-[2] min-w-0 h-7 text-xs font-mono"
                    @update:model-value="(v) => editor.updateBodyRuleField(endpoint.id, index, 'pattern', v)"
                  />
                  <span class="text-muted-foreground text-xs">→</span>
                  <Input
                    :model-value="asBody(rule).replacement"
                    :placeholder="t('lite.text301a4745')"
                    size="sm"
                    class="flex-[2] min-w-0 h-7 text-xs"
                    @update:model-value="(v) => editor.updateBodyRuleField(endpoint.id, index, 'replacement', v)"
                  />
                  <Input
                    :model-value="asBody(rule).flags"
                    placeholder="ims"
                    size="sm"
                    class="w-12 h-7 text-xs shrink-0 font-mono"
                    :title="t('lite.textaf3a0ed1')"
                    @update:model-value="(v) => editor.updateBodyRuleField(endpoint.id, index, 'flags', v)"
                  />
                  <Input
                    :model-value="asBody(rule).count"
                    :placeholder="t('lite.text778fc8f9')"
                    size="sm"
                    class="w-14 h-7 text-xs shrink-0"
                    :title="t('lite.text35bf634d')"
                    @update:model-value="(v) => editor.updateBodyRuleField(endpoint.id, index, 'count', v)"
                  />
                  <CheckCircle
                    class="w-4 h-4 shrink-0"
                    :class="validationIconClass(getRegexPatternValidation(asBody(rule)))"
                    :title="editor.getRegexPatternValidationTip(asBody(rule))"
                  />
                </template>
              </template>

              <Button
                variant="ghost"
                size="icon"
                class="h-7 w-7 shrink-0"
                @click="editor.removeEndpointRule(section.kind, endpoint.id, index)"
              >
                <X class="w-3 h-3" />
              </Button>
            </div>
            <EndpointConditionEditor
              v-if="rule.condition"
              :model-value="rule.condition"
              :path-hint="section.kind === 'body' ? getBodyRuleConditionPathPlaceholder(asBody(rule).path) : (section.conditionPathHintKey ? t(section.conditionPathHintKey) : '')"
              removable
              @update:model-value="(condition) => editor.updateRuleCondition(section.kind, endpoint.id, index, condition)"
              @remove="editor.clearRuleCondition(section.kind, endpoint.id, index)"
            />
          </template>
        </template>
      </div>
    </CollapsibleContent>
  </Collapsible>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import {
  Badge, Button, Collapsible, CollapsibleContent, CollapsibleTrigger, Input,
  Popover, PopoverContent, PopoverTrigger, Select, SelectContent, SelectItem,
  SelectTrigger, SelectValue, Switch, Textarea,
} from '@/components/ui'
import {
  AlignLeft, CheckCircle, ChevronRight, Code2, Eye, Filter, GripVertical,
  HelpCircle, Plus, Save, X,
} from 'lucide-vue-next'
import { useI18n, type MessageKey } from '@/i18n'
import type { ProviderEndpoint } from '@/api/endpoints'
import EndpointConditionEditor from './EndpointConditionEditor.vue'
import {
  type BodyRuleAction,
  type EditableBodyRule,
  type EditableRule,
  getBodySetValueValidation,
  getRegexPatternValidation,
} from './endpoint-rule-editing'
import { getBodyRuleConditionPathPlaceholder } from './endpoint-rule-condition'
import type { EndpointRuleEditor, EndpointRuleKind } from '../composables/useEndpointRuleEditor'

const props = defineProps<{
  endpoint: ProviderEndpoint
  editor: EndpointRuleEditor
  saving: boolean
}>()

defineEmits<{ reveal: []; save: [] }>()

const { t } = useI18n()

const HEADER_ACTION_OPTIONS = [
  { value: 'set', labelKey: 'lite.text24cde9aa' },
  { value: 'drop', labelKey: 'lite.text3755f56f' },
  { value: 'rename', labelKey: 'lite.text1cd80fd7' },
] as const

const BODY_ACTION_OPTIONS = [
  ...HEADER_ACTION_OPTIONS,
  { value: 'append', labelKey: 'lite.textaec344de' },
  { value: 'insert', labelKey: 'lite.text022bf328' },
  { value: 'regex_replace', labelKey: 'lite.text6c26a9bb' },
] as const

const ADD_RULE_BUTTONS: Array<{ kind: EndpointRuleKind; titleKey: MessageKey; labelKey: MessageKey }> = [
  { kind: 'header', titleKey: 'lite.text5a98215e', labelKey: 'lite.text7cabf2e2' },
  { kind: 'body', titleKey: 'lite.text5baf6ca9', labelKey: 'lite.texta526db39' },
  { kind: 'response', titleKey: 'lite.textc9e1e974', labelKey: 'lite.textd68c8cad' },
]

const expanded = computed({
  get: () => props.editor.endpointRulesExpanded.value[props.endpoint.id],
  set: (v: boolean) => props.editor.setRulesExpanded(props.endpoint.id, v),
})

const isJsonMode = computed(() => props.editor.isEndpointRulesJsonMode(props.endpoint.id))
const totalRulesCount = computed(() => props.editor.getTotalRulesCount(props.endpoint))
const hasSortableRules = computed(() => (
  props.editor.getRuleCount(props.endpoint, 'header') > 1
  || props.editor.getRuleCount(props.endpoint, 'body') > 1
  || props.editor.getRuleCount(props.endpoint, 'response') > 1
))

const ruleSections = computed(() => [
  {
    kind: 'header' as const,
    keyPrefix: 'header',
    rules: props.editor.getEndpointEditRules(props.endpoint.id),
    actionOptions: HEADER_ACTION_OPTIONS,
    badgeLetter: 'H',
    badgeTitleKey: 'lite.text7cabf2e2' as MessageKey,
    badgeClass: 'text-primary',
    borderClass: 'border-primary/60',
    disabledClass: 'opacity-60 border-primary/25 bg-muted/20',
    draggingClass: 'opacity-60 border-primary bg-primary/5',
    dragOverClass: 'ring-1 ring-primary/40 bg-primary/10',
    enabledTitle: '已启用，点击禁用这条请求头规则',
    disabledTitle: '已禁用，点击启用这条请求头规则',
    setKeyPlaceholderKey: 'lite.text1be7ae4f' as MessageKey,
    dropKeyPlaceholderKey: 'lite.text20d28699' as MessageKey,
    conditionPathHintKey: 'lite.text3b2bfc8e' as MessageKey,
  },
  {
    kind: 'response' as const,
    keyPrefix: 'response-header',
    rules: props.editor.getEndpointEditResponseRules(props.endpoint.id),
    actionOptions: HEADER_ACTION_OPTIONS,
    badgeLetter: 'R',
    badgeTitleKey: 'lite.textd68c8cad' as MessageKey,
    badgeClass: 'text-sky-600 dark:text-sky-400',
    borderClass: 'border-sky-500/60',
    disabledClass: 'opacity-60 border-sky-500/25 bg-muted/20',
    draggingClass: 'opacity-60 border-sky-500 bg-sky-500/5',
    dragOverClass: 'ring-1 ring-sky-500/40 bg-sky-500/10',
    enabledTitle: '已启用，点击禁用这条响应头规则',
    disabledTitle: '已禁用，点击启用这条响应头规则',
    setKeyPlaceholderKey: 'lite.text1d752f15' as MessageKey,
    dropKeyPlaceholderKey: 'lite.text1e34282a' as MessageKey,
    conditionPathHintKey: 'lite.text2a91533c' as MessageKey,
  },
  {
    kind: 'body' as const,
    keyPrefix: 'body',
    rules: props.editor.getEndpointEditBodyRules(props.endpoint.id),
    actionOptions: BODY_ACTION_OPTIONS,
    badgeLetter: 'B',
    badgeTitleKey: 'lite.texta526db39' as MessageKey,
    badgeClass: 'text-muted-foreground',
    borderClass: 'border-muted-foreground/40',
    disabledClass: 'opacity-60 border-muted-foreground/25 bg-muted/20',
    draggingClass: 'opacity-60 border-muted-foreground/70 bg-muted/50',
    dragOverClass: 'ring-1 ring-muted-foreground/40 bg-muted/40',
    enabledTitle: '已启用，点击禁用这条请求体规则',
    disabledTitle: '已禁用，点击启用这条请求体规则',
    setKeyPlaceholderKey: undefined,
    dropKeyPlaceholderKey: undefined,
    conditionPathHintKey: undefined,
  },
])

function asHeader(rule: EditableRule | EditableBodyRule): EditableRule {
  return rule as EditableRule
}

function asBody(rule: EditableRule | EditableBodyRule): EditableBodyRule {
  return rule as EditableBodyRule
}

function handleRuleActionChange(kind: EndpointRuleKind, index: number, value: string) {
  if (kind === 'body') {
    props.editor.updateBodyRuleAction(props.endpoint.id, index, value as BodyRuleAction)
  } else {
    props.editor.updateHeaderRuleAction(kind, props.endpoint.id, index, value as 'set' | 'drop' | 'rename')
  }
}

function validationIconClass(status: boolean | null): string {
  if (status === true) return 'text-green-600'
  if (status === false) return 'text-destructive'
  return 'text-muted-foreground/40'
}
</script>
